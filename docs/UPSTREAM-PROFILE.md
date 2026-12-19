# 上游协议画像：现象 → 候选常量 → 文件位置 → 验证方法

上游在 2026-12-02 删除了 `rust/` 源码，此后本项目**无法再从上游提交获得新常量**。
这份清单的唯一目的是：当线上出现异常时，**5 分钟内把怀疑范围缩到 3 个文件以内**。

常量值与行号取自 2026-12-05 的工作树（`crates/fqapi-core`）。行号会漂移，
以常量名与文件为准；值变了就说明有人动过，必须在 `docs/UPSTREAM.md` §3.3 登记。

> 换密钥材料的完整清单另见 `docs/UPSTREAM.md` §6。本文按**现象**组织，是它的操作层视图。

---

## 0. 先做三件事（比翻常量更快）

1. **看 `rust.log` 与响应形状**：`ClientError` 分类定义在
   `src/upstream/client.rs`（`DeviceFailed` / `Transient` / `EmptyPlaybackBody` /
   `Other`），但 `endpoints/base.rs` 会把它压成 `ApiError::Internal`；日志里是否保留
   分类取决于具体路径。`TooLarge` 是传输层错误，最终映射为 `Other`。
2. **确认设备池状态**：管理页的 device_id、`has_key` 与 `rust.log` 里的退役记录。
   `/readyz` 的 `devices` 只是条目数，包含 `secret_key` 为空的条目。
3. **跑一次离线门禁**：`cargo test --test crypto_vectors`（签名算法本身有没有被改坏）
   与 `python scripts/check_upstream_blobs.py`（有没有人偷偷改了与上游一致的文件）。
   这两项排除"我们自己改坏了"。

---

## 1. 稳定 403 / 签名被拒

| 候选常量 | 值 | 位置 |
|---|---|---|
| `ARGUS_SIGN_KEY_HEX` | `fc78e0a9…5304`（32B） | `src/sign/argus.rs:13` |
| `ARGUS_AES_KEY_HEX` / `ARGUS_AES_IV_HEX` | `d31e3718…a9a9c` / `ea180a03…8ae54` | `src/sign/argus.rs:14-15` |
| bean `f1` | `1_077_940_818` | `src/sign/argus.rs:191` |
| bean `f8` | `v04.04.05-ov-android` | `src/sign/argus.rs:203,209` |
| bean `f9` | `134_744_640` | `src/sign/argus.rs:204,210` |
| bean `f23` | `{NX551J, 8196, 0x80E0D800}` | `src/sign/argus.rs:237-238` |
| `aid` | `1967` | `src/sign/mod.rs:43` |
| `license_id` | `1_611_921_764` | `src/sign/mod.rs:44` |

**验证**：`cargo test --test crypto_vectors`（黄金向量，独立参考实现产出）。
向量全绿而线上仍 403 → 材料被上游轮换，需要新值；向量红 → 算法被改坏，先回滚。

## 2. 注册失败 / 拿不到 `secret_key`

| 候选常量 | 值 | 位置 |
|---|---|---|
| `REGISTER_KEY_MASTER_HEX` | `ac25c67d…222e` | `src/device/crypto.rs:11` |
| `REGISTER_KEY_REQ_KEY_B64` | `rCXGfd2POMGzeiNIgo4iLg==` | `src/device/crypto.rs:12` |
| `TT_FIXED_STRING_B64` / `TT_MAGIC` | — / `[0x74,0x63,0x05,0x10,0,0]` | `src/device/crypto.rs:7,9` |
| `PKG_NAME` | `com.dragon.read` | `src/device/register.rs:12` |
| `SDK_VERSION` | `v04.04.05-ov-android` | `src/device/register.rs:13` |
| 注册身份（`version_name` / `version_code` / `manifest_version_code` / `update_version_code` / `user_agent`） | 缺省 `version_code=65132`、`version_name=6.5.1.32` | `src/config.rs` 的 `upstream` 段；缺省值见 `resolved()` |

**验证**：`cargo test --test device_pool --test device_pool_encrypted --test device_pool_no_key`
（离线）；真机注册看 `rust.log` 的注册、alert、privilege、registerkey 四步与落盘一致性。
注意注册身份现在**外置到 `config.json` 的 `upstream` 段**，先确认部署用的配置有没有覆盖它。

## 3. 正文全是密文 / 解密失败

