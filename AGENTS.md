# AGENTS.md

给在本仓库工作的代理（人或 AI）的速查。细节以链接文档为准，本文件只做索引与铁律汇总，不重复长篇。

## 项目是什么

fanqie-api-collection（原 fanqie-lite-api）：番茄小说/短剧/漫画/听书的独立 HTTP 后端，Rust workspace，GPL-3.0。独立维护，不跟随 Novel Sound 研发进度。功能总览见 `README.md`「现在支持什么功能」（随版本及时更新），接口明细见 `docs/API.md`。

## 结构

- `crates/fqapi-core`：路由、签名、设备池、解密、媒体、上游客户端
- `crates/fqapi-server`：axum 外壳、鉴权、管理页、指标、部署
- `clients/python`：Python 客户端与 e2e
- `scripts/`：`check_api_doc.py`（文档路径与源码一致性）、`check_upstream_blobs.py`（上游基线逐字节核对）
- `docs/`：`DEVELOPMENT.md` 流程、`CODING.md` 编码、`UPSTREAM.md` 偏离登记（唯一权威）、`UPSTREAM-PROFILE.md` 上游画像、`OPERATIONS.md` 运维、`ACCOUNT-WRITE-API.md` 账号接口、`PLUGIN-PROTOCOL.md` 插件协议

单实例设计：多实例会成倍注册设备、放大上游风控暴露。`pool.key` 与加密的 `device_pool.json` 必须成对备份。

## 开发规范

- **未经批准禁止直接提交/合并 `master`**，包括只改一行文档。流程见 `docs/DEVELOPMENT.md`。
- 分支前缀：`feat/` `fix/` `docs/` `chore/` `refactor/`；一分支一件事，从 master 当前 tip 切。
- 合并前经维护者审批（审批卡）；发布走 `release/vX.Y.Z` 分支准备（版本 bump、CHANGELOG 归档、源码包），合并后再建 GitHub Release，正文用 Added/Changed/Fixed/Security 分节。
- 完整门禁全绿才提交：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo audit
cargo test --workspace --locked
python scripts/check_api_doc.py
python scripts/check_upstream_blobs.py
cd clients/python && python -m unittest
python clients/python/e2e.py --binary target/debug/fqapi-server
```

- 改动最小化：不顺手格式化/重命名/重构无关文件（`docs/CODING.md`）。
- 提交前由另一代理交叉检查 diff，给出行级结论。

## 上游基线与偏离登记

- 核心移植自 fqapp Rust 核心，冻结基线 `11f463a9`（上游最后一个含 `rust/` 的提交，公开同步已不可能）。
- `scripts/upstream-baseline.json` 钉住逐字节一致文件。改动这类文件即新增偏离，必须登记 `docs/UPSTREAM.md` §3.3 并同步计数文案（README/UPSTREAM/CHANGELOG）；在 core `src/`/`tests/`/`testdata/` 新增文件也要做基线分类。
- 历史残留材料只作溯源、协议画像与黑盒差分证据，不原样入库。

## 签名/解密要点

- 设备注册 → secret_key（Gorgon 签名）；普通请求 Argus/Ladon，x-ss-stub 非空 POST。
- 短剧取流走全信封（gorgon/argus/ladon/helios/medusa 真值）+ model 门 `multi_video_model/v1/` mixed-map body；anon/v5 门普遍空回属预期，不要改注册画像救播放。
- 解密链：章节 AES-128-CBC、full CM/DH AES-256、漫画 AES-256-GCM、短剧 CENC AES-CTR spade key、书旗独立网关。
- 上游收紧先例：comment/list 整面 Code=110001 时段评/书评/剧评自动回退 ugc 接口；章节正文面空 body 时回退 full/novel。新增回退照此模式，响应形状差异写进 `docs/API.md`。
- 真实上游探测：串行限速、只读优先、停损 401/403/429；账号关联请求参数必须与官方客户端一致、数值合法有界。

## 账号接口

- 只读采集（书架/历史/进度）默认开启，`--no-account-routes` 关闭。
- 账号写（书架增删、分组移动、进度同步、评论发表）与 Cookie 个性化推荐（首页/channels/series-feed）默认关闭，须 `--account-write` 显式开启（旧名 `--experimental-account-write` 保留别名）；已真实账号验证，不再称实验性，但风险提示保留。细节见 `docs/ACCOUNT-WRITE-API.md`。
- Cookie 只走 POST body；CSRF 头名 `x-tt-passport-csrf-token`，不能与 `x-secsdk-csrf-token` 并存；shelf/delete 必须带 aid/version query；分组移动必须 group_id+group_name 双带。
- 真实写测试：详细 log、断言、测完恢复原样、出报告。

## 引用与许可证

- 借用/引用外部代码或配方必须注明来源（仓库、文件、许可证）。
- CC 子许可证带 NC（非商业）标注的代码禁止直接使用，必须重写实现，切记不用其源代码；配方参数属事实可参考，实现自写。
- GPL-3.0：分发二进制/镜像须履行对应源码义务，`LICENSE`/`NOTICE` 本身不够。

## 测试约定

- 本地测试 token 用 `fqtest`，不要发哈希 token。
- 测试重点是 Rust；Python 不用测（unittest 门禁保留）。
- 上游依赖的例子未实测须标注未验证，不编造结论；推断与已证分开写。

## 文档同步

改行为必须同提交同步：`docs/API.md`（路径数由 check_api_doc 钉住）、`CHANGELOG.md` Unreleased、README 功能总览与计数、相关专题文档。文档与代码漂移是本仓库反复修过的问题，不要再制造。
