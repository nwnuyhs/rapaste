# rapaste：Rattle 版 Pastebin + 短链接

[English](README.md) | **中文**

rapaste 是一个开源的 **Pastebin（贴代码）+ 短链接**服务。后端用 Anthropic 推出的可验证、类 Rust 编程语言 [Rattle](https://github.com/anthropics/rattle) 编写，并**用 Rattle 编译器编译**。

**演示站：** http://23.95.248.26:18791

- 贴文本或代码：带行号的查看页、纯文本地址、中英文界面
- **阅后即焚**：看一次就自动删除
- **有效期**：10 分钟到 30 天，或者永久
- **短链接**：支持自定义后缀；在短链后面加 `+` 可以**先预览目标地址**
- **支持 curl**，无需注册，创建的内容都有专属删除密钥
- 只有一个源文件，只用 Rattle 标准库，没有第三方依赖

## 命令行用法

```sh
# 上传一个文件（返回链接）
curl --data-binary @main.rs "http://23.95.248.26:18791/api/paste?lang=rust"

# 读取纯文本
curl http://23.95.248.26:18791/raw/<id>

# 生成短链接
curl --data "https://github.com/anthropics/rattle" http://23.95.248.26:18791/api/link
```

| 请求 | 作用 |
|---|---|
| `POST /api/paste?lang=&expire=&burn=1` | 请求体是文本，返回链接。`expire` 可选 600、3600、86400、604800（默认）、2592000，0 表示永久 |
| `POST /api/link?expire=&alias=` | 请求体是长链接（http/https），返回短链接 |
| 加上 `&format=json` | 返回 `{"id","url","delete","expires"}` |
| `GET /raw/<id>` | 纯文本内容 |
| `GET /p/<id>` | 查看页面 |
| `GET /<id>` · `GET /<id>+` | 跳转短链接 · 预览目标地址 |
| `DELETE /api/paste/<id>?key=` | 用删除密钥删除（短链用 `/api/link/<id>`） |

## 用 Rattle 编译

源码只有一个文件 [`src/main.rs`](src/main.rs)，用 Rattle 的 Rust 方言编写。装了 Docker 的话，一条命令就能编译：

```sh
./scripts/build-rattle.sh
# 或者：
docker run --rm -v "$PWD":/src ghcr.io/nwnuyhs/rattle rattle-run --build-only --release -o rapaste src/main.rs
```

编译约 **0.6 秒**，产物是 **444 KB 的静态 x86-64 Linux 程序**。镜像 [rattle-docker](https://github.com/nwnuyhs/rattle-docker) 里是官方 commit `3237c1496` 的工具链，编译器 SHA-256 `f33002fb…47e0` 与 [anthropics/rattle#13](https://github.com/anthropics/rattle/issues/13) 中多人独立自举的结果一致。这是**未做证明**的构建。

同一个文件也能用 rustc 编译（`cargo build --release`）。

## 运行

```sh
PORT=18791 DATA_DIR=./data PUBLIC_DIR=./public ./rapaste
```

| 环境变量 | 默认值 | 说明 |
|---|---|---|
| `PORT` / `HOST` | `18791` / `0.0.0.0` | 监听地址 |
| `DATA_DIR` | `data` | 贴的内容在 `p/`，短链在 `l/`，一条一个文件 |
| `PUBLIC_DIR` | `public` | 网页文件 |
| `BASE_URL` | 取自 `Host` 请求头 | 例如 `https://paste.example.com`，用于返回的链接 |

放在同一台机器的反向代理后面时，会从 `X-Real-IP` / `X-Forwarded-For` 读取访客地址用于频率限制。systemd 配置见 [`deploy/rapaste.service`](deploy/rapaste.service)。

**限制：** 单条最大 1 MB 的 UTF-8 文本；每个地址每小时最多新建 60 条；贴的内容和短链各最多 5 万条。过期内容每 10 分钟清理一次。

## 更多 Rattle 项目

- [ranotion](https://github.com/nwnuyhs/ranotion)：Rattle 版 Notion
- [rattle-docker](https://github.com/nwnuyhs/rattle-docker)：一条 `docker run` 编译 Rattle
- [Rattle 中文教程](https://www.kehan.cc/8019.html)

## 许可证

Apache-2.0。个人开源项目，与 Anthropic 无关。
