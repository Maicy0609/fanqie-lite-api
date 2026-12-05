# 运维手册

本文覆盖**单实例部署**的日常操作：数据在哪、怎么备份、坏了怎么办、哪些事不能做。
路径与行为均取自当前实现，不是约定 —— 与代码不一致时以代码为准，并请修正本文。

多实例横向扩展**不在支持范围内**：设备注册量会成倍放大，风控更容易触发。

---

## 1. 数据目录布局

| 路径 | 内容 | 备份必须 |
|---|---|---|
| `<data-dir>/pool.key` | 设备池主密钥，32 字节的十六进制（64 字符），以 `0600` 创建 | **是** |
| `<data-dir>/config/device_pool.json` | 设备池（密钥存在后整体加密写入） | **是** |
| `<data-dir>/config/config.json` | 首次启动种子化的配置 | 否（可重新生成） |
| `<data-dir>/config/filter.json` | 首次启动种子化的过滤器 | 否 |
| `<data-dir>/src/` | 媒体缓存：CENC 密文 + sidecar key，LRU 上限 512 MiB | 否（可重新下载） |

**token 不在数据目录里。** 它来自 `--token` 或 `FQ_API_TOKENS`，必须单独记录（见 §5）。

`pool.key` 与 `device_pool.json` **必须成对备份**：
只有密钥没有池文件毫无意义，只有池文件没有密钥则服务**拒绝启动**。

## 2. 备份与恢复

```bash
# 备份：两者一起打
tar czf fqapi-backup-$(date +%F).tar.gz -C "$DATA_DIR" pool.key config/device_pool.json

# 恢复：解到同一个 data-dir，然后正常启动
tar xzf fqapi-backup-2026-12-05.tar.gz -C "$DATA_DIR"
```

**演练**（建议每季度一次，在测试机做）：

1. 记录当前 `GET /readyz` 的 `devices` 数量。
2. 停服务，备份，按上面的命令解到**另一个空目录**。
3. 用 `--data-dir <新目录>` 启动，确认 `/readyz` 的 `devices` 与步骤 1 一致。
4. 跑一次 `clients/python/live_probe.py --token … --compare <上次的 probe.json>`，
   确认无漂移。

第 3 步是唯一能证明"备份真的能用"的检查 —— 密钥正确但池文件是旧的这种情况，
服务会正常启动，只是身份数量对不上。

## 3. `pool.key` 丢了会发生什么

**服务拒绝启动**，并给出明确报错：

> `… is encrypted but no key is available. Restore pool.key or set FQ_POOL_KEY;
> generating a new key here would discard every device identity in the pool.`

这是刻意的：生成新密钥会让池读成空，全部设备身份被新注册的替换掉。
所以恢复只有两条路：

1. 从备份恢复 `pool.key`（首选）。
2. 用 `FQ_POOL_KEY=<64 位十六进制>` 提供同一个密钥。**环境变量优先于文件**，
   且文件不会被创建。

如果两者都没有，只能接受"全部身份重新注册"：删掉 `config/device_pool.json`
与 `pool.key`，让服务重新生成。代价是重新注册全部设备，且短时间内上游风控概率上升。

**不支持密钥轮换。** `pool_crypto.rs` 有 `*_with_key` 变体，但没有任何轮换命令：
用旧密钥解密全部身份、再用新密钥重加密，属于核心改动，需要单独立项。
在此之前，"换密钥"等同于"丢弃全部身份"。

## 4. 设备池异常处置

| 现象 | 处置 |
|---|---|
| `/readyz` 长期 503、`devices: 0` | 冷启动要注册整池（5 台，每台间隔 2 秒），先等 10–20 秒。仍为 0 则看 `rust.log` 的注册错误，按 `docs/UPSTREAM-PROFILE.md` §2 定位 |
| 池文件损坏 | 服务会把无法解析的池当空处理。先看备份；有备份就恢复 `pool.key` + `device_pool.json` |
| 部分设备失效 | 401/403 会退役该设备，429/5xx/传输错误只重试不退役。属正常自愈，观察 `rust.log` 的退役记录 |
| 按版本号批量退役 | `device/mod.rs` 在加载时退役"用别的 `version_code` 注册"的设备。升级上游版本号后出现批量退役是预期行为；旧池该字段为空表示未知，会被保留 |
| 池文件是明文而密钥已就位 | `needs_migration` 会在启动时标记迁移，但 `save` 只在下一次变更时触发；空闲主机可能一直不迁移。主动触发一次写操作即可（或调用 `DevicePool::persist()`） |

