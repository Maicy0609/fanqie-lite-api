# API 参考

服务端登记了 56 个 API，本文列出 78 条路径，其中 1 条只有路由、没有 handler，1 条服务端契约路径由 HTTP 外壳直接回答。
多数业务响应保留上游 JSON 形状，但并非全部原样透传：服务端会注入签名、解密正文、
归一化部分媒体/音频字段、把媒体落盘成 `/src/...`，书旗与 account 路由还会返回本地
包装结构。客户端应以各节说明为准，不要假设所有字段都与上游逐字节一致。

## 通用约定

| 项 | 约定 |
|---|---|
| Base URL | `http://<host>:18921`（默认只监听 127.0.0.1） |
| 鉴权 | `Authorization: Bearer <token>` |
| 参数 | 业务参数主要走 **query string**；设备绑定 POST 也从 query 读参数。account 路由只接受 JSON body 且 query 必须为空 |
| 未知参数 | query 中通常忽略；account JSON 的未知字段会被拒绝 |
| 请求体 | 公开服务先缓冲最多 1 MiB，超限返回 `413`；account handler 的 16 KiB 上限或 query 非空返回 `400`；admin login/token body 上限 8 KiB，超限返回 `400` |
| 成功 | 通常 `200`。业务错误也常是 `200` + `code != 0`，要看 body |
| 常见本地错误 | `400` 参数错误、`401` 未鉴权、`403` account 路由已关闭、`404` 路径不存在、`405` 方法错误、`413` body 过大、`416` Range 不可满足、`429` 管理页登录限速/账号写限速、`500` 上游/解密失败、`502` 管理页补设备或部分 account 上游失败、`503` 未就绪/缺媒体密钥、`504` dispatch 超时 |
| 其它状态 | 媒体 Range 成功为 `206`；管理页登录/登出为 `204`；启用 `anti_crawler` 时未知路径可能 `302` 重定向 |
| 响应编码 | 默认紧凑 JSON、不压缩。`--gzip-json` 时按 `Accept-Encoding` 压缩大于 256 字节的 `application/json`；`--pretty-json` 时缩进 dispatch 返回的缓冲 JSON。两项可单独开关 |

核心内部取消结果是 `499`，但公开 HTTP 客户端断开连接时不会收到这个响应。路径里的
`{id}` 都是上游 id（通常为数字字符串），不是本地自增。

router 会去掉一个尾斜杠，部分 matcher 还会忽略额外尾段或回落到父 handler；这些是
兼容行为，不是稳定契约，客户端应使用本文列出的精确路径。核心 `/health` 也可经公开
监听器到达，但它是内部口径，探针请用 `/healthz` 与 `/readyz`。

## 鉴权例外

| 路径 | 规则 |
|---|---|
| `/healthz`、`/readyz` | 永远开放 |
| `/admin`、`/admin/` | 直接返回登录页面；`POST /admin/login` 用表单 token 换会话，`POST /admin/logout` 不要求已有会话 |
| `/admin/api/*` | 校验管理页登录会话，不接受 API Bearer token 代替会话 |
| `/metrics` | 默认要 token；`--anonymous-read` 时按当前实现会免 token |
| `/src`、`/src/*` | **永远**要凭证；额外接受 `?token=<token>`（`<img>`/`<video>` 发不了 header） |
| `/api/v1/account/*` | 永远要 token；用 `--no-account-routes` / `FQ_ACCOUNT_ROUTES=0` 关闭后返回 `403` |
| 账号写/个性化推荐（见账号节） | **默认关闭**（会改账号状态，须显式开启），关时 `403`；`--account-write` / `FQ_ACCOUNT_WRITE=1` 开启（旧名 `--experimental-account-write` / `FQ_EXPERIMENTAL_ACCOUNT_WRITE=1` 保留别名）；`--anonymous-read` 绝不放行，`--no-account-routes` 一并关闭 |
| 设备绑定写路由 | 永远要 token，且必须 POST |
| 其余 dispatch 路径 | 默认要 token；`--anonymous-read` 时按路径放行，包括未知路径与核心 `/health`，不按方法判断只读 |

