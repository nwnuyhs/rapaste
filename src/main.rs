// rapaste — a pastebin and URL shortener with a Rattle backend.
//
// This file is written in Rattle's Rust dialect: a `.rs` crate root is read by
// the Rattle compiler as `#![dialect(Rust)]`, and it only uses the parts of
// `std` that Rattle's standard library provides (net, fs, thread, io, env,
// sync, time, collections). The demo binary is compiled with Rattle
// (scripts/build-rattle.sh); the same file also builds with rustc.
//
// HTTP API:
//   POST   /api/paste?lang=&expire=&burn=1     body: the text      -> URL of the paste
//   POST   /api/link?expire=&alias=            body: the long URL  -> short URL
//          add &format=json to get {"id","url","delete","expires"} instead of plain text
//   GET    /raw/<id>                           the paste as text/plain (X-Paste-* headers)
//   GET    /p/<id>                             the paste viewer page
//   GET    /<id>                               302 redirect to the link's target
//   GET    /<id>+                              preview page: shows the target, no redirect
//   GET    /api/link/<id>                      {"url","created","expires"}
//   DELETE /api/paste/<id>?key=  /api/link/<id>?key=   delete with the key you got
//   GET    /api/health                         "ok"
//
// Storage: DATA_DIR/p/<id>.txt + <id>.meta for pastes, DATA_DIR/l/<id>.meta for links.
// Expired items are removed when read and by a sweeper thread every 10 minutes.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::fs::File;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_HEADER: usize = 16 * 1024;
const MAX_PASTE: usize = 1024 * 1024;
const MAX_URL: usize = 2048;
const MAX_ITEMS: usize = 50_000;
const DEFAULT_EXPIRE: u64 = 7 * 24 * 3600;
const ALLOWED_EXPIRE: [u64; 6] = [600, 3600, 86_400, 604_800, 2_592_000, 0];
const CREATES_PER_HOUR: u32 = 60;
const ID_LEN: usize = 6;
const BASE62: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
const RESERVED: [&str; 12] = [
    "api", "p", "raw", "s", "about", "index", "404", "preview", "view", "llms", "robots", "sitemap",
];

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct Config {
    data_dir: String,
    public_dir: String,
    base_url: String,
}

type Limits = Arc<Mutex<HashMap<String, (u64, u32)>>>;

struct Request {
    method: String,
    path: String,
    query: String,
    host: String,
    proto: String,
    client: String,
    body: Vec<u8>,
}

struct Response {
    status: u16,
    content_type: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn response(status: u16, content_type: &str, body: Vec<u8>) -> Response {
    Response { status, content_type: content_type.to_string(), headers: Vec::new(), body }
}

fn text(status: u16, message: &str) -> Response {
    let mut line = message.to_string();
    line.push('\n');
    response(status, "text/plain; charset=utf-8", line.into_bytes())
}

fn json(status: u16, body: String) -> Response {
    response(status, "application/json; charset=utf-8", body.into_bytes())
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        302 => "Found",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        410 => "Gone",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        507 => "Insufficient Storage",
        _ => "Internal Server Error",
    }
}

fn env_or(name: &str, default: &str) -> String {
    match env::var(name) {
        Ok(value) => {
            if value.is_empty() {
                default.to_string()
            } else {
                value
            }
        }
        Err(_) => default.to_string(),
    }
}

fn now() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs(),
        Err(_) => 0,
    }
}

// ---------------------------------------------------------------- HTTP

/// Finds the end of the header block, the index just past "\r\n\r\n".
fn header_end(buffer: &[u8]) -> Option<usize> {
    if buffer.len() < 4 {
        return None;
    }
    let mut i = 0;
    while i + 4 <= buffer.len() {
        if buffer[i] == b'\r' && buffer[i + 1] == b'\n' && buffer[i + 2] == b'\r' && buffer[i + 3] == b'\n' {
            return Some(i + 4);
        }
        i += 1;
    }
    None
}