## 5. token

- 来源：`--token <value>` 或 `FQ_API_TOKENS`（**没有配置 token 时服务拒绝启动**）。
- 校验：Bearer；`/src/*` 另外接受 `?token=`（为上游客户端的缓存路径刻意保留，
  代价是这些 URL 本身就是凭据 —— 不要把它们写进日志或贴到工单里）。
- `--anonymous-read`：读接口免 token 的显式开关。**即使打开，三类路由仍强制要 token**：
  `/api/v1/account/*`、媒体路径、需要 capability 的路由。
- **轮换**：改 `--token` / `FQ_API_TOKENS` 后重启即可，旧 token 立即失效
  （token 存在进程内存里，不落盘、不进缓存）。
- **吊销**：同上；没有独立的吊销列表，因为没有持久化的会话。

## 6. 部署基线

- **默认只监听 `127.0.0.1`。** 要对外提供服务，必须放在反向代理后面并启用 TLS。
- 进程自建 axum listener，核心的 loopback adapter 以 `ListenMode::Disabled` 启动 ——
  否则它的读路由会在公开的、带鉴权的 listener 旁边开一个免鉴权的侧门。
- `/api/v1/account/*` 会把用户的**上游 Cookie** 转发出去。**除非确实需要账号采集，
  否则用 `--no-account-routes`（或 `FQ_ACCOUNT_ROUTES=0`）关掉它** —— 关闭后这组路由
  直接返回 `403`，持有有效 token 也进不去。默认开启是为了兼容既有部署；启动时会打印提示。
- 管理页（`/admin`）用 token 登录换取 HttpOnly session cookie
  （`Path=/admin; SameSite=Strict`，cookie 里不含 token 本身，会话随进程结束）。
  **管理页不要直接暴露到公网**。

## 7. 安全现状

**已做到的：**

- **token 比较是常量时间**：`TokenStore::contains` 用 `constant_time_eq` 逐项比较并把结果
  OR 起来，命中与否不因在列表中的位置而可区分。
- **管理页登录有暴力破解限速**：60 秒窗口内 5 次失败后返回 `429` 并带 `Retry-After`；
  成功登录清空窗口，所以误输两次不会把自己锁在门外。每个进程一份计数，重启即清零。
- **管理页会话**：`HttpOnly` + `SameSite=Strict` + `Path=/admin`，cookie 里不含 token，
  12 小时 TTL，随进程结束。
- **account 路由可关闭**：`--no-account-routes` / `FQ_ACCOUNT_ROUTES=0` 时
  `/api/v1/account/*` 直接返回 `403` —— 持有有效 token 也进不去。默认开启以兼容既有部署，
  启动时会打印一行提示。

**仍然没有的（需要单独立项）：**

- **除登录外没有任何限速**：API、管理页的其余接口都没有。公网暴露时必须在反代层做。
- **管理页没有 CSRF token**，目前靠 `SameSite=Strict` 缓解。
- **token 没有作用域**：一把万能钥匙。只读/只写/管理的分离尚未实现。
- **`cargo audit` 未接入 CI**（可手动跑）。

## 8. 可观测性

当前可用：

- **访问日志**：每个请求一行，含被拒的 401/413。
- **`rust.log`**：核心侧日志，含注册、退役、播放门打点与上游错误分类。
- **管理页**：最近请求列表与设备池视图。
- **`GET /healthz`**（免 token）：进程存活 + `devices` 数量。
- **`GET /readyz`**（免 token）：至少一台可用设备才 200。
- **`clients/python/live_probe.py`**：手动只读探针，产出可对比的 JSON 报告。