`?token=` 只在 `/src/*` 生效，打 API 路由会被拒。若 `/src/*` 请求同时带了可解析
但错误的 Bearer token，服务不会再回落到有效的 query token；畸形或非 Bearer header
则会继续尝试 query token。

## 媒体

| 路径 | 说明 |
|---|---|
| `GET /src/{file}` | 服务端缓存并解密的媒体。支持 `Range` / `HEAD`，不可满足返回 `416` |

`/api/v1/videos/{id}` 不带 `mode=stream` 时会把整集下载到缓存，文件名可能是
`/src/{video_id}.mp4`、`.m4s` 或 `.ts`。CENC 文件保持密文，内容密钥存在同名 `.key`
sidecar，`/src` 服务时按 `Range` 在内存解密；clear 文件按原字节保存。已证明为 CENC
但 sidecar 缺失或无效时返回 `503`；已证明为 clear 的文件不要求 sidecar。带
`?mode=stream` 时返回 CDN 地址与 `key_hex`，服务端不落地该视频。漫画通常解密后以
`/src/img_{sha256}.{ext}` 提供，特定 fallback 可返回远程图片 URL。媒体响应带
`Cache-Control: private, max-age=3600`。

---

## 服务端契约

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/capabilities` | — | — | 机器可读能力清单：服务端版本、插件协议 v2、能力名、14 类 signed 路由映射与鉴权状态；`pluginRuntime=false` 表示当前不加载插件，详见 `docs/PLUGIN-PROTOCOL.md` |

## 首页与推荐

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/recommend/homepage` | — | `tab_type`(2) `tab_index` `last_tab_index` `offset` `session_id` `client_template` | 首页推荐流。`tab_index` 必须跟着 `tab_type` 走，写死 0 会拿到错误的区块 |
| GET | `/api/v1/recommend` | — | 同上 | `homepage` 的别名 |
| GET | `/api/v1/recommend/channels` | — | `tab_type`(16) `last_tab_type`(-1) | 频道表，`data.tab_item[]` 逐条下发 |
| GET | `/api/v1/recommend/series-feed` | `cell_id` | `tab_type`(16) `offset` `session_id` `client_req_type`(2) `client_template`(2) `unlimited_selector_change_type`(2) `screen_width_px`(1281) `cell_name` `cell_sub_id` `selected_items` `sub_selected_items` `filter_ids` | 短剧 feed。`cell_id` 来自首页响应。分页靠 `offset` + 首页响应下发的 `session_id` 一起传（只加 offset 不带 session 会拿到新一轮推荐而非下一页）；首屏 `unlimited_selector_change_type=2`，翻页官方传 `1` |
| GET | `/api/v1/recommend/ugc-stories` | — | `offset` `session_id` | 官方短篇故事 feed（`tab_type_new=8`）。`offset` 必须是非负整数，写错直接 400 |
| GET | `/api/v1/series/{series_id}/related` | `series_id` | — | 相关短剧 |

榜单目录链：先打 `recommend/homepage`，在响应 cell 中找榜单卡片，取其 `cell_id_str` 作 `/rank/{rank_id}` 的 `rank_id`，分类目录在卡片 `rank_with_category_data.rank_algo_list[]` / `sub_info_list[]`；没有独立榜单目录接口，跳过首页直接猜 rank_id 只会拿到零条目。