fn read_request(stream: &mut TcpStream, peer: &str) -> Result<Request, u16> {
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let end;
    loop {
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(_) => return Err(400),
        };
        if n == 0 {
            return Err(400);
        }
        buffer.extend_from_slice(&chunk[..n]);
        if let Some(e) = header_end(&buffer) {
            end = e;
            break;
        }
        if buffer.len() > MAX_HEADER {
            return Err(413);
        }
    }

    let head = match String::from_utf8(buffer[..end].to_vec()) {
        Ok(h) => h,
        Err(_) => return Err(400),
    };
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split(' ');
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    if method.is_empty() || !target.starts_with('/') {
        return Err(400);
    }

    let mut length: usize = 0;
    let mut host = String::new();
    let mut proto = String::new();
    let mut forwarded = String::new();
    for line in lines {
        if let Some(colon) = line.find(':') {
            let name = line[..colon].trim().to_ascii_lowercase();
            let value = line[colon + 1..].trim();
            if name == "content-length" {
                length = match value.parse::<usize>() {
                    Ok(v) => v,
                    Err(_) => return Err(400),
                };
            } else if name == "host" {
                host = value.to_string();
            } else if name == "x-forwarded-proto" {
                proto = value.to_ascii_lowercase();
            } else if name == "x-real-ip" {
                forwarded = value.to_string();
            } else if name == "x-forwarded-for" && forwarded.is_empty() {
                forwarded = value.split(',').next().unwrap_or("").trim().to_string();
            }
        }
    }
    if length > MAX_PASTE + 1024 {
        return Err(413);
    }

    let mut body: Vec<u8> = buffer[end..].to_vec();
    while body.len() < length {
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(_) => return Err(400),
        };
        if n == 0 {
            return Err(400);
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(length);

    let (path, query) = match target.find('?') {
        Some(q) => (target[..q].to_string(), target[q + 1..].to_string()),
        None => (target, String::new()),
    };
    // Trust proxy headers only from a proxy on this machine.
    let local = peer == "127.0.0.1" || peer == "::1" || peer == "::ffff:127.0.0.1";
    let client = if local && !forwarded.is_empty() { forwarded } else { peer.to_string() };
    if proto != "https" {
        proto = String::from("http");
    }
    Ok(Request { method, path, query, host, proto, client, body })
}

fn write_response(stream: &mut TcpStream, r: &Response, head_only: bool) {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: strict-origin-when-cross-origin\r\nX-Powered-By: Rattle\r\nConnection: close\r\n",
        r.status,
        reason(r.status),
        r.content_type,
        r.body.len()
    );
    for (name, value) in r.headers.iter() {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    if !head_only {
        let _ = stream.write_all(&r.body);
    }
    let _ = stream.flush();
}

fn query_param(query: &str, key: &str) -> String {
    for pair in query.split('&') {
        let mut kv = pair.splitn(2, '=');
        let k = kv.next().unwrap_or("");
        if k == key {
            return kv.next().unwrap_or("").to_string();
        }
    }
    String::new()
}

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------- names and ids

fn is_alnum(b: u8) -> bool {
    (b >= b'a' && b <= b'z') || (b >= b'A' && b <= b'Z') || (b >= b'0' && b <= b'9')
}

/// Ids and aliases: 1 to 32 of [A-Za-z0-9_-].
fn valid_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 32 {
        return false;
    }
    for b in id.bytes() {
        if !(is_alnum(b) || b == b'_' || b == b'-') {
            return false;
        }
    }
    true
}

/// Language tags for highlighting: 0 to 20 of [a-z0-9+#-].
fn valid_lang(lang: &str) -> bool {
    if lang.len() > 20 {
        return false;
    }
    for b in lang.bytes() {
        if !((b >= b'a' && b <= b'z') || (b >= b'0' && b <= b'9') || b == b'+' || b == b'#' || b == b'-') {
            return false;
        }
    }
    true
}

/// Static file names: segments of [A-Za-z0-9_.-], no segment starting with a dot.
fn valid_static(path: &str) -> bool {
    if path.is_empty() || path.len() > 200 {
        return false;
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment.starts_with('.') {
            return false;
        }
        for b in segment.bytes() {
            if !(is_alnum(b) || b == b'_' || b == b'-' || b == b'.') {
                return false;
            }
        }
    }
    true
}

/// Random bytes from the kernel, mixed with a counter and the clock.
fn random_bytes(n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n];
    let got = match File::open("/dev/urandom") {
        Ok(mut f) => f.read_exact(&mut out).is_ok(),
        Err(_) => false,
    };
    if !got {
        let mut x = now() ^ (COUNTER.fetch_add(1, Ordering::Relaxed) << 32) ^ 0x9E37_79B9_7F4A_7C15;
        for byte in out.iter_mut() {
            // splitmix64
            x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            *byte = ((z ^ (z >> 31)) & 0xff) as u8;
        }
    }
    out
}

