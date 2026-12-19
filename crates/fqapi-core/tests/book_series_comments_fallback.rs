//! 书评/剧评回退契约（2026-12-19 实测）：comment/list 110001 时
//! 回退 ugc novel_comment/book，data.comment[] 透传，offset 分页。
mod common;
use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};

fn request(path: &str, query: &str) -> Request {
    Request {
        method: "GET".into(),
        path: path.into(),
        query: query.into(),
        body: Vec::new(),
        headers: Vec::new(),
    }
}

async fn fallback_case(path: &str, id: &str) {
    let upstream = MockUpstream::start(|req| {
        if req.path.contains("novel_comment/book") {
            MockReply::json(json!({"code":0,"data":{"comment":[{"comment_id":"7","text":"x"}],"comment_cnt":3,"has_more":false,"next_offset":5}}))
        } else {
            MockReply::json(json!({"Code":110001,"Message":"未知异常"}))
        }
    }).await;
    let dir = TempDir::new("book-series-fallback");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let resp = dispatch(&server, &request(path, "count=5&offset=0")).await;
    assert_eq!(resp.status, 200);
    let value: Value =
        serde_json::from_slice(&resp.into_bytes().await.expect("body")).expect("json");
    assert_eq!(value["code"], json!(0));
    assert_eq!(value["data"]["comment"][0]["comment_id"], json!("7"));
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].method, "GET");
    assert_eq!(requests[1].path, "/reading/ugc/novel_comment/book/v/");
    assert!(
        requests[1].query.contains(&format!("book_id={id}")),
        "{}",
        requests[1].query
    );
    assert!(requests[1].query.contains("count=5"));
    assert!(requests[1].query.contains("offset=0"));
    upstream.shutdown();
}

#[tokio::test]
async fn book_reviews_falls_back_on_110001() {
    fallback_case(
        "/api/v1/books/7432893789598911512/reviews",
        "7432893789598911512",
    )
    .await;
}

#[tokio::test]
async fn series_comments_falls_back_on_110001() {
    fallback_case(
        "/api/v1/series/7690406030894713881/comments",
        "7690406030894713881",
    )
    .await;
}
