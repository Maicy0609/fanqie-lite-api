# Changelog

本文件记录**本项目自身**的变更，格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本号遵循语义化版本。

与上游 `fqapp` 的同步记录（基线、批次、偏离、验证表）**不在这里**，见
[`docs/UPSTREAM.md`](docs/UPSTREAM.md)。上游在 2026-12-02 删除了 Rust 源码，
因此本文件从此只描述本项目自己的演进。

## [Unreleased]

### Fixed

- **扫码登录超时误杀窗口修复**：登录页改作家登录页 `fanqienovel.com/main/writer/login`；浏览器启动（调试端口）等待与登录等待分开计时（启动上限 30 秒→180 秒），超时不再 kill 用户正在输入的窗口，再次触发复用旧窗口继续检测；profile 被旧进程锁定时先探活复用、清 stale 进程/锁文件，清理不掉给出中文引导；Windows profile 路径剥 `\\?\` verbatim 前缀（LevelDB LOCK 诱因）；stderr 状态消息截断。

- **扫码登录 Windows 不弹窗修复**：浏览器发现 Chrome 优先于 Edge（LOCALAPPDATA/USERPROFILE 兜底）、子进程退出快速失败、调试端口 30 秒上限、stderr 落日志并带入状态消息、profile 绝对路径、running 状态显示浏览器路径与 pid。

- **管理页手机端修复与文案精简**：响应式布局（安全区、表格横滚、标题与状态不再挤压、触摸目标加大），说明改为折叠/分步卡片、只留短句；无头浏览器手机/平板/PC 三档截图冒烟。

- **文档漂移清零**：README/API/ACCOUNT-WRITE-API 同步段评发表已验证、FQ_ACCOUNT_WRITE 环境变量与 Docker 镜像新名。

### Added

- **Cookie 引导与本地加密存储**：管理页粘贴网页版 Cookie（获取步骤内嵌），pool key 加密落盘 `cookie.enc`、永不回显、状态检测（已保存/含 CSRF）；账号路由请求体无 Cookie 时自动使用已保存的。
- **扫码登录（专用登录窗口 + CDP，HTTP 触发）**：管理页「扫码登录」按钮 `POST /admin/api/cookie/login` 启动本机浏览器窗口轮询捕获存 `cookie.enc`，状态经 `/admin/api/state` 的 `cookie.login` 反映（单飞，重复触发 409）；`login` 子命令保留作无管理页/静默续期兜底。原条目：**`login` 子命令（专用登录窗口 + CDP）**：本机 Chrome/Edge 独立 profile 打开 fanqienovel.com（网页内可扫码），CDP `Storage.getCookies` 轮询登录态自动加密保存；profile 保留，`login --renew` 无头静默续期。零新依赖的极小 CDP 客户端（选型记录见 `cdp_login.rs` 模块注释：chromiumoxide/headless_chrome 均在维护，但为单个 CDP 调用不引入整棵依赖树）；手动粘贴保留兜底。
- **docs sprint**：README 五分钟上手链路（搜索→详情→目录→正文→段评）与 Cookie 获取/保管指南（自托管定位、网站/App 版区别、CSRF 头名）。
- **段评发表**：comments/add 段评形状默认四元组（15/1/0/2，配方来源 MoYiC6/fanqie-desktop），2026-12-19 真实账号发送验证 code=0（须真实 device/iid）。

## [0.5.0] - 2026-12-19

### Added

- **Cookie 个性化推荐扩到 channels / series-feed**：新增 `POST /api/v1/account/fanqie/recommend/channels` 与 `.../recommend/series-feed`（`cell_id` 必填），仅多 Cookie 头，实测跨条件 Jaccard 0.026 / 0.067。文档路径 76→78。
- **CI cargo audit 门禁**（每周定时复查）与 **a_bogus / legacy x-gorgon 签名向量测试**。
- **CI 剩余项**：确定性 fuzz 式解析测试、响应形状 fixture 回放、账号域全链集成、clippy pedantic 子集。
- **README 功能总览与仓库 `AGENTS.md`**：靠前说明当前支持功能，供使用者与代理快速参考。

### Changed

- **仓库改名** `fanqie-lite-api` → `fanqie-api-collection`（旧地址自动跳转），引用同步新名。
- **账号写去实验性标签**：开关 `--account-write`（旧名保留别名），仍默认关闭；分组移动真实验证，`group_name` 必填。
- **API.md 文档契约批量补齐**：评论 cursor、点赞 liked、videos/detail 占位符 series_id、榜单目录链等十条对代码核实。

### Fixed

- **段评/书评/剧评 ugc 回退**：comment/list 整面 Code=110001 时自动回退 ugc 接口，实测 code=0。
- **章节正文/batch 恢复**：aid=8662 画像 + x-helios/x-medusa 全信封主路径，空 body/110 回退 full/novel，batch full/mget 兜底。
- **playback_recovery flaky**：确定性时钟修复。

### Security

- **cargo audit 首跑 11 个已知漏洞同 semver 补丁升级清零**，未升大版本。

## [0.4.0] - 2026-12-19

### Security

- **依赖补丁升级关闭两个真实可达漏洞**：`webpki-roots`/`webpki-root-certs` 1.0.9→1.0.12、`rustls-webpki` 0.103.15→0.103.17，移除含已公开中间私钥的 emSign 根（RUSTSEC-2026-0381/0382/0383，上游 TLS 验证可被伪造证书）；`serde_json` 1.0.151→1.0.157，修复特制 RawValue 嵌套 payload 解析不可信上游 JSON 时绕过深度限制的栈溢出（RUSTSEC-2026-0650）。同 semver 定向升级，未顺带升无关依赖。

### Fixed

- **短剧播放对齐 Novel Sound core +217**：V5 UA `com.phoenix.read/73932`→`74332`，model 门 path `/novel/player/video_model/v1/`→`/novel/player/multi_video_model/v1/`、pooled 门 query `resolution`/`dpi` 对齐 `1920*1080`/`280`，且 model 门请求体由单集形（`video_id`/`content_type: 1004`、`video_platform: 3`、`source: 9`、`from_video_id`）改为 mixed-map 形（`mixed_video_id_map: {"1004": [vid]}`、`video_platform: 1024`，保留 `device_level: 3`，无 `dr_scene`/`disable_video_relate_book`；+216→+217 预编译 core 反汇编逐字段确认，旧形五门全回 HTTP 200 空 body）。第三轮反汇编续查（Maicy 本地新 body 仍空后）：pooled 门（v5/model/tab）签名全信封化——新增真 `x-gorgon`/`x-argus`/`x-ladon`（aid 8662、argus license、大写 stub、install_id 进 bean field 16），anon 门的 argus/ladon 假值换真值；pooled medusa 由旧形扩成 anon enhanced 形且 FLAGS 改零（anon 同步改零，lvguo 参考向量随之更新）；model 两门 host 顺序对调为 sinfonlinec 先、sinfonlinea 后。query 袋与注册画像经逐项核对与 +217 一致、未改。第四轮（Maicy 本地 anon 注册+慢网络吃满 12s fetch 预算、ladder 未轮到 model 门）：非 model 门在 plan 中尚有 model 门待试时预留 5s 预算（`MODEL_DOOR_RESERVE`），只剩预留时跳过、封顶超时不终止 ladder——门序与 +217 一致，预算分配无 +217 证据，属本项目设计选择。`sign/v5.rs` 与两个播放测试由此成为登记偏离（identical 86 / deviates 21 / local_only 9）。

### Added

- **实验性账号写 + Cookie 个性化推荐（默认关闭）**：`--experimental-account-write` / `FQ_EXPERIMENTAL_ACCOUNT_WRITE=1` 开启后新增 6 条账号域路由——书架 add/delete/update（分组）、进度同步、评论发表（四元组须显式给出，无猜测默认值）、个性化首页推荐（只读，参数与 homepage 一致仅多 Cookie 头）。关时 403，`--no-account-routes` 一并关闭，`--anonymous-read` 绝不放行；参数本地严格校验超界 400 不透传，写操作本地限速防批量/高频。书架 add/delete 与进度同步已于 2026-12-19 真实账号最小验证并恢复原样（正确 CSRF 头 `x-tt-passport-csrf-token`、delete 须带 aid/version query、进度 `read_progress`/`genre_type` 透传）；个性化推荐多轮对照证实信号强（无 Cookie 轮间 Jaccard 1.000、带 Cookie 跨条件 0.000–0.022）；分组移动与评论发表未真实验证。详见 `docs/ACCOUNT-WRITE-API.md`。文档路径 76 条，dispatch/endpoints-mod 等成为登记偏离（identical 89 / deviates 18 / local_only 9）。
- **段评正文 `GET /api/v1/chapters/{item_id}/paragraphs/{para_id}/comments`**：直查官方 comment/list（group_type=15、comment_source=2、comment_type=1、server_channel=38、para_index=段落 ID），必填 `book_id`/`item_version`，分页靠 `cursor`；2026-12-13 真实验证（para 13 total=34 与 idea 计数 map 一致）。旧 `paragraphs/{n}/reviews|short-reviews` 仍回计数 map，API.md 已改对真实语义。comments.rs 由此成为登记偏离。
- **搜索联想 `GET /api/v1/search/suggest?q=`**：冻结基线只有路由名无 handler，2026-12-13 候选试探命中上游 `GET /reading/bookapi/search/suggest/v?q=`（`predict/v` 两参数名均 500、`suggest/v?keyword=` 回 100103），现已实现，未实现路径只剩 articles。search.rs 由此成为登记偏离。

- **批量剧集详情 `GET /api/v1/series/batch`**：`series_ids` 逗号分隔、去重、最多 5 个，转发官方 `POST /novel/player/multi_video_detail/v1/`（body `series_id` 逗号字符串 + `biz_param`，2026-12-13 真实上游验证 code=0，响应每项只有列表级 `video_data`）。`batch` 成为保留段，不再被当作 series_id 落到单条详情；router 由此成为登记偏离（identical 96 / deviates 11）。
- **插件协议阶段 0–1**：登记上游公开 Rust plugin host 的来源与借鉴边界，采用 v2 契约 + v1 字段映射的混合路线；新增 `GET /api/v1/capabilities` 机器可读能力清单与 14 类 signed 路由映射契约测试。插件运行时（阶段 2–5）留待上游生态，见 `docs/PLUGIN-PROTOCOL.md`。


### Documentation

- 新增 `docs/ACCOUNT-WRITE-API.md`：整理网站侧账号接口族（书架增删/分组、进度上报、划线/书签、扫码登录）的第三方公开证据、与现有只读账号域的差异及风险决策点；实验性实现状态见上条。

- 蒸馏上游 Git 历史残留中的后端实测契约：明确 `search/suggest` 未实现、timeline 默认参数陷阱、author bookshelf 并非作者作品、rank 真实 `cell_id_str` 与两层响应形状，并在协议画像中记录独立维护的黑盒判据。

## [0.3.0] - 2026-12-13

### Added

- **管理页登录的暴力破解限速**：60 秒窗口内 5 次失败后 `/admin/login` 返回 `429` 并带
  `Retry-After`；成功登录清空窗口。计数是全进程共享而非按 IP/账号，攻击者制造
  5 次失败后正常运维也会暂时被锁；重启即清零。
- **account 路由开关**：`--no-account-routes` / `FQ_ACCOUNT_ROUTES=0` 时
  `/api/v1/account/*` 直接返回 `403`，即使持有有效 token。默认开启以兼容既有部署
  （这组路由会把用户的上游 Cookie 送进本进程），启动时打印一行提示。环境变量只接受
  关闭语义：`1`/`true`/未知值都保持默认开启，避免误关。
- **手写 `/metrics` 端点**（默认需 token；`--anonymous-read` 时按当前鉴权逻辑免 token）：Prometheus 文本格式，不引入任何依赖。提供
  `fqapi_build_info`、`fqapi_requests_total{status}`、`fqapi_request_duration_seconds_{count,sum,max}`、
  `fqapi_devices`、`fqapi_cache_bytes` / `fqapi_cache_entries`、以及播放门的
  `fqapi_playback_door_{blocked,empty,last_success_age_seconds}{door,host}`。
  计数器由访问日志中间件填充（含被 token 层拒绝的请求；CORS preflight 在该层外处理，不计数）。
  上游错误分类**未提供**：`endpoints/base.rs` 在边界上把 `ClientError` 压成
  `ApiError::Internal`，按类计数需要改核心与服务端的错误传递契约；状态码计数已能看出错误总量。
- **媒体缓存的孤儿在途文件清扫**（`sweep_stale_cache_parts`）：LRU prune 刻意不碰在途文件
  （并发的下载拥有它们），所以崩溃或磁盘满留下的 `.part` / `.tmp` 此前永远不会被清理。
  现在启动时清扫超过 2 小时的残留；未来时间戳（时钟跳变）不动，删除失败只记日志，
  永不阻塞启动。7 个用例覆盖年龄判定、`.tmp`、不动已完成条目与 sidecar、未来时间戳、
  目录不存在、空目录与幂等。
- **gzip 黄金字节测试**（`crates/fqapi-core/tests/gzip_signature_input.rs`）：`sign/v5.rs` 对
  "将要发送的 gzip 字节"做哈希，`video.rs` 有 3 处压缩播放请求体后签名，因此 deflate 实现
  本身就是签名输入的一部分。测试按生产的 body 形状与压缩调用钉住 gzip 长度与 SHA256，
  并断言 `x-ss-stub` 等于压缩体的 MD5。负向验证：换回 miniz_oxide 后长度由 207 变 206、
  SHA256 改变，测试立即失败。
- **上游核心二进制漂移监测**：`scripts/check_upstream_core.py` +
  `scripts/upstream-core-state.json`。上游源码已删，唯一还能说明"上游核心动过"的信号是
  `prebuilt/core/` 的 blob 变化。手动运行（需网络与 `gh`），故意不进 CI。
- **`docs/UPSTREAM-PROFILE.md`**：现象 → 候选常量 → 文件位置 → 验证方法的排查清单，
  目标是线上异常时 5 分钟内把怀疑范围缩到 3 个文件以内。
- **`rust-toolchain.toml`**：把工具链钉在 1.100.1，与 CI 和镜像一致。
- 本文件与文末的发布检查单。
- **`--pretty-json` / `--gzip-json`**：可选缩进 dispatch 返回的缓冲 JSON，并按
  `Accept-Encoding` 压缩大于 256 字节的 JSON 响应。
- **`docs/OPERATIONS.md`、`docs/DEVELOPMENT.md` 与 `clients/python/live_probe.py`**：
  运维手册、分支/门禁/合并流程，以及手动只读的真实上游探针。
- **文档漂移审计修正**：README、API、OPERATIONS、UPSTREAM 与历史文档改为区分当前
  行为、历史快照和未实施方案，并补齐 account 开关、运行时 token、readiness 口径等说明；
  代码注释、CLI help、metrics HELP 与 Python 客户端 docstring 同步修正。

### Changed

- **`flate2` 换成 C zlib 后端**（对齐上游 `9cf54b2a`）。理由不是性能：`sign/v5.rs` 对
  "将要发送的 gzip 字节"做哈希，`video.rs` 有 3 处压缩播放请求体后签名，
  deflate 实现本身就是签名输入的一部分。
- **CI 与镜像的工具链钉到 1.100.1**：`dtolnay/rust-toolchain` 钉到 commit SHA 并显式传
  `toolchain: 1.100.1`；Dockerfile 由 `rust:1-slim-bookworm` 改为 `rust:1.100.1-slim-bookworm`。
- `docs/UPSTREAM.md` §3.3 删掉已不是偏离的 `flate2` 行（细节在 §4.14）。

### Fixed

- **回退下载路径在写入失败时留下 `.part`**：`tokio::fs::write` 出错（磁盘满最常见）时
  此前直接返回错误，不清理半成品；流式分支会清。已补上清理。
- **Linux 上 CI 的 `clippy::needless_bool`**：`is_port_in_use` 上游写成一个 `if` 链加结尾
  `false`，在 Linux 上 `#[cfg(windows)]` 臂被裁掉后退化成 `if cond { return true; } false`，
  命中 clippy 1.100 的新 lint。改为两个平台各自的单表达式函数，行为等价。
- **`NOTICE` 的上游基线**由 `2c53f236`（1450 提交）更正为 `11f463a9`（1675 提交）。
- **`README` 的测试数**曾由 376 更正为 393 passed（2 ignored）；当前基线为 432 passed（2 ignored）。
- **解密输出里残留的密文描述盒**（issue #1 的第二条）：`sinf` 被 blank 成 `free` 之后，
  `senc` / `saiz` / `saio` 仍原样留在文件里，而它们描述的是**密文**的 IV 与辅助信息偏移。
  严格解析器（mediainfo 等）会据此判定文件仍加密。现在三者同样 blank 成同尺寸的 `free`：
  尺寸不变，`stco`/`co64` 偏移全部有效，索引在打补丁前从磁盘密文构建，因此不受影响。
  64 位盒子（`header == 16`）跳过而不是写坏。
- **`enca` 一律标成 `mp4a` 的问题**（issue #1 的第一条）：这条在第 10 批（`9d43be4`）随上游
  同步时已修好 —— `sample_entry_format` 读 `sinf/frma`（标准做法，`frma` 保存原始格式码），
  硬编码值只是 `frma` 缺失时的兜底。issue 提于 2026-11-24，当时确实还是硬编码。
  现在由 `src/endpoints/video/cenc_sample_entry.rs` 的 7 个用例钉住（Opus / mp4a / avc1 /
  缺 `sinf` 走兜底 / 非可打印 `frma` 拒绝 / 三个辅助盒被 blank / 64 位盒跳过）。

### Removed

- **`HOST_FQNOVELB`**：与 `HOST_FQNOVEL` 完全同值（都是 `api5-normal-sinfonlineb`），
  唯一使用处改指后者，请求 URL 逐字节不变。
- **`HOST_READING_SNSSDK`、`HOST_FANQIENOVEL`**：`pub` 但全工作区零使用。
- **`config.admin`**（`token` / `update_server_url`）：声明了但从未被读取 —— 令牌来自
  CLI/环境变量与令牌存储。两个字段会让运维以为 `admin.token` 有作用，实际没有。
  删除后旧配置仍可加载（serde 忽略未知字段），已加测试钉住。

### 技术债结论（P2-13 逐项判断）

| 项 | 结论 | 理由 |
|---|---|---|
| `filter.rs` 空壳 | **不改** | 路由 `enabled=true` 且 `js` 非空时会因没有 JS 运行时而启动失败；JS 响应过滤能力本身未实现。保留的价值是 fail-loud 配置校验，不是已有过滤功能 |
| `anti_crawler` 死配置 | **不改** | `dispatch.rs` 在 `enabled` 且 `redirect_url` 非空时对未知路径返回 302 重定向；它不改写上游请求目标 |
| `config.admin` | **已删除** | 见上，从未被任何代码路径读取 |
| `HOST_FQNOVEL` / `HOST_FQNOVELB` 重复 | **已合并** | 同值，合并后 URL 不变 |
| 错误信封的可选 `code` | **不改** | 成功响应是上游原样的 `{code,message,data}`，服务端错误是 `{success:false,error}`。要补 `code` 得先定义它的取值语义（HTTP 状态码？上游业务码？），在没有客户端需求前不该凭空发明契约 |

## 已知问题

- **`tests/playback_recovery.rs` 的两个用例对机器负载敏感**：
  `a_second_all_empty_request_cannot_rotate_again_inside_the_cooldown` 与
  `all_cooling_doors_are_probed_until_the_last_one_recovers` 依赖「第二轮请求落在门的
  5 秒冷却窗口内」。高负载时两轮之间的间隔可能超过 5 秒，门已恢复，断言随之失败。
  该测试文件当时与上游 `11f463a9` 逐字节一致，所以**不改测试**；遇到时先单独重跑确认。
  已实测：同一份代码在空闲时连续 3 次全过，在刚跑完全量测试时偶发失败。
  （2026-12-19 已修复：确定性测试时钟，见 Unreleased Fixed。）

## [0.2.0] - 2026-11-22

上游同步批次 4 / 5a / 5c / 6 / 7 / 8 全部落地，基线推进到 `2c53f236`。
详见 `docs/UPSTREAM.md` §1.3–§1.5。

### Added

- 书旗数据源（第 5a 批）及其文档检查配套。
- 短剧 V5 播放链（第 8 批）：`sign/v5*`、`upstream/playback_{routes,trace}.rs`、
  `video.rs` 双门回退与身份轮换。
- 设备身份外置到 `config.json` 的 `upstream` 段（第 7 批）。
- `GET /api/v1/books/{id}/video-match` 与 `GET /api/v1/recommend/ugc-stories`（第 6 批）。

### Changed

- 测试布局采用上游的拆分方案（第 4 批，零行为变化）。
- 性能与生命周期相关的上游提交（第 5b 批）。
- `docs/API.md` 修正评论 / 弹幕 / 历史的必填参数契约。

### Fixed

- CI 的默认配置解析守卫不再读未入库的 `data/` 文件（原测试在 CI 上 ENOENT 失败）。

## [0.1.0] - 2026-10-25

首个版本：把上游 `fqapp` 的 Rust 核心移植为 HTTP 服务端（`crates/fqapi-core` +
`crates/fqapi-server`），并完成媒体代理、设备池加密、管理页、镜像与文档契约检查。
验证记录见 `docs/UPSTREAM.md` §4。

---

## 发布检查单

上游刚在"发二进制不给源码"上出了问题，本项目不能重复。每次发布前逐项确认：

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`
- [ ] `cargo test --workspace --locked`（当前基线 **432 passed / 2 ignored**）
- [ ] `python scripts/check_api_doc.py`（67 路径 / 54 段 / 53 注册 api）
- [ ] `python scripts/check_upstream_blobs.py`（与 `11f463a9` 的逐字节一致性）
- [ ] `python clients/python/e2e.py --binary target/debug/fqapi-server`
      （Windows 上为 `fqapi-server.exe`；`find_binary` 优先取 `target/release/`，必须显式传 `--binary`）
- [ ] `python scripts/check_upstream_core.py`（上游核心有没有换过二进制；手动、需网络）
- [ ] 镜像能构建：`docker build -t fqapi-lite-api:local .`（基础镜像已钉 `rust:1.100.1-slim-bookworm`）
- [ ] **随发布物提供源码**（GPL-3.0 §6）：镜像内的 `LICENSE` / `NOTICE` 不等于对应源码；
      分发镜像或二进制时必须在同一发布渠道附对应源码包或合规的源码获取方式：
      `git archive --format=tar.gz --prefix=fanqie-api-collection-<版本>/ -o fanqie-api-collection-<版本>-src.tar.gz <tag>`，
      并记录其 SHA256。维护基线 tag：`maintenance-baseline-2026-12-05`（最后一份上游源码同步完成点）。
      归档由 `.gitattributes` 钉成 LF，解压后应与仓库逐字节一致。
- [ ] `NOTICE` 的上游基线与 `docs/UPSTREAM.md` §1 一致
- [ ] 工具链三处一致：`rust-toolchain.toml`、Dockerfile 的 `FROM`、CI 的 `toolchain:` 输入
- [ ] 本文件已补上本次发布的条目