指标化（请求数/状态码/耗时、上游错误分类、池 gauge、播放门健康度、缓存字节数）
见 §9。

## 9. 指标（`GET /metrics`）

手写 Prometheus 文本格式，不引入任何依赖。**需要 token** —— 它报告池数量、门健康度与缓存大小，
属于运维细节而不是内容，所以不像 `/healthz`、`/readyz` 那样免鉴权。

| 序列 | 类型 | 含义 |
|---|---|---|
| `fqapi_build_info{version}` | gauge | 构建版本 |
| `fqapi_requests_total{status}` | counter | 按响应状态码计数（含被 token 层拒绝的 401/413） |
| `fqapi_request_duration_seconds_{count,sum,max}` | summary | 请求耗时 |
| `fqapi_devices` | gauge | 可用设备数（走核心 `/health`，与 `/readyz` 同一口径） |
| `fqapi_cache_bytes` / `fqapi_cache_entries` | gauge | 媒体缓存体积与文件数，30 秒内复用一次探测结果 |
| `fqapi_playback_door_blocked{door,host}` | gauge | 该门是否正被冷却停用 |
| `fqapi_playback_door_empty{door,host}` | gauge | 该门上一次响应是否空 body |
| `fqapi_playback_door_last_success_age_seconds{door,host}` | gauge | 距上次成功的秒数，从未成功为 `-1` |

门列表遍历 `routes()` 而不是健康表：**从未被探测过的门也会出现**（显示为健康），
否则刚启动的进程会显示成"所有门都失败"。

**未提供的：上游错误分类**（`DeviceFailed` / `Transient` / `EmptyPlaybackBody` / `TooLarge`）。
`endpoints/base.rs` 在边界上把 `ClientError` 压成 `ApiError::Internal`，服务端拿到响应时类别已经丢了；
要按类计数就得改动一个与上游逐字节一致的文件。状态码计数已经能看出错误总量。

`fqapi_devices` 与缓存序列在核心未通过 `runtime::init_core` 初始化时会被**省略**（不是报 0）——
集成测试就是这种情况。

## 10. 媒体缓存（`<data-dir>/src/`）

缓存里一份视频是两半：`<name>.mp4`（下载时的原始字节，CENC 时即密文）加
`<name>.mp4.key`（sidecar key，十六进制）。两者缺一不可。

**现状与自愈路径：**

| 情况 | 行为 |
|---|---|
| 有 `.mp4` 没有 `.key` | 服务路径返回 **503** 并提示 `re-resolve the source`，绝不发密文。客户端重新解析会重写 sidecar。文件本身由 LRU 老化淘汰 |
| 池文件被手工删掉一半 | 同上：能解析的仍可服务，缺 key 的 503 |
| 孤儿 `.key`（视频已不在） | LRU prune 会删（"它的视频没了就永远不会再被服务"） |
| 孤儿 `.part` / `.tmp` | **启动时清扫**（新增）：超过 2 小时的视为孤儿并删除。prune 刻意不碰在途文件，所以这是唯一的清理点 |
| 写入失败（磁盘满等） | 下载直接失败并清掉 `.part`（新增）；启动清扫兜底 |
| 缓存目录被整体删掉 | 启动会 `create_dir_all` 重建；内容重新下载 |
| 明文 MP4 残留（旧格式） | 启动时 `migrate_plaintext_video_cache` 只删"可证明是明文 MP4"的文件，删不掉的记进 `.cachefmt-v2-pending` 下次重试；永不阻塞启动 |

**LRU 上限 512 MiB**（视频与漫画图片共用 `src_dir` 预算）。

**手工清理**（服务停止时最安全）：

```bash
# 删除全部缓存：下次请求会重新下载
rm -rf "$DATA_DIR/src"
# 只清在途残留
find "$DATA_DIR/src" -maxdepth 1 \( -name '*.part' -o -name '*.tmp' \) -mmin +120 -delete
```

不要手工改写 `.mp4` 或 `.key` 的内容：`cache_cenc_state` 靠解析 moov 判断加密状态，
改坏的文件会被当成"无法判断"，既不服务也不被迁移逻辑删除，只能等 LRU 淘汰。
