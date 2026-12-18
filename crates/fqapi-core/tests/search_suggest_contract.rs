//! `GET /api/v1/search/suggest` 契约（独立维护新增）。
//!
//! 冻结基线只有路由名无 handler；2026-12-13 候选试探命中上游
//! `GET /reading/bookapi/search/suggest/v?q=`（code=0，含
//! query_result/query_result_v2），mock 钉住路径与参数名。

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};

fn request(query: &str) -> Request {
    Request {
        method: "GET".to_string(),
        path: "/api/v1/search/suggest".to_string(),
        query: query.to_string(),
        body: Vec::new(),
        headers: Vec::new(),
    }
}

#[tokio::test]
async fn suggest_gets_upstream_suggest_with_q() {
    let upstream = MockUpstream::start(|_| {
        MockReply::json(json!({
            "code": 0,
            "data": {"query_key": "x", "query_result": ["a"], "query_result_v2": [{"name": "a"}]},
        }))
    })
    .await;
    let dir = TempDir::new("search-suggest");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let resp = dispatch(&server, &request("q=%E4%BF%AE%E4%BB%99")).await;
    assert_eq!(resp.status, 200);
    let bytes = resp.into_bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["code"], json!(0));
    assert!(value["data"]["query_result_v2"].is_array());

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 1, "exactly one upstream call");
    let req = &requests[0];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/reading/bookapi/search/suggest/v");
    assert!(
        req.query.contains("q=%E4%BF%AE%E4%BB%99") || req.query.contains("q=修仙"),
        "upstream query must carry q: {}",
        req.query
    );
    upstream.shutdown();
}

#[tokio::test]
async fn suggest_requires_q() {
    let dir = TempDir::new("search-suggest-400");
    let server = build_server(&dir, None, &[], &[], &pool_json(5)).await;
    let resp = dispatch(&server, &request("")).await;
    assert_eq!(resp.status, 400);
}

#[tokio::test]
async fn suggest_keyword_fallback_and_q_priority() {
    let upstream = MockUpstream::start(|_| {
        MockReply::json(json!({"code": 0, "data": {"query_result": [], "query_result_v2": []}}))
    })
    .await;
    let dir = TempDir::new("search-suggest-alias");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let resp = dispatch(&server, &request("keyword=fallback")).await;
    assert_eq!(resp.status, 200);
    let resp = dispatch(&server, &request("q=primary&keyword=fallback")).await;
    assert_eq!(resp.status, 200);

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[0].query.contains("q=fallback"),
        "{}",
        requests[0].query
    );
    assert!(
        requests[1].query.contains("q=primary"),
        "{}",
        requests[1].query
    );
    upstream.shutdown();
}