/// A base62 string; each character takes one byte below 248 = 4 * 62 (no modulo bias).
fn random_id(len: usize) -> String {
    let mut s = String::new();
    while s.len() < len {
        for b in random_bytes(len * 2) {
            if b < 248 && s.len() < len {
                s.push(BASE62[(b % 62) as usize] as char);
            }
        }
    }
    s
}

// ---------------------------------------------------------------- storage

fn read_meta(path: &str) -> Option<HashMap<String, String>> {
    let content = fs::read_to_string(path).ok()?;
    let mut map = HashMap::new();
    for line in content.lines() {
        if let Some(eq) = line.find('=') {
            map.insert(line[..eq].to_string(), line[eq + 1..].to_string());
        }
    }
    Some(map)
}

fn meta_u64(meta: &HashMap<String, String>, key: &str) -> u64 {
    match meta.get(key) {
        Some(v) => v.parse::<u64>().unwrap_or(0),
        None => 0,
    }
}

fn expired(meta: &HashMap<String, String>, t: u64) -> bool {
    let e = meta_u64(meta, "expires");
    e != 0 && e <= t
}

fn write_atomic(path: &str, bytes: &[u8]) -> bool {
    let temp = format!("{}.tmp{}", path, COUNTER.fetch_add(1, Ordering::Relaxed));
    if fs::write(&temp, bytes).is_err() {
        return false;
    }
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(&temp);
        return false;
    }
    true
}

fn count_items(dir: &str) -> usize {
    let mut n = 0;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries {
            if let Ok(entry) = entry {
                if let Ok(name) = entry.file_name().into_string() {
                    if name.ends_with(".meta") {
                        n += 1;
                    }
                }
            }
        }
    }
    n
}

fn remove_item(dir: &str, id: &str) {
    let _ = fs::remove_file(format!("{}/{}.meta", dir, id));
    let _ = fs::remove_file(format!("{}/{}.txt", dir, id));
}