| 候选 | 位置 |
|---|---|
| `secret_key`（来自注册，存于设备池） | `src/device/mod.rs`、`src/device/pool_crypto.rs` |
| DH / CM 密钥交换 | `src/upstream/dh.rs`、`src/upstream/cm.rs` |
| gzip 解码（`MultiGzDecoder`） | `src/crypto.rs:168` |
| 正文解密错误上抛 | `src/endpoints/content.rs` |

**验证**：`cargo test --test full_content_json_snapshot`（夹具）+ `testdata/dh_content_fixture.json`。
`chapters/batch` 的部分解密失败会返回 500；单章/full 仍有各自 fallback 与删字段语义，不能只凭状态码断定整条解密链断裂。

## 4. 播放稳定 500 / 空 body

这一类**最容易误判成代码 bug**。先分清三种：

| 现象 | 含义 | 位置 |
|---|---|---|
| 上游 `200` + 空 body | 门返回空实体，触发回退门 | `src/upstream/playback_routes.rs`（`EMPTY_COOLDOWN` 30s / `ERROR_COOLDOWN` 5s / 轮换冷却 30s / 5s） |
| 上游 `200` + 业务码（如 `101114`） | **上游风控**，不是回归 | 已登记在 `docs/PORTING-ANALYSIS.md` §9.2 |
| 全部档位不可解码 | 编码门拦截 | `src/endpoints/video.rs`（`BYTEVC2_CODEC`、`TRANSCODE_PARAM`、`CODEC_RETRY_BUDGET` 2.5s） |

匿名播放身份（**独立于设备池**，不落盘）：

| 候选常量 | 值 | 位置 |
|---|---|---|
| `DEVICE_REGISTER_BASE` / `DEVICE_ACTIVATE_BASE` | `log5-applog-lq` / `log5-applog-lf` | `src/upstream/playback_identity.rs:29-30` |
| `DEVICE_REGISTER_PATH` / `DEVICE_ACTIVATE_PATH` | `/service/2/device_register/` / `/service/2/app_alert_check/` | 同上 `:31-32` |
| `MINI_REEL_UA` | `com.phoenix.read/73932 …` | 同上 `:33` |
| `IDENTITY_TTL` / `REGISTER_BACKOFF` | 2h / 30s | 同上 `:35-36` |

V5 播放签名：

| 候选常量 | 值 | 位置 |
|---|---|---|
| `APP_ID` | `8662` | `src/sign/v5.rs:19` |
| `VERSION_CODE` / `VERSION_NAME` | `74332` / `7.4.3.32` | `:20-21` |
| `CHANNEL` / `DEVICE_TYPE` / `DEVICE_BRAND` | `vivo_8662_64` / `PGT-AN10` / `HONOR` | `:22-25` |
| `OS_VERSION` / `OS_API` / `RESOLUTION` / `DPI` | `12` / `31` / `1920*1080` / `280`（+217 对齐，见 UPSTREAM.md §3.3） | `:24-28` |
| 门 URL | `ANONYMOUS_PLAYER_URL`、`VIDEO_TAB_PLAYER_PATH`、`VIDEO_MODEL_PLAYER_PATH` | `src/endpoints/video.rs:48-53` |
| `FALLBACK_USER_AGENT` | `com.xs.fm/632 …` | `src/endpoints/video.rs:35` |

**验证**：`cargo test --test playback_recovery --test video_codec_gate`（mock 上游，当前共 28 个测试属性）。
**签名输入包含 gzip 字节**：`sign/v5.rs` 对"将要发送的 gzip 字节"做哈希，
所以 `flate2` 的后端（现在是 C zlib）属于签名输入的一部分 —— 见 `docs/UPSTREAM.md` §4.14。

## 5. 某个端点 HTTP 200 但列表为空

上游大量端点对参数错误**不报错**：照样 `200` + `code=0`，只是列表为空。
所以"空结果"通常不是签名问题，而是**参数包或命名空间不对**。

