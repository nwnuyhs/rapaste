# rapaste — a pastebin and URL shortener written in Rattle

**English** | [中文](README.zh-CN.md)

rapaste is a small, open-source **pastebin + URL shortener** whose backend is written in [Rattle](https://github.com/anthropics/rattle), Anthropic's verified, Rust-like programming language, and **compiled with the Rattle compiler**.

**Demo:** http://23.95.248.26:18791

- Paste text or code: line-numbered viewer, raw URL, Chinese/English UI
- **Read-once** pastes that delete themselves after the first view
- **Expiry** from 10 minutes to 30 days, or never
- **Short links** with custom aliases, and a **preview**: add `+` to a short link to see where it goes
- **curl-friendly**, no sign-up, a delete key for everything you create
- One source file, Rattle standard library only, no third-party crates

## Use it from the command line

```sh
# paste a file (prints the URL)
curl --data-binary @main.rs "http://23.95.248.26:18791/api/paste?lang=rust"

# read it back
curl http://23.95.248.26:18791/raw/<id>

# shorten a link
curl --data "https://github.com/anthropics/rattle" http://23.95.248.26:18791/api/link
```

| Request | What it does |
|---|---|
| `POST /api/paste?lang=&expire=&burn=1` | Body is the text. Returns the paste URL. `expire`: 600, 3600, 86400, 604800 (default), 2592000, or 0 for never |
| `POST /api/link?expire=&alias=` | Body is the long URL (http/https). Returns the short URL |
| add `&format=json` | Returns `{"id","url","delete","expires"}` |
| `GET /raw/<id>` | The paste as `text/plain` |
| `GET /p/<id>` | The paste viewer |
| `GET /<id>` · `GET /<id>+` | Follow a short link · preview it |
| `DELETE /api/paste/<id>?key=` | Delete with your key (same for `/api/link/<id>`) |

## Build it with Rattle

The source is one file, [`src/main.rs`](src/main.rs), in Rattle's Rust dialect. With Docker, one command compiles it:

```sh
./scripts/build-rattle.sh
# or:
docker run --rm -v "$PWD":/src ghcr.io/nwnuyhs/rattle rattle-run --build-only --release -o rapaste src/main.rs
```

It takes about **0.6 s** and produces a **444 KB static x86-64 Linux binary**. The image ([rattle-docker](https://github.com/nwnuyhs/rattle-docker)) holds the anthropics/rattle `3237c1496` toolchain; its compiler's SHA-256 `f33002fb…47e0` matches independent bootstraps in [anthropics/rattle#13](https://github.com/anthropics/rattle/issues/13). This is an **unproved** build: Rattle checks no proofs for it.

The same file also builds with rustc (`cargo build --release`).

## Run it

```sh
PORT=18791 DATA_DIR=./data PUBLIC_DIR=./public ./rapaste
```

| Variable | Default | |
|---|---|---|
| `PORT` / `HOST` | `18791` / `0.0.0.0` | Where to listen |
| `DATA_DIR` | `data` | Pastes in `p/`, links in `l/`, one file each |
| `PUBLIC_DIR` | `public` | The web pages |
| `BASE_URL` | (from the `Host` header) | e.g. `https://paste.example.com`, used in returned URLs |

Behind a reverse proxy on the same machine, rapaste reads the client address from `X-Real-IP` / `X-Forwarded-For` for rate limiting. A systemd unit is in [`deploy/rapaste.service`](deploy/rapaste.service).

**Limits:** pastes up to 1 MB of UTF-8 text, 60 new pastes or links per address per hour, 50,000 of each in total. Expired items are swept every 10 minutes.

## More Rattle projects

- [ranotion](https://github.com/nwnuyhs/ranotion): a Notion clone with a Rattle backend
- [rattle-docker](https://github.com/nwnuyhs/rattle-docker): the Rattle compiler in one `docker run`
- [Rattle 中文教程](https://www.kehan.cc/8019.html): a Chinese Rattle tutorial

## License

Apache-2.0. Unofficial; not affiliated with Anthropic.