## 搜索与分类

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/search` | `query` 或 `q` | `offset` `passback` `count` `tab_type`(1) `search_type` | 综合搜索。`tab_type`：综合 1 / 小说 3 / 短剧 11 / 漫画 8 / 听书 2 |
| GET | `/api/v1/search/fanqie` | `query` 或 `q` | `offset` | 换用番茄另一条搜索上游 |
| GET | `/api/v1/search/suggest` | `q` | — | 搜索联想词（`keyword` 为回退别名，`q` 优先），`data.query_result[]` + `query_result_v2[]`（含高亮）。2026-12-13 候选试探命中上游 `search/suggest/v?q=` 后实现 |
| GET | `/api/v1/search/hot` | — | `show_type`(472) | 热搜榜（官方 472 榜单） |
| GET | `/api/v1/search/cue` | — | `cue_type` `tab_type` `tab_name` | 搜索框轮播提示 |
| GET | `/api/v1/category` | — | `category_tab`(1) | 分类首页（1 男频 / 2 女频） |

分页用 `offset` + `passback` 双游标：`passback` 缺省时回落 `offset`。

**搜索结果的真实容器是 `search_tabs[]`**（每个 tab 有 `tab_type` / `title` / `data[]` /
`passback` / `next_offset`）。上游现在不再返回顶层的 `data.books`：`data` 常为空对象，
条目在 `search_tabs[].data[].book_data` 里；短剧/漫画/听书等 tab 也在这里，只是
`tab_type` 不同。客户端（含上游 Flutter 端）就是按 `search_tabs` 解析的。

## 书籍

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/books/{book_id}` | — | — | 详情（legacy） |
| GET | `/api/v1/books/{book_id}/detail` | — | — | 同上 |
| GET | `/api/v1/books/{book_id}/directory` | — | `api_type` | 目录，`data.item_data_list[]` |
| GET | `/api/v1/books/{book_id}/directory/novel` | — | — | 图文目录（另一上游） |
| GET | `/api/v1/books/{book_id}/directory/fanqie` | — | — | `fanqienovel.com` 的目录 |
| GET | `/api/v1/books/{book_id}/chapters/summary` | `item_ids` | — | 本章说。**章节 id 走 query 的 `item_ids`，不在路径里** |
| GET | `/api/v1/books/{book_id}/reviews` | — | `count`(20) `cursor` `sort`(1) `fold_type`(1) `offset` | 书评。comment/list 正常时分页靠 `cursor`；Code=110001 时自动回退 ugc novel_comment/book（2026-12-19 实测 code=0，`data.comment[]` 透传、分页靠 `offset`/`next_offset`） |
| GET | `/api/v1/books/{book_id}/comments` | — | `count` `offset` | 段评聚合（legacy） |
| GET | `/api/v1/books/{book_id}/related` | — | — | 相关推荐 |
| GET | `/api/v1/books/{book_id}/tones` | — | — | 音色列表 |
| GET | `/api/v1/books/{book_id}/video-match` | — | — | 阅读器「小说改编短剧」入口：本作是否已有短剧。需要设备签名，走 `reader/video/timepoint` |
| GET | `/api/v1/books/{book_id}/share` | — | `mode`(both) | 分享信息。`mode=share`/`both` 返回分享信息，`mode=excerpt` 返回摘录列表，其余值返回 `{excerpts:null, share_info:null}` 不打上游 |
| GET | `/api/v1/novels/{post_id}` | — | — | 帖子 / 长书评详情 |