| 候选 | 位置 |
|---|---|
| 主机 | `src/endpoints/base.rs:11-15`（`HOST_FQNOVEL` / `HOST_FQNOVELA` / `HOST_FQNOVELC` / `HOST_NOVEL_SNSSDK`） |
| UA | `src/endpoints/base.rs:16-18` |
| 搜索参数包 | `src/endpoints/search.rs:12`（`FANQIE_SEARCH_QUERY_SUFFIX`）、`:23`（`READING_SEARCH_QUERY_SUFFIX`） |
| 书籍参数包 | `src/endpoints/book.rs:40`（`BOOK_DETAIL_LEGACY_QUERY_SUFFIX`） |
| 目录 query 插入顺序 | `src/endpoints/book.rs` —— **顺序即签名字节**，改顺序等于改签名 |
| 段评命名空间 | `src/endpoints/comments.rs`：`comment_source` / `comment_type` / `group_type` / `server_channel` 四元组，默认 501 / 2 / 1；`server_channel` 未传或非整数时不发送 |

`HOST_FQNOVELB`、`HOST_READING_SNSSDK`、`HOST_FANQIENOVEL` 已删除，不要再按旧清单排查。

**验证**：`python scripts/check_api_doc.py` 做结构性文档检查，再用
`clients/python/e2e.py --binary ...` 对 mock 上游跑真二进制；e2e 跳过 1 条已知未实现
路径。真实上游形状用 `clients/python/live_probe.py` 手动探测。

## 6. 设备池异常（整体退役 / 反复重注册）

| 候选 | 位置 |
|---|---|
| `registered_version_code` 版本退役 | `src/device/mod.rs`（加载时退役"用别的版本号注册的"设备；旧池该字段为空表示未知，予以保留） |
| 设备失败、重试、隔离与播放身份轮换 | `src/upstream/client.rs`；行为还取决于端点与是否 pin 设备 |
| 池加密与 `pool.key` | `src/device/pool_crypto.rs`、`crates/fqapi-server/src/poolkey.rs` |
| 代理策略（http/https/socks5/socks5h） | `src/network.rs` |

**验证**：`cargo test --test device_pool --test device_pool_encrypted --test device_pool_no_key
--test upstream_retry`。加密池存在但完全没有密钥时服务端拒绝启动；全新数据目录会生成
密钥，密钥值错误时旧池会被改名备份并可能以空池启动。

---

## 验证手段分层

| 层 | 命令 | 能证明什么 |
|---|---|---|
| 签名算法 | `cargo test --test crypto_vectors` | 算法与黄金向量一致（材料被轮换时这里仍绿） |
| 契约 | `cargo test --workspace --locked` | 当前基线 472 passed / 2 ignored + mock 上游的门/重试/回退行为 |
| 文档契约 | `python scripts/check_api_doc.py` | 文档路径片段、参数名与注册关系的结构性检查；不证明默认值、响应字段或鉴权语义 |
| 上游锚点 | `python scripts/check_upstream_blobs.py` | 与 `11f463a9` 逐字节一致的文件没被偷偷改过 |
| 上游漂移 | `python scripts/check_upstream_core.py` | 上游预编译核心有没有被替换（手动、需网络） |
| 离线 e2e | `python clients/python/e2e.py --binary …` | 真实二进制 + mock 上游，探测 75 条已实现文档路径（实验性账号路由默认关、回 403 非 404） |
| 活体 | `python clients/python/live_probe.py …` | 手动只读真实上游探针，记录状态与响应形状 |

**上游已无源码可对照**，所以前三层是自持的；上游侧的主要信号是
`check_upstream_core.py` 的二进制 blob 变化、公开壳 `lib/src/rust/` 的 FRB 绑定，
以及公开 plugin host 的接缝契约
（注意：闭源后该绑定已零变更，不能当作"上游没动"的证据）。

## 历史残留蒸馏：独立维护的黑盒判据

上游 Git 历史中删除的 `.agents/notes`（2026-09）、`AGENTS.md`（至 2026-10-21）、
`patches/fqapi/README`（至 2026-09-24）与删源前 `DEVELOPMENT` 快照（2026-12-01）
只作为**历史证据**使用，不原样入库，也不代表当前上游事实。引用时
标注日期；能由当前代码、离线夹具或 live probe 复核的，才升级为本项目契约。

来源链锚点（2026-12-02 的 prebuilt README）：公开仓冻结基线 `11f463a9` 对应
私仓核心提交 `6a46130f`、导入 tree `f4821088`、App `1.0.207+212` 与 FRB `2.13.0`。这条链用于解释
`check_upstream_core.py` 的 blob 漂移起点；后续成品版本、平台数或 plugin host 变化只
是协议信号，不能反推闭源核心内部实现。

从历史实测中保留以下判据：

