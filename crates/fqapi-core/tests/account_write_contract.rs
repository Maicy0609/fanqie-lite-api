//! 账号写 + Cookie 个性化推荐契约（独立维护新增，默认关闭）。
//!
//! mock 上游钉住每个写路由的 path/method/body/CSRF 头；开关关时 403
//! 且不发上游请求；参数超界本地 400、绝不透传。测试 cookie 是假值，
//! 与任何真实账号无关。真实写操作从未在本项目执行过。

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const FAKE_COOKIE: &str = "sessionid=fake-session; passport_csrf_token=fake-csrf";
const BOOK: &str = "7052671314246503454";

fn post(path: &str, body: Value) -> Request {
    Request {
        method: "POST".to_string(),
        path: path.to_string(),
        query: String::new(),
        body: serde_json::to_vec(&body).expect("json body"),
        headers: Vec::new(),
    }
}

async fn enabled_server(
    upstream: &MockUpstream,
    dir: &TempDir,
) -> std::sync::Arc<fqapi_core::endpoints::Server> {
    let server = build_server(dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    server.ctx.account_write.store(true, Ordering::Relaxed);
    server
}

fn upstream_calls(upstream: &MockUpstream) -> Vec<common::Recorded> {
    upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect()
}

#[tokio::test]
async fn disabled_by_default_returns_403_without_upstream_call() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-off");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    for path in [
        "/api/v1/account/fanqie/shelf/add",
        "/api/v1/account/fanqie/shelf/delete",
        "/api/v1/account/fanqie/shelf/update",
        "/api/v1/account/fanqie/progress/update",
        "/api/v1/account/fanqie/comments/add",
        "/api/v1/account/fanqie/recommend",
    ] {
        let resp = dispatch(
            &server,
            &post(path, json!({"cookie": FAKE_COOKIE, "book_id": BOOK})),
        )
        .await;
        assert_eq!(resp.status, 403, "{path} must be 403 when disabled");
    }
    assert!(upstream_calls(&upstream).is_empty(), "no upstream call");
    upstream.shutdown();
}

#[tokio::test]
async fn shelf_add_delete_update_pin_website_recipe_and_csrf() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-shelf");
    let server = enabled_server(&upstream, &dir).await;

    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/shelf/delete",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "group_id": "7", "group_name": "dl"}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);

    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].method, "POST");
    assert_eq!(calls[0].path, "/reading/bookapi/bookshelf/add/v:version/");
    assert!(calls[0].query.contains("aid=1967"));
    assert_eq!(
        calls[0].header("x-tt-passport-csrf-token"),
        Some("fake-csrf"),
        "CSRF from cookie passport_csrf_token"
    );
    let body: Value = serde_json::from_slice(&calls[0].body).expect("json");
    assert_eq!(body["identify_data"][0]["book_id"], json!(BOOK));
    assert_eq!(body["identify_data"][0]["book_type"], json!(0));
    assert_eq!(body["add_book_source"], json!(0));
    assert!(body["identify_data"][0]["modify_time"].as_i64().unwrap() > 0);

    assert_eq!(
        calls[1].path,
        "/reading/bookapi/bookshelf/delete/v:version/"
    );
    // Live-verified 2026-12-19: delete without aid/version query is
    // PARAM_INVALID (100103); with the add-style query it succeeds.
    assert!(calls[1].query.contains("aid=1967"));
    let body: Value = serde_json::from_slice(&calls[1].body).expect("json");
    assert_eq!(body["identify_data"][0]["remove_type"], json!(1));

    assert_eq!(
        calls[2].path,
        "/reading/bookapi/bookshelf/update/v:version/"
    );
    let body: Value = serde_json::from_slice(&calls[2].body).expect("json");
    assert_eq!(body["book_data"][0]["group_id"], json!("7"));
    assert_eq!(body["book_data"][0]["group_name"], json!("dl"));
    upstream.shutdown();
}

#[tokio::test]
async fn progress_update_generates_timestamp_and_pins_query() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-progress");
    let server = enabled_server(&upstream, &dir).await;
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/progress/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": "7053115354226098719", "index": 12, "read_progress": 6422, "genre_type": 0}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].path, "/api/reader/book/update_progress");
    assert!(calls[0].query.contains(&format!("book_id={BOOK}")));
    assert!(calls[0].query.contains("index=12"));
    assert!(calls[0].query.contains("read_progress=6422"));
    assert!(calls[0].query.contains("genre_type=0"));
    assert!(calls[0].query.contains("read_timestamp="));
    assert!(calls[0].body.is_empty(), "progress recipe has no body");
    upstream.shutdown();
}

#[tokio::test]
async fn comment_add_requires_explicit_tuple_and_forwards_cookie() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-comment");
    let server = enabled_server(&upstream, &dir).await;
    // Missing tuple: local 400, no upstream call (no guessed defaults).
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "hi"}),
        ),
    )
    .await;
    assert_eq!(resp.status, 400);
    assert!(upstream_calls(&upstream).is_empty());

    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "hi",
                   "group_type": 1, "data_type": 1, "commit_source": 12}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].path, "/novel/commentapi/comment/add/v1/");
    assert_eq!(calls[0].header("cookie"), Some(FAKE_COOKIE));
    let body: Value = serde_json::from_slice(&calls[0].body).expect("json");
    assert_eq!(body["group_id"], json!(BOOK));
    assert_eq!(body["group_type"], json!(1));
    assert_eq!(body["commit_source"], json!(12));
    assert_eq!(body["text"], json!("hi"));
    upstream.shutdown();
}

