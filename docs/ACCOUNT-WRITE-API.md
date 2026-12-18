# 网站侧账号接口族（未实现，待决策）

> **状态：未实现、未实测、待 Maicy 决策。** 本文只是把公开证据整理成
> 可决策材料，不代表已承诺的路线图；本仓库当前没有任何网站侧账号
> 写接口，也不要按本文假设它们可用。

## 来源与证据等级

- 下游公开项目 `momijineko/fanqie-web-reader`（以本项目为数据源的
  Web 阅读器）`routers/user.py`：书架增删/分组移动、进度上报、
  书架批量详情、用户信息、扫码登录。静态阅读，未运行其代码。
- 公开项目 `fysh1010/mcp-server-fanqie` `server/accounts.mjs`：
  扫码登录、书架/进度只读、划线/书签只读（personal_list/list）。
  静态阅读，未运行其代码。
- 两者都是**第三方实证**（作者声称在用），不是官方文档；参数、
  版本号、CSRF 头名在两项目间已有出入（见下）。我们**没有实测**
  过其中任何一条，真实可用性、风控反应、响应形状都未经本项目验证。

## 接口表（网站侧，host 均为 `fanqienovel.com`）

通用要求：登录 Cookie（含 `sessionid` 与 `passport_csrf_token`）；
写接口另带 CSRF 头——fanqie-web-reader 用 `x-secsdk-csrf-token`，
mcp-server-fanqie 用 `x-tt-passport-csrf-token`，值都取 Cookie 里的
`passport_csrf_token`。哪个头名当前有效、是否两个都认，未实测。
另需 `Origin: https://fanqienovel.com` 与浏览器 UA（两项目一致）。

| 能力 | 方法与路径 | 关键参数 | 读写 |
|---|---|---|---|
| 加入书架 | POST `/reading/bookapi/bookshelf/add/v:version/?aid=1967&iid=0&version_code=57700&update_version_code=57700` | JSON `{identify_data:[{book_id, book_type:0, asterisked:false, modify_time:<ms>}], add_book_source:0}` | 写 |
| 移出书架 | POST `/reading/bookapi/bookshelf/delete/v:version/` | JSON `{identify_data:[{book_id, book_type:0, remove_type:1, modify_time:<ms>}]}`（该项目此条未带 aid/version query，与 add 不一致，疑似可省，未实测） | 写 |
| 分组移动 | POST `/reading/bookapi/bookshelf/update/v:version/?aid=1967&iid=0&version_code=57700` | JSON `{book_data:[{book_id, book_type:0, modify_time:<ms>, group_id?, group_name?}]}`；group_name 可新建分组 | 写 |
| 进度上报 | POST `/api/reader/book/update_progress` | query `book_id, item_id, read_progress=<章序号>, index=<章序号>, read_timestamp=<秒>, genre_type=1` | 写 |
| 书架批量详情 | POST `/api/bookshelf/multidetail` | JSON `{books:[{book_id, item_id}]}`，响应 `data.detail_list[]`；mcp 项目每批 20 本 | 只读 |
| 阅读进度列表 | GET `/api/reader/book/progress` | 无参，响应 `data[]`（book_id/item_id/index/read_timestamp） | 只读 |
| 书架列表（网站侧） | GET `/reading/bookapi/bookshelf/info/v:version/?aid=1967&iid=0&version_code=57700&update_version_code=57700` | 响应 `data.book_shelf_info[]`（含 group_id/group_name/add_shelf_time） | 只读 |
| 划线书籍列表 | GET `/reading/reader/bookmark/personal_list/?aid=1967&iid=0&version_code=74132&offset=&limit=` | 响应 `data.personal_bookmark_data[]` + underline/bookmark/notes 计数 | 只读 |
| 划线列表 | GET `/reading/reader/bookmark/list/?aid=1967&iid=0&version_code=74132&book_id=&limit=&offset=&next_id=0` | `next_id=0` 不能省（省了只回子集）；`bookmark_form_type=2` 为划线，正文在 `para_content`；笔记/想法正文该项目未支持 | 只读 |
| 用户信息 | GET `/api/user/info/v2` | 响应含 name/avatar/gender/id | 只读 |
| 扫码登录（取码） | GET `/passport/web/get_qrcode/` | `aid=2503`（1967 会报无权限，两项目一致）、`next=https://fanqienovel.com/` 等 passport 参数；响应 `data.token` + `data.qrcode`（base64 PNG）；`captcha` 非空表示上游加人机校验 | 登录 |
| 扫码登录（轮询） | GET `/passport/web/check_qrconnect/` | `token` + 同组 passport 参数；确认后跟随 `redirect_url` 跳转链收集 fanqienovel.com 域 Cookie，以出现 `sessionid` 为登录成功判据 | 登录 |

