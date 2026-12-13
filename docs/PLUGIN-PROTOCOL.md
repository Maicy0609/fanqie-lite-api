# 插件协议：阶段 0–1 已落地，阶段 2–5 待生态

本文记录公开 Rust 插件移植的来源、协议契约和后续路线。当前决定是**混合路线**：
以本项目自己的 v2 契约为核心，只保留上游 v1 的字段映射表；不承诺运行上游插件包。
阶段 0（来源与许可）和阶段 1（协议契约）已完成；插件运行时（阶段 2–5）留待以后，
取决于上游插件生态是否出现值得兼容的第三方贡献。

## 阶段 0：来源与许可

静态复核基线：`ch6vip/novel-sound@49db0a5`（2026-12-13）。公开仓许可证为
GPL-3.0，与本项目一致。本阶段**没有复制上游代码**；下表登记借鉴对象，后续若复制
代码，必须保留版权/许可声明，并在 `NOTICE` 与本文追加登记。

| 上游文件 | 借鉴内容 | 本项目落点 | 状态 |
|---|---|---|---|
| `native/plugin_host/src/lib.rs` | manifest 字段、capabilities、signed 路由映射、fuel/memory 上限 | 本文 + `crates/fqapi-server/src/capabilities.rs` | 契约借鉴，未复制实现 |
| `native/plugin_host/src/storage.rs` | `(plugin_id, publisher)` 命名空间隔离 | 阶段 3 设计 | 未实现 |
| `native/plugin_host/tests/zip_safety.rs` | ZIP 安全校验清单 | 阶段 2 设计 | 未实现 |
| `NOVEL_PLUGINS.md` | 能力矩阵、信任模型描述 | 本文能力表 | 契约借鉴 |
| `plugins/short_drama_discover/` | guest ABI 形状（alloc/invoke/envelope） | 阶段 5 设计 | 示例为 mock 数据，不复用 |

明确不合并：闭源 `prebuilt/core` 二进制、官方 `novel_official.zip`、Flutter 壳与
Dart FFI、C CENC 库、audio tempo/TTS 等平台代码。

复核中确认的三个上游缺陷，本项目不继承：

- `http_request` 是假成功桩（白名单内直接返回空 JSON，并不联网）；
- `manifest.sig` 只检查存在与 `publisher` 前缀，没有 Ed25519 验签，
  `official:` 信任等级可伪造；
- signed 转发不带 capability/Bearer，loopback 鉴权口径不一致。

## 阶段 1：v2 协议契约

### 能力清单端点

`GET /api/v1/capabilities`（默认需 Bearer token；`--anonymous-read` 时按现有
path-based 逻辑开放）返回机器可读契约：

- `version`：服务端版本；
- `protocolVersion`：`"2.0"`；
- `manifestVersion`：`2`；
- `pluginRuntime`：`false`（阶段 2 之前恒为 false，调用方不得假设能加载插件）；
- `capabilities`：能力名列表；
- `signedRoutes`：14 类 signed 路由映射表；
- `auth`：bearer / anonymousRead / accountRoutes / pluginCapability 状态；
- `envelope`：插件调用返回形状。

### 能力名

沿用上游命名，避免无谓改名：`home`、`discover`、`search`、`categories`、
`rankings`、`detail`、`chapters`、`content`、`bookReviews`、`chapterReviews`、
`commentReplies`、`audio`、`drama`、`motion_comic`、`comic`。

能力名只是声明；某个能力是否可用，以服务端路由和响应形状为准，不以声明为准。

### signed 路由映射

未来 plugin host 请求核心代签时，只允许下表 14 类上游路径。映射实现与测试在
`crates/fqapi-server/src/capabilities.rs`（`SIGNED_ROUTES` / `map_signed_route`）：
未知路径、缺失必填 id、id 含不安全字符一律拒绝，不做 best-effort 改写。

| 上游路径 | 本地模板 | 必填 query | 保留 query |
|---|---|---|---|
| `/reading/bookapi/new_category/front/v` | `/api/v1/category` | — | 是 |
| `/reading/bookapi/search/tab/v` | `/api/v1/search` | — | 是 |
| `/reading/bookapi/homepage/v` | `/api/v1/recommend/homepage` | — | 是 |
| `/reading/bookapi/rank/v` | `/api/v1/rank/{rank_id}` | `rank_id` | 是 |
| `/reading/bookapi/detail/v` | `/api/v1/books/{book_id}/detail` | `book_id` | 否 |
| `/reading/bookapi/directory/all_items/v` | `/api/v1/books/{book_id}/directory` | `book_id` | 否 |
| `/reading/reader/full/v` | `/api/v1/chapters/{item_id}` | `item_id` | 否 |
| `/reading/bookapi/comments/v` | `/api/v1/books/{book_id}/comments` | `book_id` | 是 |
| `/reading/bookapi/reviews/v` | `/api/v1/books/{book_id}/reviews` | `book_id` | 是 |
| `/reading/bookapi/chapter_reviews/v` | `/api/v1/chapters/{item_id}/reviews` | `item_id` | 是 |
| `/reading/bookapi/comment_replies/v` | `/api/v1/comments/{comment_id}/replies` | `comment_id` | 是 |
| `/reading/bookapi/audio/v` | `/api/v1/audio/books/{book_id}/chapters/{item_id}` | `book_id`, `item_id` | 否（只带 `tone_id`，缺省 `0`） |
| `/reading/bookapi/video/v` | `/api/v1/videos/{item_id}` | `item_id` | 是 |
| `/reading/bookapi/manga/v` | `/api/v1/manga/{item_id}` | `item_id` | 是 |

