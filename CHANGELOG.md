# Changelog

本文件记录**本项目自身**的变更，格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本号遵循语义化版本。

与上游 `fqapp` 的同步记录（基线、批次、偏离、验证表）**不在这里**，见
[`docs/UPSTREAM.md`](docs/UPSTREAM.md)。上游在 2026-12-02 删除了 Rust 源码，
因此本文件从此只描述本项目自己的演进。

## [Unreleased]

### Fixed

- **正文回退**（2026-12-19 上游默认正文面空 body / batch code=110）：单章自动回退 chapters/full（带 book_id）或图文 DH；batch 带 book_id 用 full/mget 替代并映射回 batch 形状。`endpoints/content.rs` 与快照测试成为登记偏离（identical 81 / deviates 26，整合 745 信封后）。

### Added

- **CI 剩余项落地**：确定性种子 fuzz 式测试覆盖未受信解析器（gunzip 上限、decrypt_upstream、query/id 解析、JSON helper，`tests/parser_fuzz.rs`，无新依赖）；响应形状 fixture 回放（search_tabs、rank 两层 book_data、comment cursor、ugc 段评回退、大写错误信封，`tests/response_fixtures.rs` + `tests/fixtures/`）；账号域服务端全链集成（HTTP 鉴权→dispatch→账号 handler→mock 上游，shelf/add 与 recommend）；server crate 启用 clippy pedantic 子集（12 条低噪 lint，lib+bins）。基线 identical 81 / deviates 26 / local_only 18（与正文回退及 745 信封整合后）。

- **Cookie 个性化推荐扩到 channels / series-feed**：新增 `POST /api/v1/account/fanqie/recommend/channels` 与 `.../recommend/series-feed`（`cell_id` 必填），参数分别镜像 channel_tabs / series_feed handler、仅多 Cookie 头；2026-12-19 实测跨条件 Jaccard 0.026 / 0.067。文档路径 76→78。
- **分组移动 shelf/update 真实验证**（2026-12-19，移组后恢复基线）：`group_name` 必填且可新建分组；只带 `group_id` 返回 code=0 但落入未分组，实现层改为本地 400 拒绝。新建的空测试分组实体留在账号上。

### Changed

- **仓库改名**：`fanqie-lite-api` → `fanqie-api-collection`（2026-12-19，旧地址自动跳转）；README/徽章/clone、Cargo `repository`、capabilities `service` 字段同步新名，二进制与 crate 名 `fqapi-*` 不变。历史发布与历史文档中的旧名保留。

- **账号写去实验性标签**：书架增删/分组与进度同步已真实账号验证，开关改名 `--account-write` / `FQ_ACCOUNT_WRITE=1`（旧名 `--experimental-account-write` / `FQ_EXPERIMENTAL_ACCOUNT_WRITE=1` 保留别名），仍默认关闭；响应包装移除 `experimental: true`。评论发表四元组仍未实测，文档如实标注。


- **API.md 文档契约批量补齐**（只改文档）：书评/剧评分页改记 cursor（offset 不生效）、点赞改记 liked/target_type/book_id（series_id 不生效）、videos/detail 占位符更正为 series_id、首页榜单目录链、detail/video_data 透传字段、tone_id 缺省差异、share 参数、timepoints req_type 与错误码、书旗 data.path 语义、series-feed 分页。

### Fixed

- **章节正文/batch 恢复**：2026-12-10 起 reader/full 与 batch_full 要求 aid=8662 画像 + 原生 x-helios/x-medusa 信封（7.4.5.32 与 medusa field21=312 配对、channel vivo_8662_64），旧 aid=1967 袋回空 body/code=110。单章与 batch 改走 sinfonlinec 8662 袋 + 全信封，2026-12-19 沙箱实测 code=0 正文（crypt_status=2 明文）；多章 batch 上游仍回 content="Invalid" 时，带 book_id 自动回退 full/mget 兜底（无 book_id 如实透传）；单章空 body/code 非零同样保留 full/novel 回退。画像事实引 superhuluwa/hongguoTV（GPL-3.0）与 POf-L 公开 Issue，代码自写复用 anonymous_medusa。

- **段评正文回退**：上游 comment/list 整面返回 Code=110001（2026-12-19 实测，书评/剧评同病）时，段评正文路由自动回退 `GET /reading/ugc/idea/comment_list/v/`（book_id/item_id/para_index/item_version/count/offset/sort，沙箱实测 code=0 返回 `data.comments[]`）；回退响应透传，形状与 comment/list 不同，API.md 已注明。书评/剧评随后同日实测回退 `GET /reading/ugc/novel_comment/book/v/`（series_id 作 book_id 同样 code=0，`data.comment[]` 透传、offset 分页），已一并落地。

### Added

- **CI 新增 cargo audit 门禁**：`Cargo.lock` 对照 RustSec advisory 库，已知漏洞即红，
  unmaintained/yanked 警告只报告不阻塞；工具版本钉死，每周定时复查。首跑抓到
  11 个已知漏洞（rustls / rustls-webpki / serde_json / url / webpki-roots 等），
  已在同 semver 内补丁升级锁定版本清零，未升大版本。
- **a_bogus / legacy x-gorgon 签名向量测试**：a_bogus 确认仍在用（`books/{id}` 目录详情）；两签名各抽确定性入口，新增 `tests/sign_vectors.rs`（SM3/RC4 标准向量 + 组合输出快照，来源与自证强度见文件头）。`sign/abogus.rs`、`sign/gorgon.rs` 成为登记偏离（identical 84 / deviates 23 / local_only 10）。

### Fixed

- **`tests/playback_recovery.rs` 两个负载敏感 flaky 用例**（`a_second_all_empty_request_cannot_rotate_again_inside_the_cooldown`、`all_cooling_doors_are_probed_until_the_last_one_recovers`）：播放门时钟新增测试专用确定性模式（每读一次前进 1ms，生产永不启用），冷却窗口不再随宿主机真实耗时过期，失败先后顺序保留。该测试文件已是登记偏离，计数不变（identical 84 / deviates 23 / local_only 10）。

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