## 正文

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/chapters/{item_id}` | — | `api_type` `book_id` | 单章正文。默认走 full 形状并解密；`api_type=batch` 走 batch，`api_type=novel` 走图文 DH。2026-12-19 起默认正文面空 body/非零 code 时自动回退：带 `book_id` 走 chapters/full，否则走图文 DH |
| GET | `/api/v1/chapters/batch` | `item_ids` | `book_id` | 批量正文，逗号分隔。2026-12-19 起 batch_full code=110 时，带 `book_id` 自动用 chapters/full 多章替代（形状映射回 batch），无 book_id 透传错误信封 |
| GET | `/api/v1/chapters/full` | `book_id` `item_ids` | — | CM/DH 握手解密，单次最多 3000 章 |
| GET | `/api/v1/chapters/{item_id}/novel` | — | — | 图文正文，另一组 DH |
| GET | `/api/v1/chapters/{item_id}/toutiao` | — | — | 头条源正文 |
| GET | `/api/v1/chapters/{item_id}/reviews` | — | `item_version` `comment_source`(3) | 段评计数 map（idea/list）：按段落 ID 索引的 count/bubble_data，**无正文**。`item_version` 取目录 `item_data_list[i].version` |
| GET | `/api/v1/chapters/{item_id}/paragraphs/{n}/reviews` | — | `item_version` `comment_source`(3) | 同上计数 map；路径段 `{n}` **不生效**（历史兼容，勿依赖） |
| GET | `/api/v1/chapters/{item_id}/paragraphs/{n}/short-reviews` | — | 同上 | 与上一行同义（历史兼容） |
| GET | `/api/v1/chapters/{item_id}/paragraphs/{para_id}/comments` | `book_id` `item_version` | `count`(20) `cursor` `offset`(0) `sort`(1) | **段评正文**。`para_id` 是正文 HTML `<p idx="N">` 的段落 ID（非序号），先用计数 map 看哪段有评论；`item_version` 取目录 `item_data_list[i].version`。分页靠 `cursor`（响应 `common_list_info.cursor`），2026-12-13 真实验证。2026-12-19 起 comment/list 整面 Code=110001 时自动回退 `GET /reading/ugc/idea/comment_list/v/`（分页靠 `offset`，响应形状为 `data.comments[]` 透传，与 comment/list 的 `data.data_list[]` 不同，客户端需兼容两种形状） |
| GET | `/api/v1/chapters/{item_id}/timeline` | — | `genre`(4) `tone_id`(99) | 听书字幕时间轴。历史实测表明默认 `genre=4, tone_id=99` 可能稳定返回 `1301008 no available speech text`；调用方应显式传 `genre=1` 或 `0` 与有效 `tone_id`，并把 `1301008` 视为“无字幕”而非传输失败 |
| GET | `/api/v1/chapters/{item_id}/timepoints` | `book_id` | `tone_id` `req_type`(3) | 听书与正文的同步映射：音频毫秒 → 段落/字符偏移。`req_type`：1=TTS、2=真人讲书、3=段落对齐音频（默认，唯一稳定带偏移）、4=段落对齐文本（偏移全零）、5=本地书 TTS；错误码 `101049` 表示该书无 TTS 产品、`101002` 表示无讲书数据，都不是传输失败。`tone_id` 缺省 `0`，真实音色 id 取 `/books/{book_id}/tones` |

正文有多条解密链。单章接口在特定失败且能确定 `book_id` 时会回落到 `chapters/full`，
图文正文走 `chapters/{id}/novel` 的另一组 DH；不是所有失败都会自动跨链重试。
`full` 需要握手，通常更慢。

## 短剧

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/videos/{video_id}` | — | `mode` `transcode` | 播放源。`mode=stream` 返回 `{video_url, key_hex, variants[]}`；`transcode=1` 表示调用方自带 bytevc2 转码器，服务端放宽编码门禁返回 bytevc2 源，不传则保持严格门禁（bytevc2 档位被拒） |
| GET | `/api/v1/videos/{series_id}/detail` | — | `video_id_type`(1) `source`(5) `video_platform` | 剧集详情。**路径占位符实为 `series_id` 不是单集 vid**（传 vid 返回 code=101000）；与 `/series/{series_id}` 同一上游。响应透传上游：`data.video_data` 为剧集主体，另有 `video_relate_book`/`comment_cnt` 等字段（batch 列表级没有这两项）。`video_platform` 不传则不下发，勿写死 |
| GET | `/api/v1/videos/{video_id}/danmaku` | `series_id` | `start_offset_time` `playlet_item_duration` `cursor` | 弹幕。`vid` 作 `group_id`，`series_id` 作 `book_id`；`playlet_item_duration` 单位是秒 |
| POST | `/api/v1/videos/{video_id}/danmaku/add` | `text` `series_id` | — | 发弹幕（写，需令牌） |
| GET | `/api/v1/series/{series_id}` | — | — | 剧集详情（series 形式，与 `videos/{id}/detail` 同一上游） |
| GET | `/api/v1/series/batch` | `series_ids` | `video_id_type`(1) `source`(5) `video_platform` | 批量剧集详情（列表级）。`series_ids` 逗号分隔、去重、最多 5 个数字 id，超过返回 400；转发官方 `POST /novel/player/multi_video_detail/v1/`（body 为 `series_id` 逗号字符串 + 同单条的 `biz_param`，2026-12-13 真实验证 code=0）。响应 `data.<series_id>.video_data` 与单条同构、每项只有 `video_data`，无 `video_relate_book`/`comment_cnt`，播放页/详情页仍走单条 |
| GET | `/api/v1/series/{series_id}/comments` | — | `count`(10) `cursor` `sort`(1) `tag` `insert_comment_ids` `offset` | 剧评。comment/list 正常时分页靠 `cursor`；Code=110001 时自动回退 ugc novel_comment/book（series_id 作 book_id，2026-12-19 实测 code=0，`data.comment[]` 透传、offset 分页） |
| POST | `/api/v1/series/{series_id}/comments/add` | `text` | — | 发剧评（写，需令牌） |
| GET | `/api/v1/series/{series_id}/comments/{comment_id}/replies` | — | — | 回复列表 |
| GET | `/api/v1/series/{series_id}/hot-comments` | — | `vid` | 热评与右栏计数 |
| GET | `/api/v1/series/{series_id}/share` | — | `album_id` `current_chapter_id` `first_chapter_id` `share_timestamp` `entrance` `video_type` | 分享（share_type=7）。可选参数仅在传了非空值时下发上游；缺省不带剧集上下文 |