改动此表属于协议变更：必须同步本文、`capabilities.rs` 与契约测试。

### v2 manifest（设计，阶段 2 实现）

```json
{
  "manifestVersion": 2,
  "apiVersion": "2.0",
  "id": "org.example.book",
  "name": "Example",
  "version": "1.0.0",
  "entry": "plugin.wasm",
  "sha256": "<wasm sha256 hex>",
  "capabilities": ["search", "detail", "content"],
  "permissions": {
    "httpHosts": [],
    "signedRoutes": ["/reading/bookapi/search/tab/v"],
    "storage": false
  }
}
```

与 v1 的关键差别：`signedRequestHosts`（按域名授权）改为 `signedRoutes`
（按上游路径授权），因为真正的安全边界是“能让核心签哪些请求”，不是域名。

### v1 → v2 字段映射（仅文档，不承诺兼容运行）

| v1 | v2 | 说明 |
|---|---|---|
| `manifestVersion: 1` | `manifestVersion: 2` | 不兼容时明确拒绝，不静默降级 |
| `apiVersion: "1.0"` | `apiVersion: "2.0"` | 同上 |
| `permissions.httpHosts` | `permissions.httpHosts` | 语义不变；实现必须是有界 HTTPS 或明确未实现 |
| `permissions.signedRequestHosts` | `permissions.signedRoutes` | 域名授权改为路径授权，需人工迁移 |
| `permissions.storage` | `permissions.storage` | 语义不变；session 默认不落盘 |
| `publisher: "official:..."` | 无 | 未验签的信任声明不迁移；见阶段 3 |
| `manifest.sig` | 阶段 3 定义 | 签名须覆盖 manifest 规范化字节 + WASM SHA-256 |

### capability 鉴权（设计，阶段 2 实现）

插件不得拿到服务端 Bearer token。未来 host 向核心请求代签时使用短期 capability：

- 绑定 `plugin_id` 与允许的 signed 路由集合；
- 有过期时间，可撤销，限速独立于普通 API；
- loopback 也不免鉴权；
- 审计日志不记录 capability 本身、session、cookie 或完整签名 URL。

当前 `/api/v1/capabilities` 的 `auth.pluginCapability` 返回 `"planned"`，
表示该机制尚未实现。

### envelope

插件调用返回统一形状：`{ok: boolean, data: any|null,
error: null|{code, message, retryable}}`。错误码至少区分权限拒绝、限速、
上游错误、协议不兼容和未实现；假成功（如 v1 `http_request` 桩）禁止出现。

## 阶段 2–5：留待生态（未行动）

是否继续取决于上游生态，而不是技术可行性。观察信号：

- 出现非官方的第三方插件，且有人持续维护；
- 上游 plugin host 的 manifest/ABI 趋于稳定，不再频繁变更；
- 官方插件之外的真实书源能通过公开协议分发；
- 有贡献者愿意共同维护 guest SDK 与 conformance 测试。

若信号成立，按以下顺序推进；每阶段独立分支、完整门禁、批准合并：

- **阶段 2，可选 plugin host crate**：`crates/fqapi-plugin-host`，feature 默认
  关闭；ZIP 安全校验、wasmi fuel/memory/table 上限、guest 内存 checked 访问、
  日志上限、墙钟超时；`http_request` 实现有界 HTTPS 或明确未实现。
- **阶段 3，信任与存储**：Ed25519 真验签、公钥轮换/撤销、存储原子写与配额、
  session 默认内存态、权限扩大需重新确认。
- **阶段 4，服务端集成**：管理 API、capability 授权、指标与审计；
  插件与签名/设备池不共享权限。
- **阶段 5，SDK 与真实插件**：guest SDK、最小真实插件、与上游 host 差分测试。

若生态没有长起来，阶段 1 的契约本身仍然有价值：它让本服务成为可探测、
可替换的 core 实现，而不背插件运行时的攻击面和维护成本。