注：`v:version` 是字面路径段（与热搜 `rank_list/v:version/` 同类），
不是占位符。

## 与现有账号域的关系

现有账号域（`docs/API.md` 账号采集节）是 **App RPC 只读白名单**：
`POST /api/v1/account/fanqie/library|history`，Cookie 只走请求体，
上游是 `api5-normal-sinfonlineb.fqnovel.com` 的 9 个固定只读 RPC
（shelf_list/shelf_info/tabs/folder_*/progress_*/topping/history），
不接受调用方 URL，`--no-account-routes` 可整体关闭。

网站侧接口族与它的差异：

- **能力**：现有域纯只读；网站侧多了书架增删/分组、进度上报三类
  写操作，以及划线/书签、用户信息、扫码登录这些现有域没有的只读/
  登录能力。书架列表、进度列表、批量详情与现有域功能重叠。
- **Cookie 来源**：现有域吃 App/网站 session Cookie（校验
  `sessionid`/`sessionid_ss`/`sid_tt` 非空，2026-12-13 实测网站
  session 可用）；网站侧写接口还要求 `passport_csrf_token` 在
  Cookie 里并回填 CSRF 头，App 抓的 Cookie 未必带这个字段。
  扫码登录产出的正是网站 Cookie 天然带齐的形态。
- **传输**：现有域走固定 origin、无重定向的专用传输；扫码登录
  必须跟随跳转链并收集 Set-Cookie，是另一套传输语义，不能塞进
  现有白名单模型。

## 风险与决策点

1. **改账号状态**：书架增删/分组/进度上报会真实修改用户账号。
   误操作（客户端 bug、重试、并发）直接作用在用户书架上，
   且没有撤销接口证据。进度上报还会污染官方阅读进度。
2. **鉴权模型**：本服务 token 无 scope——任何持有 token 的调用方
   都能调全部接口。写接口上线后，token 泄露的代价从「读数据」
   变成「改账号」。是否需要单独开关（类似 `--no-account-routes`
   但默认关闭、显式开启）、是否需要写接口专用 token，未定。
3. **凭据保管**：现有域 Cookie 只在单次请求体内、不落盘。扫码
   登录若实现，服务端要保管登录态 Cookie（落盘即长期凭据，
   涉及加密、权限、备份、吊销）；若不保管、只把 Cookie 交回
   调用方，则每次写操作仍由调用方带 Cookie，与现有域一致，
   但扫码流程的中间状态（token、pending Cookie）仍需服务端暂存。
4. **风控**：网站侧写接口的频率/行为风控未知；两下游项目都做了
   串行限速（mcp 项目账号请求间隔 ≥500ms）。批量书架操作尤其
   敏感。触发验证码/账号异常的代价由用户账号承担。
5. **审计**：写操作应有审计日志（谁、何时、改了哪本书），但
   日志不能记录 Cookie/CSRF 值；现有 access log 只记路径，
   不够用。
6. **证据强度**：全部来自第三方项目静态代码，我们未实测。
   实现前至少要逐条真实验证（只读先行；写接口验证本身就会
   改账号，需单独批准并选可恢复的操作，如加一本再移出）。

## 若决定做，建议的切分（仅供决策参考）

- 先只读：划线/书签列表、用户信息（与现有域同为只读白名单
  模型，风险最低，补的是现有域没有的能力）。
- 再议写：书架增删/分组、进度上报，默认关闭、显式开启，
  单独审批与实测。
- 扫码登录最后：涉及凭据保管模型，先定保管还是交回调用方。

以上切分不是承诺；做不做、做到哪一档，由 Maicy 决策。