`variants[]` 是服务端排序后的清晰度列表，空数组表示单流（客户端应隐藏清晰度入口）。
默认编码门会拒绝 `bytevc2`；只有调用方传 `transcode=1` 声明自带转码器时，列表和
选中源才可能包含 `bytevc2`。除 `mode=stream` 外的 `mode` 值都按默认缓存路径处理。

播放源由服务端在两条上游「门」之间自动选：V5 签名的 `multi_video_model/player/v1`
为主，它返回 `200` 但 body 为空时，改用 V5 签名的 `video_tab` 回退门（同一设备身份），
并把空门冷却一段时间；连续多轮全空才换身份。**这些都在服务端完成，客户端只看
`video_url` / `key_hex` / `variants[]`，不需要知道走的是哪条门。**

## 评论

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/comments/{comment_id}/replies` | `group_id` `book_id` | `count` `comment_source` `comment_type` `group_type` `server_channel` `item_id` `item_version` `para_index` | 回复列表。`group_id` / `book_id` 用于定位评论容器；上游按 `comment_source` / `comment_type` / `group_type`（可选 `server_channel`）四元组切分评论命名空间，默认 501 / 2 / 1，`server_channel` 未传或不是整数时不发送；四元组错一个不报错但 `reply_list` 为空；`count` 默认 20，范围 1–50 |
| POST | `/api/v1/comments/{comment_id}/digg` | — | `liked` `target_type`(1) `book_id` | 点赞/取消（写，需令牌）。`liked=false` 为取消，其余（含不传）为点赞；`target_type`：1=评论、2=回复、5=短剧评论（短剧该用哪个未取证，调用方自定）；`book_id` 非空才下发。**`series_id` 不生效**（handler 不读，旧文档误记） |
| POST | `/api/v1/comments/{comment_id}/reply` | `text` `series_id` `reply_to_comment_id` | `reply_to_reply_id` `reply_to_user_id` | 回复（写，需令牌） |
| GET | `/api/v1/comments/short-url` | `target` | — | 分享短链解析 |

发弹幕、发剧评、点赞、回复这四条 POST 路由是**设备绑定写路由**：它们以本机的设备身份提交动作，所以即使开了
`--anonymous-read` 也必须带令牌。

## 漫画

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/manga/{item_ids}` | — | `api_type` `book_id` `show_html` | 漫画章节。通常返回 `images: ["/src/img_<sha256>.<ext>", ...]`，fallback 可为远程 URL |
| GET | `/api/v1/manga/videos/{pseries_id}` | — | — | 漫剧的剧集目录。返回形状与 `/books/{id}/directory` 相同（`data.item_data_list[]`）；分页参数 `offset`/`count`/`total`/`pseries_type` 上游已不再读取 |