#[tokio::test]
async fn recommend_mirrors_homepage_params_plus_cookie_only() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": []}))).await;
    let dir = TempDir::new("account-write-recommend");
    let server = enabled_server(&upstream, &dir).await;
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/recommend",
            json!({"cookie": FAKE_COOKIE}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, "GET");
    assert_eq!(calls[0].path, "/reading/bookapi/bookmall/tab/v");
    assert_eq!(calls[0].header("cookie"), Some(FAKE_COOKIE));
    // Signed exactly like the homepage handler: Argus/Ladon present and
    // the com.dragon.read UA; Cookie is the only added variable.
    assert!(calls[0].header("x-argus").is_some_and(|v| !v.is_empty()));
    assert!(calls[0].header("x-ladon").is_some_and(|v| !v.is_empty()));
    assert_eq!(calls[0].header("user-agent"), Some("com.dragon.read"));
    for needle in [
        "tab_type=2",
        "version_code=72432",
        "need_personal_recommend=1",
        "aid=1967",
    ] {
        assert!(
            calls[0].query.contains(needle),
            "query must contain {needle}"
        );
    }
    upstream.shutdown();
}

#[tokio::test]
async fn recommend_channels_and_series_feed_mirror_handlers_plus_cookie() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": []}))).await;
    let dir = TempDir::new("account-write-recommend-surfaces");
    let server = enabled_server(&upstream, &dir).await;
    for (path, body) in [
        (
            "/api/v1/account/fanqie/recommend/channels",
            json!({"cookie": FAKE_COOKIE}),
        ),
        (
            "/api/v1/account/fanqie/recommend/series-feed",
            json!({"cookie": FAKE_COOKIE, "cell_id": "123456789"}),
        ),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 200, "{path}");
    }
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].method, "GET");
    assert_eq!(calls[0].path, "/reading/bookapi/bookmall/tab/v");
    assert_eq!(calls[0].header("cookie"), Some(FAKE_COOKIE));
    assert!(calls[0].header("x-argus").is_some_and(|v| !v.is_empty()));
    for needle in ["tab_type=16", "bottom_tab_type=7", "client_req_type=3"] {
        assert!(calls[0].query.contains(needle), "channels query {needle}");
    }
    assert_eq!(calls[1].method, "GET");
    assert_eq!(calls[1].path, "/reading/bookapi/bookmall/cell/change/v");
    assert_eq!(calls[1].header("cookie"), Some(FAKE_COOKIE));
    for needle in ["cell_id=123456789", "tab_type=16", "client_template=2"] {
        assert!(
            calls[1].query.contains(needle),
            "series-feed query {needle}"
        );
    }
    upstream.shutdown();
}

#[tokio::test]
async fn validation_rejects_out_of_range_before_upstream() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-400");
    let server = enabled_server(&upstream, &dir).await;
    let cases = [
        // cookie without session field
        (
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": "passport_csrf_token=x", "book_id": BOOK}),
        ),
        // website write without CSRF in cookie: local refusal
        (
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": "sessionid=fake", "book_id": BOOK}),
        ),
        // non-numeric / absurd book_id
        (
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": FAKE_COOKIE, "book_id": "12ab"}),
        ),
        (
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": FAKE_COOKIE, "book_id": "99999999999999999999"}),
        ),
        // shelf update without group
        (
            "/api/v1/account/fanqie/shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        ),
        // shelf update with group_id only: live-verified ineffective
        // (code=0 but lands ungrouped), refused locally
        (
            "/api/v1/account/fanqie/shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "group_id": "7"}),
        ),
        // series-feed recommend without cell_id / bad tab
        (
            "/api/v1/account/fanqie/recommend/series-feed",
            json!({"cookie": FAKE_COOKIE}),
        ),
        (
            "/api/v1/account/fanqie/recommend/channels",
            json!({"cookie": FAKE_COOKIE, "tab_type": 777}),
        ),
        // progress index out of bounds
        (
            "/api/v1/account/fanqie/progress/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": "1", "index": 999999}),
        ),
        // comment text too long
        (
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "x".repeat(501),
                   "group_type": 1, "data_type": 1, "commit_source": 12}),
        ),
        // comment enum tuple above the bounded range (known max 1500)
        (
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "hi",
                   "group_type": 1, "data_type": 1, "commit_source": 10001}),
        ),
        // comment_type is bounded too, not forwarded unchecked
        (
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "hi",
                   "group_type": 1, "data_type": 1, "commit_source": 12,
                   "comment_type": 999999}),
        ),
        (
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "hi",
                   "group_type": 1, "data_type": 1, "commit_source": 12,
                   "comment_type": -1}),
        ),
        // CSRF token with whitespace/control shape is refused locally
        (
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": "sessionid=fake; passport_csrf_token=bad\u{20}value",
                   "book_id": BOOK}),
        ),
        // recommend tab out of official range
        (
            "/api/v1/account/fanqie/recommend",
            json!({"cookie": FAKE_COOKIE, "tab_type": 777}),
        ),
        (
            "/api/v1/account/fanqie/recommend",
            json!({"cookie": FAKE_COOKIE, "offset": 999999}),
        ),
    ];
    for (path, body) in cases {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 400, "{path} must reject out-of-range input");
    }
    // Non-empty query is rejected (account-domain convention).
    let mut req = post(
        "/api/v1/account/fanqie/shelf/add",
        json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
    );
    req.query = "x=1".to_string();
    assert_eq!(dispatch(&server, &req).await.status, 400);
    // GET on a write route is 405.
    let mut req = post(
        "/api/v1/account/fanqie/shelf/add",
        json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
    );
    req.method = "GET".to_string();
    assert_eq!(dispatch(&server, &req).await.status, 405);
    assert!(
        upstream_calls(&upstream).is_empty(),
        "invalid input must never reach upstream"
    );
    upstream.shutdown();
}
