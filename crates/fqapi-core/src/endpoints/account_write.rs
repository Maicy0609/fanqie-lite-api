//! Account writes (opt-in, default off) and cookie-personalized
//! recommendation. Shelf add/delete/update and progress sync were
//! live-verified against a real account on 2026-12-19 and restored;
//! comment add still has no verified enum recipe. The cookie arrives
//! in the POST body, is forwarded once, and is never logged or echoed.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::dispatch::{Request, Response};
use crate::endpoints::Ctx;
use crate::sign::Manager;
use crate::upstream::http::account_transport;

const WEB_ORIGIN: &str = "https://fanqienovel.com";
const APP_ORIGIN: &str = "https://api5-normal-sinfonlineb.fqnovel.com";
const RESPONSE_LIMIT: usize = 8 * 1024 * 1024;
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    ShelfAdd,
    ShelfDelete,
    ShelfUpdate,
    ProgressUpdate,
    CommentAdd,
    Recommend,
    RecommendChannels,
    RecommendSeriesFeed,
}

impl Action {
    pub fn from_path(path: &str) -> Option<Self> {
        Some(match path {
            "/api/v1/account/fanqie/shelf/add" => Self::ShelfAdd,
            "/api/v1/account/fanqie/shelf/delete" => Self::ShelfDelete,
            "/api/v1/account/fanqie/shelf/update" => Self::ShelfUpdate,
            "/api/v1/account/fanqie/progress/update" => Self::ProgressUpdate,
            "/api/v1/account/fanqie/comments/add" => Self::CommentAdd,
            "/api/v1/account/fanqie/recommend" => Self::Recommend,
            "/api/v1/account/fanqie/recommend/channels" => Self::RecommendChannels,
            "/api/v1/account/fanqie/recommend/series-feed" => Self::RecommendSeriesFeed,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Self::ShelfAdd => "shelf_add",
            Self::ShelfDelete => "shelf_delete",
            Self::ShelfUpdate => "shelf_update",
            Self::ProgressUpdate => "progress_update",
            Self::CommentAdd => "comment_add",
            Self::Recommend => "recommend",
            Self::RecommendChannels => "recommend_channels",
            Self::RecommendSeriesFeed => "recommend_series_feed",
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct AccountWriteRequest {
    cookie: String,
    book_id: Option<String>,
    item_id: Option<String>,
    index: Option<u64>,
    read_progress: Option<u64>,
    genre_type: Option<u64>,
    group_id: Option<String>,
    group_name: Option<String>,
    text: Option<String>,
    group_type: Option<i64>,
    data_type: Option<i64>,
    commit_source: Option<i64>,
    comment_type: Option<i64>,
    tab_type: Option<u32>,
    tab_index: Option<u32>,
    offset: Option<u32>,
    cell_id: Option<String>,
    para_index: Option<u64>,
    para_content: Option<String>,
}

fn response(status: u16, payload: Value) -> Response {
    let mut r = Response::json(status, &payload);
    r.headers.push(("cache-control".into(), "no-store".into()));
    r
}
fn failure(status: u16, message: &str) -> Response {
    response(status, json!({"success": false, "error": message}))
}

fn numeric(value: Option<&str>) -> Option<i64> {
    let v = value?;
    if v.is_empty() || v.len() > 19 || !v.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    v.parse::<i64>().ok().filter(|id| *id > 0)
}

fn cookie_field<'a>(cookie: &'a str, name: &str) -> Option<&'a str> {
    cookie.split(';').find_map(|part| {
        let (k, v) = part.trim().split_once('=')?;
        (k == name && !v.is_empty()).then_some(v)
    })
}

fn valid_cookie(cookie: &str) -> bool {
    !cookie.is_empty()
        && cookie.len() <= 12 * 1024
        && cookie.bytes().all(|b| (0x20..=0x7e).contains(&b))
        && ["sessionid", "sessionid_ss", "sid_tt"]
            .iter()
            .any(|n| cookie_field(cookie, n).is_some())
}

struct UpstreamCall {
    method: &'static str,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
}

fn web_headers(cookie: &str, csrf: &str, json_body: bool) -> Vec<(String, String)> {
    let mut h = vec![
        ("Cookie".into(), cookie.to_owned()),
        ("User-Agent".into(), BROWSER_UA.into()),
        ("Origin".into(), WEB_ORIGIN.into()),
        (
            "Referer".into(),
            format!("{WEB_ORIGIN}/bookshelf?enter_from=menu"),
        ),
        // Live-verified 2026-12-19: only x-tt-passport-csrf-token works;
        // x-secsdk-csrf-token (alone or alongside) gets HTTP 403.
        ("x-tt-passport-csrf-token".into(), csrf.to_owned()),
    ];
    if json_body {
        h.push(("Content-Type".into(), "application/json".into()));
    }
    h
}

/// Builds the fixed upstream call for one action. No caller URL/path/header
/// is accepted; every recipe is pinned here.
#[allow(clippy::result_large_err)] // Response is the dispatch error type
fn build_call(
    action: Action,
    input: &AccountWriteRequest,
    web_origin: &str,
    app_origin: &str,
    now_ms: i64,
    device: Option<(&str, &str)>,
) -> Result<UpstreamCall, Response> {
    let cookie = input.cookie.trim();
    // Website writes need the CSRF token from the cookie; without it the
    // recipe is known-incomplete, so refuse locally instead of sending a
    // request the evidence says will fail (and might trip risk controls).
    let csrf = |required: bool| -> Result<&str, Response> {
        match cookie_field(cookie, "passport_csrf_token") {
            // The token is copied into a header verbatim; only accept the
            // shape a real passport token has (printable ASCII, no
            // whitespace/control bytes, bounded length).
            Some(v) if v.len() <= 512 && v.bytes().all(|b| (0x21..=0x7e).contains(&b)) => Ok(v),
            Some(_) => Err(failure(400, "passport_csrf_token 格式无效")),
            None if required => Err(failure(
                400,
                "cookie 缺少 passport_csrf_token，网站侧写接口无法构造 CSRF 头",
            )),
            None => Ok(""),
        }
    };
    let book_id =
        || numeric(input.book_id.as_deref()).ok_or_else(|| failure(400, "book_id 必须是数字 id"));
    match action {
        Action::ShelfAdd | Action::ShelfDelete => {
            let id = book_id()?;
            let (path, payload) = if action == Action::ShelfAdd {
                (
                    "/reading/bookapi/bookshelf/add/v:version/?aid=1967&iid=0&version_code=57700&update_version_code=57700",
                    json!({"identify_data":[{"book_id":id.to_string(),"book_type":0,"asterisked":false,"modify_time":now_ms}],"add_book_source":0}),
                )
            } else {
                (
                    "/reading/bookapi/bookshelf/delete/v:version/?aid=1967&iid=0&version_code=57700&update_version_code=57700",
                    json!({"identify_data":[{"book_id":id.to_string(),"book_type":0,"remove_type":1,"modify_time":now_ms}]}),
                )
            };
            Ok(UpstreamCall {
                method: "POST",
                url: format!("{web_origin}{path}"),
                headers: web_headers(cookie, csrf(true)?, true),
                body: Some(serde_json::to_vec(&payload).unwrap_or_default()),
            })
        }
        Action::ShelfUpdate => {
            let id = book_id()?;
            let group_id = match input.group_id.as_deref() {
                Some(g) => {
                    Some(numeric(Some(g)).ok_or_else(|| failure(400, "group_id 必须是数字 id"))?)
                }
                None => None,
            };
            let group_name = input
                .group_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            // Live-verified 2026-12-19: group_id alone returns code=0 but
            // the book lands ungrouped; group_name is what actually moves
            // it (group_id+group_name also works). Require the name.
            let Some(group_name) = group_name else {
                return Err(failure(
                    400,
                    "group_name 必填（实测只带 group_id 返回 code=0 但落入未分组）",
                ));
            };
            if group_name.chars().count() > 32 {
                return Err(failure(400, "group_name 过长"));
            }
            let mut entry = json!({"book_id":id.to_string(),"book_type":0,"modify_time":now_ms});
            if let Some(g) = group_id {
                entry["group_id"] = json!(g.to_string());
            }
            entry["group_name"] = json!(group_name);
            Ok(UpstreamCall {
                method: "POST",
                url: format!("{web_origin}/reading/bookapi/bookshelf/update/v:version/?aid=1967&iid=0&version_code=57700"),
                headers: web_headers(cookie, csrf(true)?, true),
                body: Some(serde_json::to_vec(&json!({"book_data":[entry]})).unwrap_or_default()),
            })
        }
        Action::ProgressUpdate => {
            let id = book_id()?;
            let item = numeric(input.item_id.as_deref())
                .ok_or_else(|| failure(400, "item_id 必须是数字 id"))?;
            let index = input
                .index
                .ok_or_else(|| failure(400, "缺少 index（章序号）"))?;
            if index > 10_000 {
                return Err(failure(400, "index 超出允许范围"));
            }
            // Measured 2026-12-19: progress rows carry read_progress as its
            // own integer (not the chapter index) and genre_type per book
            // (observed 0). Callers syncing from a progress row should pass
            // both through; defaults keep the downstream recipe shape.
            let read_progress = input.read_progress.unwrap_or(index);
            if read_progress > 100_000 {
                return Err(failure(400, "read_progress 超出允许范围"));
            }
            let genre_type = input.genre_type.unwrap_or(1);
            if genre_type > 10 {
                return Err(failure(400, "genre_type 超出允许范围"));
            }
            let url = format!(
                "{web_origin}/api/reader/book/update_progress?book_id={id}&item_id={item}\
                 &read_progress={read_progress}&index={index}&read_timestamp={}&genre_type={genre_type}",
                now_ms / 1000
            );
            Ok(UpstreamCall {
                method: "POST",
                url,
                headers: web_headers(cookie, csrf(true)?, false),
                body: None,
            })
        }
        Action::CommentAdd => {
            // Paragraph comment tuple (group_type=15, data_type=1,
            // comment_type=0, commit_source=2) from MoYiC6/fanqie-desktop
            // comment_add (complete implementation, 2026-12-17), cited as
            // recipe source; implementation written independently.
            // Non-paragraph shapes still require explicit tuple.
            let id = book_id()?;
            let text = input
                .text
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| failure(400, "缺少 text"))?;
            if text.chars().count() > 500 {
                return Err(failure(400, "text 过长"));
            }
            let is_para = input.para_index.is_some();
            let group_type = input
                .group_type
                .or(if is_para { Some(15) } else { None })
                .ok_or_else(|| failure(400, "缺少 group_type（非段评形状须调用方显式给）"))?;
            let data_type = input
                .data_type
                .or(if is_para { Some(1) } else { None })
                .ok_or_else(|| failure(400, "缺少 data_type（非段评形状须调用方显式给）"))?;
            let commit_source = input
                .commit_source
                .or(if is_para { Some(2) } else { None })
                .ok_or_else(|| failure(400, "缺少 commit_source（非段评形状须调用方显式给）"))?;
            let comment_type = input.comment_type.unwrap_or(0);
            // Official enum magnitudes in our evidence: group_type 1/15,
            // data_type 1, comment_type 0..=2, commit_source 12/13 and
            // 1500 (danmaku) as the largest known. 10_000 leaves an order
            // of magnitude of headroom over 1500 while still rejecting
            // absurd values locally instead of forwarding them.
            if ![group_type, data_type, commit_source, comment_type]
                .iter()
                .all(|v| (0..=10_000).contains(v))
            {
                return Err(failure(400, "评论枚举超出允许范围"));
            }
            let group_id = match input.item_id.as_deref() {
                Some(v) => numeric(Some(v)).ok_or_else(|| failure(400, "item_id 必须是数字 id"))?,
                None => id,
            };
            let business_param = if let Some(para) = input.para_index {
                if para > 100_000 {
                    return Err(failure(400, "para_index 超出允许范围"));
                }
                let content = input
                    .para_content
                    .as_deref()
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .ok_or_else(|| failure(400, "段评形状缺少 para_content（段落原文）"))?;
                if content.chars().count() > 2000 {
                    return Err(failure(400, "para_content 过长"));
                }
                let utf16_len = content.encode_utf16().count();
                json!({"book_id": id.to_string(), "item_version": "0", "para_content": content,
                    "pos_v1": {"start_para_index": para, "end_para_index": para,
                    "start_word_pos": 0, "end_word_pos": utf16_len,
                    "start_media_index": 0, "end_media_index": 0}})
            } else {
                json!({"book_id": id.to_string()})
            };
            let payload = json!({
                "business_param": business_param,
                "comment_type": comment_type,
                "commit_source": commit_source,
                "data_type": data_type,
                "group_id": group_id.to_string(),
                "group_type": group_type,
                "text": text,
            });
            let body = serde_json::to_vec(&payload).unwrap_or_default();
            let (device_id, install_id) = device.unwrap_or(("0", "0"));
            // Query bag mirrors MoYiC6/fanqie-desktop build_query +
            // compliance_status=0 (recipe source cited above); the earlier
            // minimal 73932 bag reached upstream but returned 103001.
            let query = format!(
                "iid={install_id}&device_id={device_id}&ac=wifi&channel=43536163a\
                 &aid=1967&app_name=novelapp&version_code=70132&version_name=7.0.1.32\
                 &device_platform=android&os=android&ssmix=a&os_version=10\
                 &device_type=P30&device_brand=realme&update_version_code=70132\
                 &manifest_version_code=70132&pv_player=70132&compliance_status=0"
            );
            let mut headers = Manager::new().generate_headers(&query, Some(&body));
            headers.push(("Cookie".into(), cookie.to_owned()));
            headers.push(("User-Agent".into(), "com.dragon.read".into()));
            headers.push((
                "Content-Type".into(),
                "application/json; charset=utf-8".into(),
            ));
            Ok(UpstreamCall {
                method: "POST",
                url: format!("{app_origin}/novel/commentapi/comment/add/v1/?{query}"),
                headers,
                body: Some(body),
            })
        }
        Action::Recommend => {
            // Read-only. Parameters mirror the existing homepage handler
            // exactly (reading724 bag + homepage fields); the only added
            // variable is the account Cookie header. No invented fields,
            // no out-of-range tab/offset values.
            let tab_type = input.tab_type.unwrap_or(2);
            let tab_index = input.tab_index.unwrap_or(0);
            let offset = input.offset.unwrap_or(0);
            if !matches!(tab_type, 2 | 5 | 8 | 9 | 11 | 16 | 24) || tab_index > 16 || offset > 1000
            {
                return Err(failure(400, "推荐参数超出官方客户端正常范围"));
            }
            let (device_id, install_id) = device.unwrap_or(("0", "0"));
            let mut p =
                crate::endpoints::Params::from_pairs(crate::endpoints::base::reading724_params());
            p.set("device_id", device_id);
            p.set("iid", install_id);
            for (k, v) in [
                ("last_search_query_from_rec", "false"),
                ("ClickedContent", ""),
                ("client_template", "0"),
                ("screen_width_px", "1281"),
                ("classic_tab_style", "v3"),
                ("first_use_category_select", "false"),
                ("last_session_video_tab_type", "0"),
                ("current_name", ""),
                ("disable_digg_stat", "false"),
                ("ecom_refresh_type", "0"),
                ("pad_column_cover", "0"),
                ("last_tab_type", "0"),
                ("req_rank_category_id", "0"),
                ("video_tab_cold_start", "0"),
                ("video_type_preferences_str", "[]"),
                ("auth_aweme", "false"),
                ("cold_start_is_double_gd", "false"),
                ("page_entry_time", "0"),
                ("cold_start_session", "1"),
                ("lore_tab_style", "v5"),
                ("device_level", "3"),
                ("unlimited_short_series_change_type", "0"),
                ("book_id", "0"),
                ("ecom_impression_start_time", "0"),
                ("enable_search_box_collapse", "false"),
                ("landing_bottom_tab_type", "0"),
                ("bottom_tab_type", "0"),
                ("top_tab_extra", ""),
                ("migration_top_tab_enable", "false"),
                ("auth_backward", "true"),
                ("pad_column_detail", "0"),
                ("after_genre_preference_popup", "0"),
                ("client_req_type", "1"),
                ("req_rank_algo", "101"),
                ("unlimited_short_series_next_offset", "0"),
                ("normal_session_cnt_in_day", "6"),
                ("cold_start_session_cnt_in_day", "2"),
                ("sys_mini_window", "1"),
                ("app_mini_window", "0"),
                ("har_status", "0"),
                ("cold_start_session_cnt_in_life", "2"),
                ("charging", "0"),
                ("normal_session_cnt_in_life", "6"),
                ("is_power_save_mode", "0"),
                ("app_dark_mode", "0"),
                ("screen_brightness", "36"),
                ("battery_pct", "10"),
                ("down_speed", "51430"),
                ("sys_dark_mode", "0"),
                ("font_scale", "100"),
                ("network_type", "4"),
                ("current_volume", "0"),
            ] {
                p.set(k, v);
            }
            p.set("tab_type", tab_type.to_string());
            p.set("tab_index", tab_index.to_string());
            p.set("last_tab_index", tab_index.to_string());
            p.set("offset", offset.to_string());
            let query = p.encoded();
            // Same signing and UA as the homepage handler's DeviceSigned
            // call (Manager headers over the query, com.dragon.read UA);
            // the Cookie header is the only added variable.
            let mut headers = vec![
                (
                    "User-Agent".into(),
                    crate::endpoints::base::UA_DRAGON.into(),
                ),
                ("Cookie".into(), cookie.to_owned()),
            ];
            headers.extend(Manager::new().generate_headers(&query, None));
            Ok(UpstreamCall {
                method: "GET",
                url: format!("{app_origin}/reading/bookapi/bookmall/tab/v?{query}"),
                headers,
                body: None,
            })
        }
        Action::RecommendChannels => {
            // Read-only. Mirrors the channel_tabs handler exactly; the
            // Cookie header is the only added variable. Measured
            // 2026-12-19: channels cross-condition Jaccard 0.026.
            let tab_type = input.tab_type.unwrap_or(16);
            if !matches!(tab_type, 2 | 5 | 8 | 9 | 11 | 16 | 24) {
                return Err(failure(400, "推荐参数超出官方客户端正常范围"));
            }
            let (device_id, install_id) = device.unwrap_or(("0", "0"));
            let mut p =
                crate::endpoints::Params::from_pairs(crate::endpoints::base::reading724_params());
            p.set("device_id", device_id);
            p.set("iid", install_id);
            for (k, v) in [
                ("last_tab_type", "-1"),
                ("client_template", "0"),
                ("bottom_tab_type", "7"),
                ("landing_bottom_tab_type", "0"),
                ("client_req_type", "3"),
                ("app_mode", "0"),
                ("classic_tab_style", "v3"),
                ("lore_tab_style", "v5"),
                ("migration_top_tab_enable", "false"),
                ("auth_aweme", "false"),
                ("auth_backward", "true"),
                ("cold_start_is_double_gd", "false"),
                ("after_genre_preference_popup", "0"),
                ("first_use_category_select", "false"),
                ("current_name", ""),
                ("book_id", "0"),
                ("last_tab_index", "0"),
                ("enable_search_box_collapse", "false"),
                ("top_tab_extra", ""),
            ] {
                p.set(k, v);
            }
            p.set("tab_type", tab_type.to_string());
            Ok(signed_get(
                app_origin,
                "/reading/bookapi/bookmall/tab/v",
                &p,
                cookie,
            ))
        }
        Action::RecommendSeriesFeed => {
            // Read-only. Mirrors the series_feed handler's parameter bag;
            // cell_id comes from a homepage/channels cell. Measured
            // 2026-12-19: same-cell cross-condition Jaccard 0.067.
            let cell_id = numeric(input.cell_id.as_deref())
                .ok_or_else(|| failure(400, "cell_id 必须是数字 id"))?;
            let tab_type = input.tab_type.unwrap_or(16);
            let offset = input.offset.unwrap_or(0);
            if !matches!(tab_type, 2 | 5 | 8 | 9 | 11 | 16 | 24) || offset > 1000 {
                return Err(failure(400, "推荐参数超出官方客户端正常范围"));
            }
            let (device_id, install_id) = device.unwrap_or(("0", "0"));
            let mut p =
                crate::endpoints::Params::from_pairs(crate::endpoints::base::reading724_params());
            p.set("device_id", device_id);
            p.set("iid", install_id);
            p.set("cell_id", cell_id.to_string());
            for (k, v) in [
                ("last_search_query_from_rec", "false"),
                ("ClickedContent", ""),
                ("client_template", "2"),
                ("last_tab_index", "0"),
                ("screen_width_px", "1281"),
                ("classic_tab_style", "v3"),
                ("first_use_category_select", "false"),
                ("last_session_video_tab_type", "0"),
                ("current_name", ""),
                ("disable_digg_stat", "false"),
                ("ecom_refresh_type", "0"),
                ("pad_column_cover", "0"),
                ("last_tab_type", "0"),
                ("req_rank_category_id", "0"),
                ("video_tab_cold_start", "0"),
                ("video_type_preferences_str", "[]"),
                ("auth_aweme", "false"),
                ("cold_start_is_double_gd", "false"),
                ("page_entry_time", "0"),
                ("cold_start_session", "1"),
                ("tab_index", "0"),
                ("lore_tab_style", "v5"),
                ("device_level", "3"),
                ("unlimited_short_series_change_type", "0"),
                ("unlimited_selector_change_type", "2"),
                ("book_id", "0"),
                ("ecom_impression_start_time", "0"),
                ("enable_search_box_collapse", "false"),
                ("landing_bottom_tab_type", "0"),
                ("bottom_tab_type", "0"),
                ("top_tab_extra", ""),
                ("migration_top_tab_enable", "false"),
                ("auth_backward", "true"),
                ("pad_column_detail", "0"),
                ("after_genre_preference_popup", "0"),
                ("client_req_type", "2"),
                ("req_rank_algo", "101"),
                ("unlimited_short_series_next_offset", "0"),
                ("normal_session_cnt_in_day", "6"),
                ("cold_start_session_cnt_in_day", "2"),
                ("sys_mini_window", "1"),
                ("app_mini_window", "0"),
                ("har_status", "0"),
                ("cold_start_session_cnt_in_life", "2"),
                ("charging", "0"),
                ("normal_session_cnt_in_life", "6"),
                ("is_power_save_mode", "0"),
                ("app_dark_mode", "0"),
                ("screen_brightness", "36"),
                ("battery_pct", "10"),
                ("down_speed", "51430"),
                ("sys_dark_mode", "0"),
                ("font_scale", "100"),
                ("network_type", "4"),
                ("current_volume", "0"),
            ] {
                p.set(k, v);
            }
            p.set("tab_type", tab_type.to_string());
            p.set("offset", offset.to_string());
            Ok(signed_get(
                app_origin,
                "/reading/bookapi/bookmall/cell/change/v",
                &p,
                cookie,
            ))
        }
    }
}

/// Signed read-only GET with the account Cookie as the only added
/// variable over the public handler's parameter bag.
fn signed_get(
    app_origin: &str,
    path: &str,
    params: &crate::endpoints::Params,
    cookie: &str,
) -> UpstreamCall {
    let query = params.encoded();
    let mut headers = vec![
        (
            "User-Agent".into(),
            crate::endpoints::base::UA_DRAGON.into(),
        ),
        ("Cookie".into(), cookie.to_owned()),
    ];
    headers.extend(Manager::new().generate_headers(&query, None));
    UpstreamCall {
        method: "GET",
        url: format!("{app_origin}{path}?{query}"),
        headers,
        body: None,
    }
}

pub async fn handle(ctx: &Ctx, req: &Request, action: Action) -> Response {
    if !ctx.account_write.load(std::sync::atomic::Ordering::SeqCst) {
        return failure(
            403,
            "account write is disabled (start with --account-write)",
        );
    }
    if req.method != "POST" {
        let mut r = failure(405, "请使用 POST");
        r.headers.push(("allow".into(), "POST".into()));
        return r;
    }
    if req.body.len() > crate::dispatch::ACCOUNT_REQUEST_BODY_LIMIT || !req.query.is_empty() {
        return failure(400, "账号接口参数无效或过长");
    }
    let input: AccountWriteRequest = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => return failure(400, "账号接口参数无效"),
    };
    if !valid_cookie(input.cookie.trim()) {
        return failure(400, "未取得有效登录态，请重新在官方页面登录");
    }
    let device = if matches!(
        action,
        Action::CommentAdd
            | Action::Recommend
            | Action::RecommendChannels
            | Action::RecommendSeriesFeed
    ) {
        match ctx.pool.get().await {
            Ok(d) => Some((d.device_id.clone(), d.install_id.clone())),
            Err(_) => return failure(503, "评论所需设备不可用"),
        }
    } else {
        None
    };
    let web_origin = ctx
        .account_origin_override
        .clone()
        .unwrap_or_else(|| WEB_ORIGIN.into());
    let app_origin = ctx
        .account_origin_override
        .clone()
        .unwrap_or_else(|| APP_ORIGIN.into());
    // True serialization + pacing: one account action (writes and the
    // cookie-bearing recommend alike) runs at a time, the guard covering
    // the upstream call below, and consecutive starts must respect the
    // pacing gap so a buggy caller cannot burst against the account.
    static ACCOUNT_GATE: tokio::sync::Mutex<Option<std::time::Instant>> =
        tokio::sync::Mutex::const_new(None);
    let mut gate = ACCOUNT_GATE.lock().await;
    if ctx.account_write_pacing_ms > 0
        && gate.is_some_and(|t| {
            t.elapsed() < std::time::Duration::from_millis(ctx.account_write_pacing_ms)
        })
    {
        return failure(
            429,
            "账号操作限速：串行执行且两次至少间隔 1 秒，禁止批量/高频",
        );
    }
    let now_ms = crate::timeutil::now_secs() * 1000;
    let call = match build_call(
        action,
        &input,
        &web_origin,
        &app_origin,
        now_ms,
        device.as_ref().map(|(a, b)| (a.as_str(), b.as_str())),
    ) {
        Ok(c) => c,
        Err(r) => return r,
    };
    *gate = Some(std::time::Instant::now());
    let client = match account_transport() {
        Ok(c) => c,
        Err(_) => return failure(503, "无法初始化账号连接"),
    };
    let upstream = match call.body {
        Some(body) => {
            client
                .request_body_bounded(call.method, &call.url, &call.headers, body, RESPONSE_LIMIT)
                .await
        }
        None => {
            client
                .request_bounded(call.method, &call.url, &call.headers, RESPONSE_LIMIT)
                .await
        }
    };
    let upstream = match upstream {
        Ok(u) => u,
        Err(_) => {
            return response(
                200,
                json!({"code":0,"action":action.name(),
                       "upstream_status":0,"payload":null,"error":"无法连接番茄上游"}),
            )
        }
    };
    let payload: Value = match serde_json::from_slice(&upstream.body) {
        Ok(v) => v,
        Err(_) => {
            return response(
                200,
                json!({"code":0,"action":action.name(),
                       "upstream_status":upstream.status,"payload":null,
                       "error":"番茄响应不是受支持的 JSON 数据"}),
            )
        }
    };
    let resp = response(
        200,
        json!({"code":0,"action":action.name(),
               "upstream_status":upstream.status,"payload":payload}),
    );
    drop(gate); // serialization covers the whole upstream call
    resp
}