/// Removes expired pastes and links.
fn sweep(data_dir: &str) {
    let t = now();
    for kind in ["p", "l"] {
        let dir = format!("{}/{}", data_dir, kind);
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries {
                if let Ok(entry) = entry {
                    if let Ok(name) = entry.file_name().into_string() {
                        if name.ends_with(".meta") {
                            let id = &name[..name.len() - 5];
                            if let Some(meta) = read_meta(&format!("{}/{}", dir, name)) {
                                if expired(&meta, t) {
                                    remove_item(&dir, id);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- handlers

fn base_url(config: &Config, request: &Request) -> String {
    if !config.base_url.is_empty() {
        return config.base_url.clone();
    }
    let host_ok = !request.host.is_empty()
        && request.host.len() <= 255
        && request.host.bytes().all(|b| is_alnum(b) || b == b'.' || b == b'-' || b == b':' || b == b'[' || b == b']');
    let host = if host_ok { request.host.as_str() } else { "localhost" };
    format!("{}://{}", request.proto, host)
}

fn allow_create(limits: &Limits, client: &str) -> bool {
    let t = now();
    let mut map = match limits.lock() {
        Ok(m) => m,
        Err(_) => return true,
    };
    if map.len() > 10_000 {
        map.retain(|_, v| t < v.0 + 3600);
    }
    let entry = map.entry(client.to_string()).or_insert((t, 0));
    if t >= entry.0 + 3600 {
        *entry = (t, 0);
    }
    if entry.1 >= CREATES_PER_HOUR {
        return false;
    }
    entry.1 += 1;
    true
}

fn parse_expire(query: &str) -> Option<u64> {
    let raw = query_param(query, "expire");
    if raw.is_empty() {
        return Some(DEFAULT_EXPIRE);
    }
    let v = raw.parse::<u64>().ok()?;
    if ALLOWED_EXPIRE.contains(&v) { Some(v) } else { None }
}

fn created(config: &Config, request: &Request, id: &str, url: &str, key: &str, expires: u64) -> Response {
    let _ = config;
    if query_param(&request.query, "format") == "json" {
        json(
            201,
            format!(
                "{{\"id\":{},\"url\":{},\"delete\":{},\"expires\":{}}}",
                json_string(id),
                json_string(url),
                json_string(key),
                expires
            ),
        )
    } else {
        text(201, url)
    }
}

fn create_paste(config: &Config, limits: &Limits, request: &Request) -> Response {
    if request.body.is_empty() {
        return text(400, "empty paste");
    }
    if request.body.len() > MAX_PASTE {
        return text(413, "paste is larger than 1 MB");
    }
    let content = match String::from_utf8(request.body.clone()) {
        Ok(c) => c,
        Err(_) => return text(400, "paste must be UTF-8 text"),
    };
    let lang = query_param(&request.query, "lang").to_ascii_lowercase();
    if !valid_lang(&lang) {
        return text(400, "bad lang");
    }
    let ttl = match parse_expire(&request.query) {
        Some(v) => v,
        None => return text(400, "expire must be one of 600, 3600, 86400, 604800, 2592000, 0"),
    };
    let burn = query_param(&request.query, "burn") == "1";
    let dir = format!("{}/p", config.data_dir);
    if count_items(&dir) >= MAX_ITEMS {
        return text(507, "storage is full, try later");
    }
    if !allow_create(limits, &request.client) {
        return text(429, "too many new pastes and links from your address, try again in an hour");
    }
    if fs::create_dir_all(&dir).is_err() {
        return text(500, "cannot create storage");
    }

    let mut id = random_id(ID_LEN);
    let mut tries = 0;
    while fs::metadata(format!("{}/{}.meta", dir, id)).is_ok() {
        tries += 1;
        id = random_id(ID_LEN + tries / 4);
    }
    let t = now();
    let expires = if ttl == 0 { 0 } else { t + ttl };
    let key = random_id(16);
    if !write_atomic(&format!("{}/{}.txt", dir, id), content.as_bytes()) {
        return text(500, "cannot save");
    }
    let meta = format!(
        "created={}\nexpires={}\nburn={}\nlang={}\nkey={}\nsize={}\n",
        t,
        expires,
        if burn { 1 } else { 0 },
        lang,
        key,
        content.len()
    );
    if !write_atomic(&format!("{}/{}.meta", dir, id), meta.as_bytes()) {
        remove_item(&dir, &id);
        return text(500, "cannot save");
    }
    let url = format!("{}/p/{}", base_url(config, request), id);
    created(config, request, &id, &url, &key, expires)
}

/// The link target: an absolute http(s) URL with no spaces or control characters.
fn valid_target(url: &str) -> bool {
    if url.len() > MAX_URL {
        return false;
    }
    let rest = if let Some(r) = url.strip_prefix("https://") {
        r
    } else if let Some(r) = url.strip_prefix("http://") {
        r
    } else {
        return false;
    };
    if rest.is_empty() || rest.starts_with('/') {
        return false;
    }
    for b in url.bytes() {
        if b <= 0x20 || b == 0x7f || b == b'"' || b == b'<' || b == b'>' || b == b'\\' {
            return false;
        }
    }
    true
}

fn reserved(config: &Config, id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if RESERVED.contains(&lower.as_str()) {
        return true;
    }
    fs::metadata(format!("{}/{}.html", config.public_dir, id)).is_ok()
}

fn create_link(config: &Config, limits: &Limits, request: &Request) -> Response {
    let target = match String::from_utf8(request.body.clone()) {
        Ok(t) => t.trim().to_string(),
        Err(_) => return text(400, "bad url"),
    };
    if !valid_target(&target) {
        return text(400, "url must start with http:// or https:// and be at most 2048 characters");
    }
    let ttl = match parse_expire(&request.query) {
        Some(v) => v,
        None => return text(400, "expire must be one of 600, 3600, 86400, 604800, 2592000, 0"),
    };
    let alias = query_param(&request.query, "alias");
    if !alias.is_empty() && (alias.len() < 3 || !valid_id(&alias) || reserved(config, &alias)) {
        return text(400, "alias must be 3-32 of A-Z a-z 0-9 _ - and not a reserved name");
    }
    let dir = format!("{}/l", config.data_dir);
    if count_items(&dir) >= MAX_ITEMS {
        return text(507, "storage is full, try later");
    }
    if !alias.is_empty() && fs::metadata(format!("{}/{}.meta", dir, alias)).is_ok() {
        return text(409, "that alias is taken");
    }
    if !allow_create(limits, &request.client) {
        return text(429, "too many new pastes and links from your address, try again in an hour");
    }
    if fs::create_dir_all(&dir).is_err() {
        return text(500, "cannot create storage");
    }

    let id = if alias.is_empty() {
        let mut id = random_id(ID_LEN);
        let mut tries = 0;
        while fs::metadata(format!("{}/{}.meta", dir, id)).is_ok() || reserved(config, &id) {
            tries += 1;
            id = random_id(ID_LEN + tries / 4);
        }
        id
    } else {
        alias
    };
    let t = now();
    let expires = if ttl == 0 { 0 } else { t + ttl };
    let key = random_id(16);
    let meta = format!("created={}\nexpires={}\nkey={}\nurl={}\n", t, expires, key, target);
    if !write_atomic(&format!("{}/{}.meta", dir, id), meta.as_bytes()) {
        return text(500, "cannot save");
    }
    let url = format!("{}/{}", base_url(config, request), id);
    created(config, request, &id, &url, &key, expires)
}

fn get_raw(config: &Config, id: &str) -> Response {
    let dir = format!("{}/p", config.data_dir);
    let meta = match read_meta(&format!("{}/{}.meta", dir, id)) {
        Some(m) => m,
        None => return text(404, "paste not found (it may have expired or been read once)"),
    };
    if expired(&meta, now()) {
        remove_item(&dir, id);
        return text(404, "paste not found (it may have expired or been read once)");
    }
    let body = match fs::read(format!("{}/{}.txt", dir, id)) {
        Ok(b) => b,
        Err(_) => return text(404, "paste not found"),
    };
    let burn = meta_u64(&meta, "burn") == 1;
    if burn {
        // Burn after reading: claim the paste by renaming its meta, so only one reader gets it.
        let claimed = format!("{}/{}.meta.burn{}", dir, id, COUNTER.fetch_add(1, Ordering::Relaxed));
        if fs::rename(format!("{}/{}.meta", dir, id), &claimed).is_err() {
            return text(404, "paste not found (it may have expired or been read once)");
        }
        let _ = fs::remove_file(&claimed);
        let _ = fs::remove_file(format!("{}/{}.txt", dir, id));
    }
    let mut r = response(200, "text/plain; charset=utf-8", body);
    r.headers.push((String::from("X-Paste-Lang"), meta.get("lang").cloned().unwrap_or_default()));
    r.headers.push((String::from("X-Paste-Created"), meta_u64(&meta, "created").to_string()));
    r.headers.push((String::from("X-Paste-Expires"), meta_u64(&meta, "expires").to_string()));
    r.headers.push((String::from("X-Paste-Burn"), if burn { String::from("1") } else { String::from("0") }));
    r.headers.push((String::from("X-Robots-Tag"), String::from("noindex")));
    r
}

fn link_meta(config: &Config, id: &str) -> Option<HashMap<String, String>> {
    let dir = format!("{}/l", config.data_dir);
    let meta = read_meta(&format!("{}/{}.meta", dir, id))?;
    if expired(&meta, now()) {
        remove_item(&dir, id);
        return None;
    }
    if !valid_target(meta.get("url").map(|s| s.as_str()).unwrap_or("")) {
        return None;
    }
    Some(meta)
}

fn delete_item(config: &Config, kind: &str, id: &str, request: &Request) -> Response {
    let dir = format!("{}/{}", config.data_dir, kind);
    let meta = match read_meta(&format!("{}/{}.meta", dir, id)) {
        Some(m) => m,
        None => return text(404, "not found"),
    };
    let key = query_param(&request.query, "key");
    let stored = meta.get("key").cloned().unwrap_or_default();
    if key.is_empty() || stored.is_empty() || key != stored {
        return text(403, "wrong delete key");
    }
    remove_item(&dir, id);
    json(200, String::from("{\"ok\":true}"))
}

fn page(config: &Config, name: &str, status: u16) -> Response {
    match fs::read(format!("{}/{}", config.public_dir, name)) {
        Ok(bytes) => response(status, "text/html; charset=utf-8", bytes),
        Err(_) => text(status, reason(status)),
    }
}

fn content_type(path: &str) -> &'static str {
    if path.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if path.ends_with(".js") {
        "text/javascript; charset=utf-8"
    } else if path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".ico") {
        "image/x-icon"
    } else if path.ends_with(".json") {
        "application/json; charset=utf-8"
    } else if path.ends_with(".txt") {
        "text/plain; charset=utf-8"
    } else if path.ends_with(".xml") {
        "application/xml; charset=utf-8"
    } else {
        "application/octet-stream"
    }
}

fn api(config: &Config, limits: &Limits, request: &Request, rest: &str) -> Response {
    let parts: Vec<&str> = rest.split('/').collect();
    let kind = parts[0];
    if kind != "paste" && kind != "link" {
        return text(404, "not found");
    }
    if parts.len() == 1 {
        if request.method != "POST" {
            return text(405, "use POST");
        }
        return if kind == "paste" { create_paste(config, limits, request) } else { create_link(config, limits, request) };
    }
    if parts.len() != 2 || !valid_id(parts[1]) {
        return text(404, "not found");
    }
    let id = parts[1];
    let short = if kind == "paste" { "p" } else { "l" };
    if request.method == "DELETE" {
        return delete_item(config, short, id, request);
    }
    if request.method != "GET" {
        return text(405, "method not allowed");
    }
    if kind == "paste" {
        return text(404, "use /raw/<id>");
    }
    match link_meta(config, id) {
        Some(meta) => json(
            200,
            format!(
                "{{\"id\":{},\"url\":{},\"created\":{},\"expires\":{}}}",
                json_string(id),
                json_string(meta.get("url").map(|s| s.as_str()).unwrap_or("")),
                meta_u64(&meta, "created"),
                meta_u64(&meta, "expires")
            ),
        ),
        None => text(404, "link not found"),
    }
}

fn route(config: &Config, limits: &Limits, request: &Request) -> Response {
    let path = request.path.as_str();
    if path == "/api/health" {
        return text(200, "ok");
    }
    if let Some(rest) = path.strip_prefix("/api/") {
        return api(config, limits, request, rest);
    }
    if request.method != "GET" && request.method != "HEAD" {
        return text(405, "method not allowed");
    }
    if path == "/" {
        return page(config, "index.html", 200);
    }
    if let Some(id) = path.strip_prefix("/raw/") {
        return if valid_id(id) { get_raw(config, id) } else { text(404, "not found") };
    }
    if let Some(id) = path.strip_prefix("/p/") {
        return if valid_id(id) { page(config, "view.html", 200) } else { page(config, "404.html", 404) };
    }
    let name = &path[1..];
    if !valid_static(name) {
        if let Some(id) = name.strip_suffix('+') {
            if valid_id(id) && link_meta(config, id).is_some() {
                return page(config, "preview.html", 200);
            }
        }
        return page(config, "404.html", 404);
    }
    if let Ok(bytes) = fs::read(format!("{}/{}", config.public_dir, name)) {
        return response(200, content_type(name), bytes);
    }
    if name.contains('.') {
        return page(config, "404.html", 404);
    }
    // "/about" serves public/about.html.
    if let Ok(bytes) = fs::read(format!("{}/{}.html", config.public_dir, name)) {
        return response(200, "text/html; charset=utf-8", bytes);
    }
    // Otherwise a short link.
    if valid_id(name) {
        if let Some(meta) = link_meta(config, name) {
            let target = meta.get("url").cloned().unwrap_or_default();
            let mut r = response(302, "text/plain; charset=utf-8", format!("Redirecting to {}\n", target).into_bytes());
            r.headers.push((String::from("Location"), target));
            r.headers.push((String::from("X-Robots-Tag"), String::from("noindex")));
            return r;
        }
    }
    page(config, "404.html", 404)
}

fn handle(mut stream: TcpStream, config: &Config, limits: &Limits) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
    let peer = match stream.peer_addr() {
        Ok(a) => a.ip().to_string(),
        Err(_) => String::from("unknown"),
    };
    match read_request(&mut stream, &peer) {
        Ok(request) => {
            let r = route(config, limits, &request);
            write_response(&mut stream, &r, request.method == "HEAD");
        }
        Err(status) => write_response(&mut stream, &text(status, reason(status)), false),
    }
}

fn main() {
    let host = env_or("HOST", "0.0.0.0");
    let port = env_or("PORT", "18791");
    let data_dir = env_or("DATA_DIR", "data");
    let public_dir = env_or("PUBLIC_DIR", "public");
    let base = env_or("BASE_URL", "");
    let base = base.trim_end_matches('/').to_string();
    let _ = fs::create_dir_all(format!("{}/p", data_dir));
    let _ = fs::create_dir_all(format!("{}/l", data_dir));

    let address = format!("{}:{}", host, port);
    let listener = match TcpListener::bind(address.as_str()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("rapaste: cannot listen on {}: {}", address, e);
            return;
        }
    };
    println!("rapaste listening on http://{}", address);

    let sweep_dir = data_dir.clone();
    let _ = thread::spawn(move || {
        loop {
            sweep(&sweep_dir);
            thread::sleep(Duration::from_secs(600));
        }
    });

    let limits: Limits = Arc::new(Mutex::new(HashMap::new()));
    for stream in listener.incoming() {
        if let Ok(stream) = stream {
            let config = Config { data_dir: data_dir.clone(), public_dir: public_dir.clone(), base_url: base.clone() };
            let limits = limits.clone();
            let _ = thread::spawn(move || handle(stream, &config, &limits));
        }
    }
}
