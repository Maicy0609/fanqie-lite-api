# fanqie-api-collection

[![CI](https://github.com/Maicy0609/fanqie-api-collection/actions/workflows/ci.yml/badge.svg)](https://github.com/Maicy0609/fanqie-api-collection/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Maicy0609/fanqie-api-collection)](https://github.com/Maicy0609/fanqie-api-collection/releases)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue.svg)](LICENSE)

**把番茄小说/短剧/漫画/听书的后端能力变成一个自己能跑的 HTTP 服务**：搜索、书籍目录与正文、短剧取流、漫画图片、评论、账号书架等 78 条文档路径，统一走 `http://127.0.0.1:18921/api/v1/...` + Bearer token，任何前端或脚本都能接。

它移植自 fqapp（现 [novel-sound](https://github.com/ch6vip/novel-sound)）的 Rust 核心，改成独立服务后前端可以多平台复用、前后端分离、并接入第三方工具。当前发布版本 **v0.5.0**，变更见 [`CHANGELOG.md`](CHANGELOG.md)。

## 现在支持什么功能

> 本段随版本及时更新，反映当前 master 的实际能力（78 条文档路径，明细见 [`docs/API.md`](docs/API.md)）。

- **小说**：搜索（含联想词 suggest）、详情、目录、正文（aid=8662 全信封签名主路径，空 body/110 时自动回退 full/novel）、批量章节 batch、章节摘要、本章说
- **短剧**：剧集详情与批量详情、取流（CDN 地址 + `key_hex`，或服务端下载解密缓存）、剧评
- **漫画 / 听书**：漫画图片解密缓存；音频播放、音色列表与时间点；另有书旗（Shuqi）独立源
- **评论**：段评正文与发表（已真实验证）、书评、剧评、回复列表、点赞；上游 comment/list 故障（Code=110001）时段评/书评/剧评自动回退 ugc 接口
- **账号**：书架/历史/阅读进度只读采集（默认开启，可关闭）；书架增删、分组移动、进度同步等账号写（默认关闭，须 `--account-write` 显式开启，均经真实账号验证）
- **Cookie 个性化推荐**：带登录 Cookie 时首页、channels、series-feed 按账号偏好推荐（实测个性化信号强，默认关闭随账号写开关）
- **插件协议**：`GET /api/v1/capabilities` 声明协议版本、能力清单与 signed 路由映射（运行时未实现）
- **运维面**：`/healthz` `/readyz` 探针、Prometheus `/metrics`、`/admin` 管理页面、Docker 部署；Bearer token 鉴权必填

## 能不能用：先看这三条

- **状态**：个人/小团队自托管项目，独立维护中。核心与上游冻结基线 `11f463a9` 的关系以文件为单位登记：81 个文件逐字节一致，其余偏离、未搬运与本地独有文件见 [[`docs/UPSTREAM.md`](docs/UPSTREAM.md)](docs/UPSTREAM.md) §3。
- **上游随时可能改协议或轮换签名密钥**，届时接口会失效，只能更新本项目；失效时要改的常量清单在 [`docs/UPSTREAM.md`](docs/UPSTREAM.md) §6。
- **单实例设计，适合个人或小团队**：多实例会各自注册设备、放大上游风控风险（详见文末「部署前必须知道」）。

## 仓库结构（workspace）

| 成员 | 用途 |
|---|---|
| [`crates/fqapi-core`](crates/fqapi-core) | 移植的核心库：签名、设备池、上游请求、解密、端点分发（`publish = false`，不发布 crates.io） |
| [`crates/fqapi-server`](crates/fqapi-server) | HTTP 外壳，产出二进制 `fqapi-server`：鉴权、管理页、健康/指标、配置 |

另有 `clients/python/` 参考客户端、`deploy/` Docker 示例、`docs/` 接口与运维手册；代理/贡献者先读 [`AGENTS.md`](AGENTS.md)。

## 环境要求

- Rust 工具链由 `rust-toolchain.toml` 钉死为 **1.100.1**（含 rustfmt/clippy），rustup 会自动切换；项目未声明 MSRV，不要用更旧工具链硬编
- 或直接用 Docker（见下方「部署（Docker）」），不需要本地 Rust
- 运行时需要能访问上游的网络；首次启动会在后台注册设备池（最少 5 个条目）

## 快速开始

从源码构建并运行（产物 `target/release/fqapi-server`）：

```bash
git clone https://github.com/Maicy0609/fanqie-api-collection.git
cd fanqie-api-collection
cargo build --release --workspace --locked
./target/release/fqapi-server --token change-me --data-dir ./data
```

开发时也可以 `cargo run -p fqapi-server -- --token change-me --data-dir ./data`。

另开终端验证（`healthz` 不需要 token，设备池还没注册完时 `devices` 为 0 也正常）：

```bash
curl http://127.0.0.1:18921/healthz
# {"devices":0,"status":"ok"}
curl -H "Authorization: Bearer change-me" \
     "http://127.0.0.1:18921/api/v1/search?query=%E5%89%91%E6%9D%A5"
```

未通过 `FQ_POOL_KEY` 注入且不存在 `data/pool.key` 时，首次启动会生成该文件。服务随后
在后台把设备池补到最少 5 个条目；注册耗时取决于上游与网络。`/readyz` 在池中出现
第一个条目后即可返回 200，不必等满 5 个；该计数不验证条目的 `secret_key` 是否非空，
所以 ready 不等于每个条目都可用于解密。没有启动参数 token（`--token` /
`FQ_API_TOKENS`）会直接拒绝启动 —— 一个不鉴权的监听端口等于把本机的设备身份借给任何人。

### 五分钟上手链路

服务跑起来后（下例 token 用 `fqtest`，正式部署换自己的），一条完整链路：
搜索 → 详情 → 目录 → 正文 → 段评。响应多为上游形状透传，关键字段在每步注明。

```bash
export T=fqtest B=http://127.0.0.1:18921/api/v1
# 1 搜索：条目在 search_tabs[].data[].book_data，取 book_id
curl -s -H "Authorization: Bearer $T" "$B/search?query=%E5%89%91%E6%9D%A5" | head -c 600
# 2 详情
curl -s -H "Authorization: Bearer $T" "$B/books/<book_id>/detail" | head -c 600
# 3 目录：data.item_data_list[]，每项取 item_id 与 version（= item_version）
curl -s -H "Authorization: Bearer $T" "$B/books/<book_id>/directory" | head -c 600
# 4 正文：带 book_id，空 body/110 时自动回退 full/novel
curl -s -H "Authorization: Bearer $T" "$B/chapters/<item_id>?book_id=<book_id>" | head -c 600
# 5 段评计数 map：先看哪段有评论（para_id 是正文 <p idx="N"> 的段落 ID，非序号）
curl -s -H "Authorization: Bearer $T" "$B/chapters/<item_id>/reviews?item_version=<version>"
# 6 段评正文
curl -s -H "Authorization: Bearer $T" \
  "$B/chapters/<item_id>/paragraphs/<para_id>/comments?book_id=<book_id>&item_version=<version>&count=5"
```

业务错误可能 HTTP 200 且 `code != 0`，客户端必须看 body 的 `code`，不能只看状态码；
段评回退时响应是 `data.comments[]`，与正常 `data.data_list[]` 形状不同，需兼容两种。

### Cookie 获取与保管（账号功能）

本服务定位**用户自己设备自托管**，不向外提供服务；Cookie 只在你自己的设备与
上游之间流转，可以安全存在本地，但仍按凭据保护（不要提交进仓库、不要贴进日志/issue）。

- **网页版 Cookie 通吃**：浏览器登录 fanqienovel.com 后，DevTools →
  Application → Cookies 复制整串（须含 `sessionid` 与
  `passport_csrf_token`），实测可用于书架/进度/个性化/段评发表全部账号功能，
  不需要另一套 App 凭证。写接口 CSRF 头名是 `x-tt-passport-csrf-token`
  （服务端自动提取；`x-secsdk-csrf-token` 单独或双头并存均 403）。
- **扫码登录（推荐）**：管理页 `/admin`「番茄 Cookie」区点「扫码登录」
  （`POST /admin/api/cookie/login`），后端用本机 Chrome/Edge 以独立 profile
  （`<data-dir>/browser-profile`）打开作家登录页
  `fanqienovel.com/main/writer/login`，你正常登录（网页内可扫码），后端经
  CDP 检测到登录态后自动加密保存并关闭窗口；启动等待与登录等待分开计时，
  超时不会关掉你正在用的窗口，再次点「扫码登录」会复用该窗口继续检测，
  不用开 DevTools 复制；进度在管理页状态与 `/admin/api/state` 的
  `cookie.login`。profile 会保留，Cookie 快过期时点「静默续期」无头重开
  同一 profile 刷新；登录态失效则重新扫码。找不到浏览器时用 `FQ_BROWSER`
  指定路径。无管理页场景也保留子命令 `fqapi-server login [--renew]`。
- **无桌面 Linux 兜底**：扫码登录需要图形桌面（Windows/macOS 直接可用；
  Linux 需 `DISPLAY`/`WAYLAND_DISPLAY`，无桌面时接口干净报错并引导兜底，
  不会挂起）。兜底两条：①在有桌面的机器登录复制 Cookie，管理页手动粘贴；
  ②此前扫码登录过的 profile 还在时，「静默续期」无头刷新，无需桌面。
- **手动粘贴（兜底）**：打开管理页 `/admin` 登录，页面「番茄 Cookie」区有获取步骤，
  粘贴整串（或请求头 `Cookie: ...` 整行）保存即可。保存后以 pool key
  加密落盘 `<data-dir>/cookie.enc`（Unix `0600`），管理页永不回显、只显示
  是否已保存/是否含 CSRF；可随时删除。
- 账号路由请求体没带 Cookie 时自动使用已保存的，带了则以请求体为准；
  Cookie 不进日志。账号写与个性化默认关闭，须 `--account-write` 显式开启。
  细节见 [`docs/ACCOUNT-WRITE-API.md`](docs/ACCOUNT-WRITE-API.md)。

### 数据目录

```
data/
├─ config/config.json       # 缺失时写入默认值，不会覆盖已有文件
├─ config/filter.json       # 同上
├─ config/device_pool.json  # 设备池；首次保存后出现，有密钥时 AES-256-CBC + HMAC-SHA256 加密
├─ pool.key                 # 池加密密钥（64 hex 字符；外部注入时可不存在）
├─ tokens.json              # 管理页添加的运行时令牌（明文 JSON；启动参数令牌不落盘）
├─ cookie.enc               # 保存的番茄 Cookie（pool key 加密；未保存时不存在）
├─ browser-profile/         # 扫码登录的专用浏览器 profile（保留供 --renew 静默续期）
├─ src/                     # 媒体缓存及 .cachefmt-v2* 迁移标记
├─ rust.log                 # 核心日志，1 MiB 轮转
└─ rust.log.1               # 上一份核心日志（轮转后出现）
```

**`pool.key` 与加密的 `device_pool.json` 必须成对备份**。池已加密但完全没有可用密钥时，
服务端拒绝启动，而不是生成新密钥。密钥存在但不正确是另一种情况：旧池会被改名备份，
服务可能以空池启动并重新注册，恢复时不要把错误密钥当成正确备份。也可以用
`FQ_POOL_KEY` 从外部注入，此时不需要 `pool.key` 文件；若还要保留管理页添加的运行时
令牌，备份还应包含 `tokens.json`，并按凭据文件保护整个备份。

### 上游身份（`config.json`，可选）

`<data-dir>/config/config.json` 的 `upstream` 段用于在上游升版本时调整**设备注册**指纹，
不必重新编译：

```json
{
  "algorithm_type": "8404",
  "port": 0,
  "upstream": {
    "version_name": "7.1.3.32",
    "version_code": 71332,
    "user_agent": "com.dragon.read/{version_code} (Linux; U; Android {os_version}; {device_type})"
  }
}
```

- 段缺失、写 `null` 或字段留空时回落到内置的 `6.5.1.32` / `65132`，与旧版本逐字节一致。
- `version_name` 与 `version_code` 是同一版本号的两种写法，只配一个会拒绝启动；
  `manifest_version_code`、`update_version_code` 未写时跟随 `version_code`。
- 未知字段、非对象形状同样是启动错误，避免"改了配置看起来没生效"。
- `user_agent` 支持 `{version_code}`（别名 `{manifest_version_code}`）、`{os_version}`、
  `{device_type}` 占位符；整段留空则使用内置模板。
- 改版本号后，池里用其他版本号注册的设备会在下次启动时退役并重新注册（旧池文件里该字段
  为空表示"版本未知"，会保留，不会整池清空）。该段只影响设备注册；书籍、搜索、视频等
  端点仍带各自的固定版本号。

### 参数

| 参数 | 默认 | 说明 |
|---|---|---|
| `--data-dir` | `./data` | 设备池、媒体缓存、日志、池密钥 |
| `--listen` | `127.0.0.1:18921` | 监听地址 |
| `--token` | — | API 令牌，可重复或用逗号分隔 |
| `--anonymous-read` | 关 | 按路径放行非例外路由；会同时公开 `/metrics`，见下方鉴权说明 |
| `--max-concurrency` | `60` | dispatch 并发上限；排队无单独上限，流式媒体传输不占槽位 |
| `--timeout` | `60` | dispatch 秒数上限；不含排队、读请求体和流式响应传输 |
| `--cors-origin` | 无 | 允许的跨域源，可重复或用逗号分隔 |
| `--upstream-origin` | 无 | 把普通上游请求改写到该地址（离线测试 / 自建 mock）；account 路由不改写，隔离测试时应同时关闭 account 路由 |
| `--pretty-json` | 关 | 缩进 dispatch 返回的缓冲 JSON（调试用；会改变响应字节） |
| `--gzip-json` | 关 | 按 `Accept-Encoding` 对大于 256 字节的 JSON 响应 gzip 压缩 |
| `--no-account-routes` | 关（即 account 路由默认开启） | 关闭 `/api/v1/account/*`，关闭后返回 403 |
| `--account-write` | 关 | 开启账号写（书架增删/分组、进度、评论）与 Cookie 个性化推荐（首页/channels/series-feed）8 条路由，会改账号状态；书架增删/分组与进度同步已真实验证并恢复，段评发表已真实验证（2026-12-19）；`FQ_ACCOUNT_WRITE=1` 等效，旧名 `--experimental-account-write` / `FQ_EXPERIMENTAL_ACCOUNT_WRITE=1` 保留别名，`--no-account-routes` 一并关闭 |

对应环境变量为 `FQ_DATA_DIR`、`FQ_LISTEN`、`FQ_API_TOKENS`、`FQ_ANONYMOUS_READ`、
`FQ_MAX_CONCURRENCY`、`FQ_TIMEOUT_SECS`、`FQ_CORS_ORIGINS`、`FQ_UPSTREAM_ORIGIN`、
`FQ_PRETTY_JSON`、`FQ_GZIP_JSON`、`FQ_ACCOUNT_ROUTES`、`FQ_ACCOUNT_WRITE`（旧名 `FQ_EXPERIMENTAL_ACCOUNT_WRITE` 别名）；`FQ_POOL_KEY` 单独注入池密钥。
token 与 CORS 环境变量会与命令行值合并，不是二选一。布尔环境变量中，
`FQ_ANONYMOUS_READ`、`FQ_PRETTY_JSON`、`FQ_GZIP_JSON`、`FQ_ACCOUNT_WRITE`（旧名 `FQ_EXPERIMENTAL_ACCOUNT_WRITE`）仅 `1` / `true` 表示开启；
`FQ_ACCOUNT_ROUTES` 只能关闭，仅 `0` / `false` / `no` / `off` 生效，未知值保持默认开启。

### 鉴权

默认情况下，公开监听器上的 dispatch 路由与 `/metrics` 要求
`Authorization: Bearer <token>`；`/admin/api/*` 使用独立的登录会话。例外与当前实现细节如下：

- `/healthz`、`/readyz` 永远开放（探针没有令牌）。
- `--anonymous-read` 按路径放行，除 `/api/v1/account/*`、`/src` 与 `/src/*`、
  设备绑定写路由外，其余路径免 token；这包括 `/metrics`、核心 `/health` 和未知路径。
  它不按 HTTP 方法区分“只读”，因此不要把该开关当成完整的只读安全边界；不需要公开
  metrics 时，不要在不可信网络上启用它。
- `/src/*`（缓存媒体）永远要令牌 —— 它是内容本身，不是元数据，`--anonymous-read`
  不应该把已缓存的剧集公开出去。
- account 路由默认开启；不需要账号采集时，用 `--no-account-routes` 或
  `FQ_ACCOUNT_ROUTES=0` 关闭。

### 媒体

服务端有两条媒体路径，由客户端按请求选择，不需要服务端开关：

| 路径 | 行为 | 适用 |
|---|---|---|
| `GET /api/v1/videos/{id}?mode=stream` | 返回 CDN 地址 + `key_hex`，**服务端不落地** | 客户端能自己解 CENC（原生 App） |
| `GET /api/v1/videos/{id}` | 服务端下载并缓存，返回 `/src/{id}.mp4`、`.m4s` 或 `.ts`；CENC 文件保持密文并在 `/src` 按 Range 解密，clear 文件按原字节保存 | 客户端不想管解密；支持离线 |
| `GET /api/v1/manga/{id}` | 通常解密图片并返回 `/src/img_{sha256}.<ext>`；特定 fallback 可返回远程图片 URL | 漫画没有完整的透传模式 |

缓存统一放在 `<data-dir>/src`。已完成视频与漫画图片的预算为 512 MiB，淘汰主要按文件
修改时间而非播放访问时间；prune 异步执行、可能因已有 prune 在运行而跳过，刚下载的
文件在该轮还会被豁免，所以目录可能暂时超过预算。`.part` / `.tmp`、sidecar、迁移标记
和无关文件不计入该预算。CENC 视频以密文落盘，内容密钥放在同名 `.key` sidecar，
`/src/*` 按 `Range` 在内存解密；clear 视频和解密后的漫画图片会以明文存在于缓存。
`/src/*` 支持 `Range`，可以直接喂给 `<video>` 或播放器。

```bash
# 浏览器/标签发不了 header，媒体路径接受 query 形式的凭证
curl -H "Range: bytes=0-1023" \
     "http://127.0.0.1:18921/src/<id>.mp4?token=change-me"
```

`?token=` 只在 `/src/*` 生效，打 API 会被拒绝；若请求同时带了可解析但错误的
Bearer token，服务不会再回落到 query token。媒体响应带
`Referrer-Policy: no-referrer` 和 `Cache-Control: private, max-age=3600`。

### 响应编码（可选）

两项都默认关闭，对现有客户端零影响：

| 开关 | 作用 |
|---|---|
| `--pretty-json` / `FQ_PRETTY_JSON=1` | 把 dispatch 返回的缓冲 `application/json` 重新缩进，方便浏览器直连排查字段 |
| `--gzip-json` / `FQ_GZIP_JSON=1` | 按 `Accept-Encoding` 对 JSON 响应做 gzip，响应带 `Vary: Accept-Encoding` |

- pretty 只处理 dispatch 返回的缓冲 `application/json`，包括未知路径和 `/src` 的错误
  信封；auth 错误、admin JSON、health 与 metrics 不走这条路径。JSON 解析失败时原样返回。
- gzip 是最外层中间件，覆盖所有大于 256 字节的 `application/json`，包括足够大的
  admin API JSON；媒体、admin HTML、metrics 文本不压缩。压缩级别保持 tower-http 默认值。
- 美化会改变响应字节，程序化客户端如果按字节比对就不要开；两个开关可以同时用，
  客户端解压后看到的是美化后的 JSON。

```bash
# 浏览器之外想看缩进后的 JSON（curl 会自动解压）
curl --compressed -H "Authorization: Bearer <token>" \
     "http://127.0.0.1:18921/api/v1/search?query=%E5%89%91%E6%9D%A5"
```

## 部署（Docker）

```bash
export FQ_API_TOKENS=$(openssl rand -hex 32)
docker compose -f deploy/docker-compose.yml up -d --build
curl -fsS http://127.0.0.1:18921/healthz
```

不用 compose 时：

```bash
docker build -t fanqie-api-collection:local .
docker run -d --name fqapi -p 127.0.0.1:18921:18921 \
  -v fqapi-data:/data -e FQ_API_TOKENS="$FQ_API_TOKENS" \
  fanqie-api-collection:local
```

镜像以非 root（uid 10001）运行，`/data` 是卷。**卷要备份**：里面有池密钥、设备池，
以及可能存在的运行时 token。示例默认启用 account 路由；不需要账号采集时，在 compose
环境中加 `FQ_ACCOUNT_ROUTES: "0"`。

跑一遍容器冒烟：

```bash
scripts/smoke.sh fanqie-api-collection:local
```

它抽查 `/healthz`、若干匿名请求 401、有效令牌和 `?token=` 不能打开 API 路由；
`/readyz` 只报告不判定。有效令牌的搜索检查在未设置不可达/mock
`FQ_UPSTREAM_ORIGIN` 时可能访问真实上游，所以本地运行不保证完全离线。

镜像里带 `LICENSE` 与 `NOTICE`，但这不等于镜像内附带对应源码。分发镜像或二进制时，
还必须按 GPL-3.0 §6 提供该构建对应的完整源码或合规的源码获取方式，见发布检查单。

## 管理页面

浏览器打开 `http://<host>:18921/admin`，用任意一个 API 令牌登录。

能看到：

- **设备池** —— device_id / install_id / 最后使用 / 使用次数 / 是否有密钥；空了可以一键补齐
- **令牌** —— 列表、添加、删除；页面加的令牌存进 `<data-dir>/tokens.json`，重启仍有效
- **最近请求** —— 方法 / 路径 / 状态 / 耗时，页面最多显示 100 条（内存环容量 200 条）
- 缓存占用、版本、就绪状态

会话是 HttpOnly Cookie，12 小时过期，进程重启即失效。`secret_key` 从不出现在页面上
（只给"是否有密钥"），启动参数提供的令牌不能在页面删除——它是令牌被误删光之后的退路。
删除运行时 token 不会注销已经登录的管理页会话；怀疑会话泄漏时应重启进程。

## 日志

两个出口，同一行格式：

| 出口 | 内容 |
|---|---|
| stdout | 核心日志 + 访问日志，容器直接 `docker logs` 看 |
| `<data-dir>/rust.log` | 只有核心日志，1 MiB 轮转、1 份备份 |

访问日志通常一行一请求：`[I] <iso> access: GET /api/v1/search 200 42ms`；CORS
preflight 等由外层中间件直接处理的请求可能不进入该日志。耗时包含排队、读请求体、
dispatch 与响应对象构造，不含流式媒体传输和外层 gzip/CORS 处理。它**故意不写文件**，
也**不记录 query string**，因为媒体 URL 里带令牌。

## 目录

```
crates/fqapi-core/     # 从 fqapp/rust 移植的核心（偏离见 docs/UPSTREAM.md §3）
  src/runtime/         # 进程级状态：init / shutdown / 取消 / 超时
  src/dispatch.rs      # 唯一分发器（Request -> Response，HTTP 形状）
  src/endpoints/       # 56 个已注册 API / 78 条文档路径（含书旗 4 条、1 条未实现路径）
  src/sign/            # x-argus / x-ladon / x-gorgon / simon / sm3 / 短剧 V5
  src/device/          # 设备池 + 四步注册 + 池文件加密
  src/upstream/        # 带签名的 HTTP、设备轮换、CM/DH 握手、播放门与预算
  tests/ testdata/     # 多数与上游逐字节一致，另有本地独有测试；以 baseline 清单为准
crates/fqapi-server/   # HTTP 外壳（新增）
  src/config.rs        # 命令行 / 环境变量
  src/poolkey.rs       # 池密钥的解析、生成与迁移判定
  src/http.rs          # axum 路由、dispatch 适配、流式文件、CORS、访问日志
  src/auth.rs          # Bearer 鉴权；媒体路径额外接受 ?token=
  src/tokens.rs        # 令牌存储：启动参数 + 页面添加，持久化
  src/history.rs       # 最近请求的内存环形缓冲
  src/admin.rs         # /admin 路由与 JSON API
  src/admin_page.html  # 管理页面（单文件，无构建步骤）
  src/health.rs        # /healthz /readyz
  src/metrics.rs       # /metrics Prometheus 文本
  src/main.rs          # 启动顺序、预热、信号与优雅退出
clients/python/        # 参考客户端（纯标准库）+ e2e / live probe
scripts/               # smoke、API 文档与上游基线检查、漂移监测
deploy/                # docker-compose 示例
.github/workflows/     # CI：fmt+clippy / test / 文档契约 / e2e / 镜像
docs/
  API.md                 # 当前接口手册
  OPERATIONS.md          # 当前运维手册
  DEVELOPMENT.md         # 当前开发与合并流程
  UPSTREAM.md            # 上游基线、偏离登记与验证记录
  UPSTREAM-PROFILE.md    # 协议异常排查清单
  PLUGIN-PROTOCOL.md     # 插件协议阶段 0–1 与后续生态路线
  CODING.md              # 实现原则
  backend-analysis.md    # 历史快照：旧上游后端分析
  PORTING-ANALYSIS.md    # 历史方案：移植分析与阶段计划
  CLIENT-MIGRATION.md    # 未实施方案：前端 FFI 到 HTTP 的迁移评估
```

## 客户端

`clients/python/` 是一个纯标准库的参考实现和端到端测试驱动器；它只覆盖常用子集，
不是 78 条路径的完整客户端，接口契约以 [`docs/API.md`](docs/API.md) 为准：

```bash
export FQ_API_TOKEN=your-token
python clients/python/fqapi_client.py search 剑来
python clients/python/fqapi_client.py directory <book_id>
```

```python
from fqapi_client import FqapiClient

api = FqapiClient("http://127.0.0.1:18921", "your-token")
api.search("剑来")["search_tabs"]   # 搜索条目主要在 search_tabs[]，顶层 data 可能为空
api.media_url("/src/img_abc.jpg")   # 自动带上 ?token=
```

移植自己的前端时可参考 `docs/CLIENT-MIGRATION.md` 的未实施方案；多数路径保持上游形状，
但媒体 URL、鉴权、account 路由和部分响应归一化仍需逐项适配，不能假设业务代码零改动。

## 验证

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked             # 当前基线 490 passed（2 ignored）
python scripts/check_api_doc.py
python scripts/check_upstream_blobs.py
cd clients/python && python -m unittest
# 需要真二进制时显式指定，避免误用旧的 release 二进制：
python clients/python/e2e.py --binary target/debug/fqapi-server
```

`check_api_doc.py` 是结构性检查：核对文档路径片段、参数名、注册关系和少数必填项，
不证明默认值、枚举、响应字段、状态码或鉴权语义全部正确。加
`--base-url http://127.0.0.1:18921 --token <token>` 会探测 75 条已实现文档路径是否
返回 404，跳过 1 条已知未实现路径。

CI（`.github/workflows/ci.yml`）跑五道门槛：fmt+clippy、cargo test、API 文档契约+
上游基线+客户端单测、端到端、容器构建+冒烟。只改 Markdown/docs 不会自动触发，
需要时从 Actions 页面手动 `Run workflow`；本地提交仍应按 [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) 跑门禁。

## 部署前必须知道

- 默认视频路径会在服务端缓存整集。CENC 文件保持密文、密钥在同名 `.key` sidecar，
  `/src` 按 `Range` 在内存解密；clear 视频与解密漫画图会明文留在缓存。已完成媒体预算
  512 MiB，但目录可能暂时超过。若客户端自己能解 CENC，可用 `?mode=stream` 避免落地。
- account 路由默认开启并转发用户上游 Cookie；不需要时显式关闭。
- 旧版本留下的明文视频缓存会在升级后首次启动时清理（`.cachefmt-v2` 标记），这些缓存需要
  客户端重新请求 `/api/v1/videos/{id}` 生成。
- **单实例设计。** 多实例会各自注册设备，上游看到 N 倍注册量，更容易触发风控。
- 池里 5–20 个身份共享同一个出口 IP，比单设备更容易被风控识别。适合个人或小团队。
- **上游随时可能改协议或轮换签名密钥**，届时只能更新本项目。失效时要改的常量清单在
  [`docs/UPSTREAM.md`](docs/UPSTREAM.md) §6。
- 一条路由在上游就没有实现，调用会返回 `404 unsupported api type`：
  `/api/v1/articles/{id}`。联想词 `search/suggest` 已于 2026-12-13 独立实现。
- 分发二进制或镜像受 GPL-3.0 约束：必须同时提供对应源码。

## 文档导航

当前权威文档：

- **接口怎么调** → [`docs/API.md`](docs/API.md)
- **怎么部署与排障** → [`docs/OPERATIONS.md`](docs/OPERATIONS.md)
- **怎么开发与合并** → [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md)
- 改了上游哪些地方、怎么验证的 → [`docs/UPSTREAM.md`](docs/UPSTREAM.md)
- 协议异常先查什么 → [`docs/UPSTREAM-PROFILE.md`](docs/UPSTREAM-PROFILE.md)
- 插件协议与移植阶段 → [`docs/PLUGIN-PROTOCOL.md`](docs/PLUGIN-PROTOCOL.md)
- 账号写与个性化推荐 → [`docs/ACCOUNT-WRITE-API.md`](docs/ACCOUNT-WRITE-API.md)

历史或未实施方案：`docs/backend-analysis.md`、`docs/PORTING-ANALYSIS.md`、
`docs/CLIENT-MIGRATION.md`。它们保留决策背景，不代表当前实现。

## 许可

GPL-3.0。本项目是 ch6vip/fqapp 的衍生作品，详见 `NOTICE` 与 `LICENSE`。

与内容提供方无隶属关系。本项目不内置内容库；运行时会按请求缓存媒体与解密图片，部署者应自行评估存储与分发责任。