| 现象 | 判据 |
|---|---|
| `code=0` 但列表为空 | 先怀疑参数命名空间、真实容器 id 或响应下钻层级，不要先怀疑签名。段评、榜单和作者书单都出现过这种静默失败 |
| 段评计数有数、列表为空 | 核对 `book_id`、章节 `group_id`、`para_index`、`item_version` 与 `server_channel=38`；官方宿主值不保证对匿名设备有效 |
| timeline 返回 `1301008` | 先显式传 `genre=1/0` 与有效 `tone_id`；仍为 `1301008` 时按“无字幕”处理 |
| 作者页作品不对 | 读作者信息响应里的 `author_book_info`；`authors/{id}/bookshelf` 是分类书单聚合，不是作者作品 |
| 榜单零条目 | `rank_id` 必须是首页卡片真实 `cell_id_str`；解析时先看 `cell_view.cell_data[].book_data`，没有再下钻一层，并用条目数而非 `code` 验证 |
| 搜索联想为空/报错 | 2026-12-13 已实现：上游 `search/suggest/v` 参数名必须是 `q`（`keyword` 回 100103）；先核对参数名，不要怀疑路由缺失 |
| 正文看似成功但仍是密文 | 图文正文只接受解密成功标记 `content_decrypted=true` 且正文为非空 UTF-8；旧头格式兼容不能放宽这个成功判据 |
| 详情字段解析为空 | 上游数值常以字符串返回，音色字段用小写键；字段名与语义不一致时以真实响应形状为准 |

独立维护时，公开壳的 FRB 绑定、prebuilt blob，以及当前公开 plugin host（2026-12-13
观察）的 signed-request 映射和 manifest 规则，都是**接缝信号**；后者不是历史残留
材料本身证明的内容。发现变化后先做黑盒差分：离线契约 → mock 上游 →
手动 live probe。不要因为上游公开仓出现新 UI 或插件能力，就默认本服务必须跟随；
是否吸收取决于 HTTP 服务场景、鉴权边界和可验证性。

## 改常量时的规矩

1. 先跑 `check_upstream_blobs.py`：如果改的是与上游一致的文件，
   那不是"修协议"，是引入偏离 —— 必须先在 `docs/UPSTREAM.md` §3.3 登记。
2. 改完跑 `crypto_vectors`；向量红说明改坏了算法，而不是材料过期。
3. 任何常量变更都要在 `docs/UPSTREAM.md` 追加一行，写清**行为影响**。
4. 不要用反编译 `prebuilt/core/*.so` 作为常规手段 —— 既脆弱，也与
   `PROTEST-2026-12-05.md` 的合规立场冲突；只在协议彻底断裂时考虑，并先做法律评估。

---

## 协议适配工作流

上游变了怎么办，固化成五步。**不要跳步**，尤其是第 1 步和第 5 步。

1. **先拿到证据。** 跑 `clients/python/live_probe.py --token … --compare <上次报告>`。
   它给出哪条链路、什么状态码、响应形状有没有变。没有这一步的"修复"都是猜。
2. **按现象分类。** 用本文的六个小节定位到 3 个以内候选文件：
   403 → 签名（§1）；注册失败 → §2；密文 → §3；播放空门 → §4；空结果 → §5；池异常 → §6。
   先排除"池空"和"我们自己改坏了"（`check_upstream_blobs.py`）。
3. **推断新值。** 上游源码已删，只有三个信息源：
   公开壳的 `lib/src/rust/` FRB 绑定、真实响应本身、以及 `docs/UPSTREAM.md` §1.8 记录的
   本地 `11f463a9` 快照。**不要反编译 `prebuilt/core/*.so`** —— 见上文第 4 条。
4. **三层验证。** 黄金向量（`crypto_vectors`）→ mock 契约（`cargo test --workspace`）→
   live probe。三层都过才算修好；只过前两层说明线上行为没验证。
5. **登记。** 在 `docs/UPSTREAM.md` 追加偏离与验证记录（含**行为影响**），
   更新 `scripts/upstream-baseline.json`（需要维护者保存的 `11f463a9` 本地快照；公开上游已无 `rust/` 可 clone），
   并把新常量写回本文对应小节。

**什么时候该放弃某条链路**：如果上游把某个端点彻底关掉（持续 403 / 业务码拒绝），
不要试图绕过。把它记进 `docs/PORTING-ANALYSIS.md` 的已知问题，让调用方知道这条链路不可用。