`show_html=1` 时返回 `{content: "<img ...>"}`，不与 `images` 同时返回。

## 听书

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/audio/books/{book_id}` | — | — | 有声书详情 |
| GET | `/api/v1/audio/books/{book_id}/chapters/{chapter_id}` | — | — | 章节播放信息 |
| GET | `/api/v1/audio/play` | `item_ids` `book_id` | `tone_id`(0) | 播放源。`tone_id` 是音色 id，取 `/books/{book_id}/tones` 列表；缺省 0 为默认音色。timeline/wkcontent 的 `tone_id` 缺省 99 与此处不同，勿混用 |
| GET | `/api/v1/audio/wkcontent/{item_ids}` | — | `genre` `tone_id` | 文稿 |

## 作者与榜单

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/authors/{author_id}` | — | — | 作者信息；作者作品看响应里的 `author_book_info` |
| GET | `/api/v1/authors/{author_id}/bookshelf` | — | `count`(30) `offset`(0) | 分类书单聚合，**不是该作者的作品列表**；历史实测返回条目可包含大量不同作者。作者作品应读 `/authors/{author_id}` 的 `author_book_info` |
| GET | `/api/v1/rank/{rank_id}` | — | `algo_type`(101) `genre_tab`(2) `offset`(0) `rank_sub_info_id`(2) | 榜单数据。`rank_id` 必须是首页榜单卡片的真实 `cell_id_str`，占位 id 可能 `code=0` 但零条目；目录在首页卡片的 `rank_with_category_data.rank_algo_list[]` / `sub_info_list[]`，作品可能位于 `cell_view.cell_data[].book_data` 或再下钻一层的 `cell_view.cell_data[].cell_data[].book_data`，解析时先看本层再下钻；省略 `rank_sub_info_id` 时默认 `2`，不等于历史目录中的“全部”分类 `0` |

## 其它

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/items/{item_ids}` | — | — | 章节信息（不含正文） |
| GET | `/api/v1/articles/{item_ids}` | — | — | **未实现**：路由存在但没有注册 handler，返回 `404 unsupported api type` |
| GET | `/api/v1/forum-id` | `author_user_id` `book_id` `item_id` | — | 圈子 id |

## 书旗

书旗是独立于番茄的数据源，走自己的加密网关（keystream + MD5 签名 + `x-sq-public`），
**不使用番茄设备签名，也不消耗设备池身份**。响应结构与番茄不同，客户端按
`"source": "shuqi"` 区分。参数一律走 query。

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/shuqi/search` | `key` / `query` / `q` / `keyword` 任一 | — | 搜索。按该顺序取第一个非空值；上游返回无书节点时给空数组，不报错 |
| GET | `/api/v1/shuqi/book` | `book_id` / `bookId` / `bid` / `url` 任一 | — | 书籍详情 |
| GET | `/api/v1/shuqi/toc` | `book_id` / `bookId` / `bid` / `url` 任一 | — | 目录。优先 H5 全量页（保留 VIP 标记），失败才用 chapterinfo 递推 |
| GET | `/api/v1/shuqi/chapter` | 书 id 别名 + 章 id 别名 | `chapter_id` / `chapterId` / `cid` | 正文。`url=/sqch/<bookId>/<chapterId>` 只能解析章 id，仍须单独提供书 id。先试免签 CDN，失败才走加密口；整条回退链 15 秒预算 |

