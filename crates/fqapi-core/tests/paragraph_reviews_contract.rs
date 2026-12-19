//! 段评正文路由契约（独立维护新增，上游冻结基线没有）。
//!
//! 旧 `paragraphs/{n}/reviews|short-reviews` 仍回 idea 计数 map；
//! 新 `paragraphs/{para_id}/comments` 直查 comment/list 取正文
//! （2026-12-13 真实验证：para 13 total=34 与 idea map 一致）。

use fqapi_core::endpoints::router::match_rest_path;
use fqapi_core::endpoints::Params;

fn pairs(values: &[(&str, &str)]) -> Params {
    Params::from_pairs(
        values
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    )
}

#[test]
fn paragraph_comments_is_its_own_route_and_legacy_reviews_unchanged() {
    let matched = match_rest_path(
        "/api/v1/chapters/7053115354226098719/paragraphs/13/comments",
        &pairs(&[("book_id", "7052671314246503454"), ("item_version", "v1")]),
    )
    .expect("paragraph comments must match");
    assert_eq!(matched.api, "paragraph_reviews");
    assert_eq!(matched.params.get_str("item_id"), "7053115354226098719");
    assert_eq!(matched.params.get_str("para_id"), "13");

    for legacy in ["reviews", "short-reviews"] {
        let old = match_rest_path(
            &format!("/api/v1/chapters/7053115354226098719/paragraphs/13/{legacy}"),
            &pairs(&[]),
        )
        .expect("legacy paragraph reviews must match");
        assert_eq!(old.api, "idea_list");
    }
}

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};

fn request(path: &str, query: &str) -> Request {
    Request {
        method: "GET".to_string(),
        path: path.to_string(),
        query: query.to_string(),
        body: Vec::new(),
        headers: Vec::new(),
    }
}

/// mock 钉住直查配方：POST comment/list/{item_id}/v1，body 四元组
/// (comment_source=2, comment_type=1, group_type=15, server_channel=38)
/// + para_index/item_version/book_id，防配方回退。
#[tokio::test]
async fn paragraph_reviews_posts_direct_recipe() {
    let upstream = MockUpstream::start(|_| {
        MockReply::json(json!({
            "code": 0,
            "data": {"common_list_info": {"total": 1}, "data_list": [{"comment": {"comment_id": "1"}}]},
        }))
    })
    .await;
    let dir = TempDir::new("paragraph-reviews");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let resp = dispatch(
        &server,
        &request(
            "/api/v1/chapters/7053115354226098719/paragraphs/13/comments",
            "book_id=7052671314246503454&item_version=v1",
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let bytes = resp.into_bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["code"], json!(0));

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 1, "exactly one upstream call");
    let req = &requests[0];
    assert_eq!(req.method, "POST");
    assert_eq!(
        req.path,
        "/novel/commentapi/comment/list/7053115354226098719/v1"
    );
    let body: Value = serde_json::from_slice(&req.body).expect("upstream body json");
    assert_eq!(body["group_id"], json!("7053115354226098719"));
    assert_eq!(body["group_type"], json!(15));
    assert_eq!(body["comment_source"], json!(2));
    assert_eq!(body["comment_type"], json!(1));
    assert_eq!(body["server_channel"], json!(38));
    assert_eq!(body["business_param"]["para_index"], json!(13));
    assert_eq!(body["business_param"]["item_version"], json!("v1"));
    assert_eq!(
        body["business_param"]["book_id"],
        json!("7052671314246503454")
    );
    assert_eq!(body["business_param"]["need_count"], json!(true));
    upstream.shutdown();
}

#[tokio::test]
async fn paragraph_reviews_requires_book_id_and_item_version() {
    let dir = TempDir::new("paragraph-reviews-400");
    let server = build_server(&dir, None, &[], &[], &pool_json(5)).await;
    for query in ["", "book_id=1", "item_version=v1"] {
        let resp = dispatch(
            &server,
            &request(
                "/api/v1/chapters/7053115354226098719/paragraphs/13/comments",
                query,
            ),
        )
        .await;
        assert_eq!(resp.status, 400, "query {query:?} must be 400");
    }
    let resp = dispatch(
        &server,
        &request(
            "/api/v1/chapters/7053115354226098719/paragraphs/abc/comments",
            "book_id=1&item_version=v1",
        ),
    )
    .await;
    assert_eq!(resp.status, 400);
}

/// comment/list 回 110001 错误信封时自动回退 ugc idea comment_list，
/// offset/sort/count 透传，响应 data.comments[] 透传。
#[tokio::test]
async fn paragraph_reviews_falls_back_to_ugc_on_110001() {
    let upstream = MockUpstream::start(|req| {
        if req.path.contains("idea/comment_list") {
            MockReply::json(json!({
                "code": 0,
                "data": {"comments": [{"comment_id": "9", "comment_pos": {"para_index": 13}}]},
            }))
        } else {
            MockReply::json(json!({
                "BaseResp": {"StatusCode": 110001, "StatusMessage": "unknown error"},
                "Code": 110001, "Message": "未知异常",
            }))
        }
    })
    .await;
    let dir = TempDir::new("paragraph-reviews-fallback");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let resp = dispatch(
        &server,
        &request(
            "/api/v1/chapters/7053115354226098719/paragraphs/13/comments",
            "book_id=7052671314246503454&item_version=v1&count=5&offset=10&sort=2",
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let value: Value =
        serde_json::from_slice(&resp.into_bytes().await.expect("body")).expect("json");
    assert_eq!(value["code"], json!(0));
    assert_eq!(value["data"]["comments"][0]["comment_id"], json!("9"));
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].method, "GET");
    assert_eq!(requests[1].path, "/reading/ugc/idea/comment_list/v/");
    for pair in [
        "book_id=7052671314246503454",
        "item_id=7053115354226098719",
        "para_index=13",
        "count=5",
        "offset=10",
        "sort=2",
    ] {
        assert!(
            requests[1].query.contains(pair),
            "query {} missing {pair}",
            requests[1].query
        );
    }
    upstream.shutdown();
}