`book_id` / `chapter_id` 的别名与内部地址等价：`url` 可以是 `/sqbook/34078`、
`/sqtoc/34078` 或 `/sqch/<bookId>/<chapterId>`，也可以是带 `?bookId=` 的链接。
付费章节不做拦截，`utype` 保持 `pre_vip`。响应 `data.path` 标明实际命中链路：目录为 `h5`（全量页）或 `index`（chapterinfo 递推），正文为 `cdn`（免签 CDN）或 `chapterinfo`（加密口）；客户端可据此判断完整性（如 VIP 标记只在 h5 目录保留），不要把 `path` 当资源路径使用。

## 账号采集（默认不对外推荐）

这组路由**默认开启**；不需要时应关闭，见本节末尾。表中 `cookie` 可省略：管理页已保存 Cookie 时服务端自动填入（加密落盘、永不回显），请求体带了则以请求体为准。

| 方法 | 路径 | 必填 body | 说明 |
|---|---|---|---|
| POST | `/api/v1/account/fanqie/library` | `cookie` `resource` | 读用户番茄书架。9 个固定只读 RPC，URL/方法/路径全部白名单 |
| POST | `/api/v1/account/fanqie/history` | `cookie` `offset` `last_min_read_timestamp_ms` `is_first_load` | 读阅读历史。可选 `device_id`；本端点不接受 `resource` |
| POST | `/api/v1/account/fanqie/shelf/add` | `cookie` `book_id` | **默认关闭、会改账号状态**：加入书架（2026-12-19 真实验证成功并恢复） |
| POST | `/api/v1/account/fanqie/shelf/delete` | `cookie` `book_id` | **默认关闭、会改账号状态**：移出书架（2026-12-19 真实验证成功并恢复；须带 aid/version query） |
| POST | `/api/v1/account/fanqie/shelf/update` | `cookie` `book_id` `group_name` | **默认关闭、会改账号状态**：书架分组移动，`group_name` 必填（2026-12-19 实测：只带 `group_id` 返回 code=0 但落入未分组；`group_name` 可新建分组，`group_id` 可选同带），已真实验证移组并恢复 |
| POST | `/api/v1/account/fanqie/progress/update` | `cookie` `book_id` `item_id` `index` | **默认关闭、会改账号状态**：同步阅读进度，时间戳服务端生成（2026-12-19 实测原样报回成功、位置未变）；可选 `read_progress`/`genre_type` 应透传进度行原值（实测 read_progress 为独立整数、genre_type 随书，观测到 0） |
| POST | `/api/v1/account/fanqie/comments/add` | `cookie` `book_id` `text` `group_type` `data_type` `commit_source` | **默认关闭、会改账号状态**：发表评论。段评形状传 `para_index`+`para_content` 时默认四元组 15/1/0/2（2026-12-19 真实验证）；非段评四元组须调用方显式给出。可选 `item_id`、`comment_type` |
| POST | `/api/v1/account/fanqie/recommend/channels` | `cookie` | **默认关闭、只读**：Cookie 个性化频道表（参数与 channel_tabs handler 一致，仅多 Cookie 头）；可选 `tab_type`；2026-12-19 实测跨条件 Jaccard 0.026 |
| POST | `/api/v1/account/fanqie/recommend/series-feed` | `cookie` `cell_id` | **默认关闭、只读**：Cookie 个性化短剧 feed（参数与 series_feed handler 一致，仅多 Cookie 头，`cell_id` 取首页/channels 的 cell）；可选 `tab_type`/`offset`；2026-12-19 实测同 cell 跨条件 Jaccard 0.067 |
| POST | `/api/v1/account/fanqie/recommend` | `cookie` | **默认关闭、只读**：Cookie 个性化首页推荐（参数与 homepage handler 一致，仅多 Cookie 头）；可选 `tab_type`/`tab_index`/`offset`（offset 仅 0 有效，session 分页未打通），超界本地拒绝；2026-12-19 多轮对照实测个性化成立（跨条件 id Jaccard 0.00–0.02） |

`resource` 只能是 `history`、`shelf_list`、`shelf_info`、`progress_list`、
`progress_batch`、`folder_list`、`folder_detail`、`topping`、`tabs`。library 还接受
可选 `device_id`、`offset`、`book_type`、`book_ids`、`folder_id`；其中
`progress_batch` 要求非空 `book_ids`，`folder_detail` 要求 `folder_id`。响应是本地包装
结构，含 `resource`、`device_id`、`upstream_status` 与 `payload`，不是上游 JSON 原样透传。
library 的部分上游失败仍返回 HTTP 200，此时 `payload` 为 `null` 并带 `error`；
客户端必须检查包装结构，不能只看 HTTP 状态。

history 仍是实验性适配：`last_min_read_timestamp_ms` 虽为必填字段，当前转发上游时固定
传 `0`，不要把它当成已生效的分页游标；网页登录态与 App 接口的兼容性也未完成真实账号验收。

凭证只允许出现在 **POST body**（≤16 KiB），query 必须为空，Cookie 必须含非空的
`sessionid` / `sessionid_ss` / `sid_tt`。请求不跟随重定向，也不因失败换设备重试。
这两个端点默认开启并转发用户自己的账号 Cookie；不需要时用
`--no-account-routes` 或 `FQ_ACCOUNT_ROUTES=0` 关闭，关闭后返回 `403`。

账号写八条（书架增删/分组、进度、评论、个性化推荐三面）**默认关闭**，须显式
`--account-write` 或 `FQ_ACCOUNT_WRITE=1`（旧名 `--experimental-account-write` /
`FQ_EXPERIMENTAL_ACCOUNT_WRITE=1` 保留别名）；关时返回 `403`，
`--no-account-routes` 一并关闭，`--anonymous-read` 绝不放行。网站侧写要求 Cookie 含
`passport_csrf_token`（提取进 `x-tt-passport-csrf-token` 头，2026-12-19 实测
书架 add/delete 成功；`x-secsdk-csrf-token` 单独或双头均 403），缺失本地 `400` 不照发。
**合规要求**：所有参数本地严格校验（id 纯数字且有界、`index` ≤10000、评论文本
≤500 字、推荐 `tab_type` 只接受官方值、时间戳服务端生成当前时间），超界本地 `400`
绝不透传上游；账号操作本地真串行（互斥覆盖上游调用，带 Cookie 的推荐只读
同等）且两次至少间隔 1 秒，超限 `429`，禁止批量/高频，调用方还应串行并留足
间隔。书架 add/delete/update 与进度同步已真实验证并恢复原样（2026-12-19），段评发表四元组已真实验证（2026-12-19，group_type=15/data_type=1/comment_type=0/commit_source=2）；配方证据与风险见
`docs/ACCOUNT-WRITE-API.md`。响应包装含 `action`、
`upstream_status`、`payload`；上游失败时 `payload` 为 `null` 并带 `error`。

## 健康检查

| 路径 | 语义 |
|---|---|
| `GET /healthz` | 进程活着。恒 `200`，带 `{"status":"ok","devices":N}` |
| `GET /readyz` | 池中至少 1 个条目时 `200`，否则 `503 {"status":"starting","devices":0}` |

`devices` 是池中条目数，不验证 `secret_key` 是否非空，也不证明上游当前可用。冷启动会
在后台把池补到最少 5 个条目，但 readyz 可能在第一个条目出现后就转绿。就绪探针请用
`/readyz`，存活探针用 `/healthz`——就绪失败就重启容器是错的。
