//! `GET /api/v1/series/batch` 路由契约（独立维护新增，上游冻结基线没有）。
//!
//! `batch` 是保留段：不能被 `match_series` 当成 series_id 落到单条详情；
//! 同时普通 `series/{id}` 与其子路由不受影响。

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
fn series_batch_is_its_own_route() {
    let matched = match_rest_path("/api/v1/series/batch", &pairs(&[("series_ids", "111,222")]))
        .expect("series/batch must match");
    assert_eq!(matched.api, "series_batch");
    assert_eq!(matched.params.get_str("series_ids"), "111,222");
    // batch 不得被注入为 series_id。
    assert_eq!(matched.params.get_str("series_id"), "");
}

#[test]
fn series_detail_and_subroutes_are_unaffected() {
    let detail = match_rest_path("/api/v1/series/7690406030894713881", &pairs(&[]))
        .expect("series detail must match");
    assert_eq!(detail.api, "video_detail");
    assert_eq!(detail.params.get_str("series_id"), "7690406030894713881");

    let comments = match_rest_path("/api/v1/series/7690406030894713881/comments", &pairs(&[]))
        .expect("series comments must match");
    assert_eq!(comments.api, "playlet_comments");
}

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};

/// 上游 body 配方（2026-12-13 真实验证 code=0）：POST multi_video_detail，
/// body 是 `series_id` 逗号字符串 + 同单条的 `biz_param`；响应每项只有
/// 列表级 `video_data`。mock 钉住路径、方法与 body 形状，防配方回退。
#[tokio::test]
async fn series_batch_posts_comma_series_id_to_multi_detail() {
    let upstream = MockUpstream::start(|_| {
        MockReply::json(json!({
            "code": 0,
            "data": {
                "111": {"video_data": {"series_id": "111"}},
                "222": {"video_data": {"series_id": "222"}},
            },
        }))
    })
    .await;
    let dir = TempDir::new("series-batch");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let resp = dispatch(
        &server,
        &Request {
            method: "GET".to_string(),
            path: "/api/v1/series/batch".to_string(),
            query: "series_ids=111,222".to_string(),
            body: Vec::new(),
            headers: Vec::new(),
        },
    )
    .await;
    assert_eq!(resp.status, 200);
    let bytes = resp.into_bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["code"], json!(0));
    assert!(value["data"]["111"]["video_data"].is_object());
    assert!(value["data"]["222"]["video_data"].is_object());

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 1, "exactly one upstream call");
    let req = &requests[0];
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/novel/player/multi_video_detail/v1/");
    let body: Value = serde_json::from_slice(&req.body).expect("upstream body json");
    assert_eq!(body["series_id"], json!("111,222"));
    assert!(body.get("series_ids").is_none());
    assert_eq!(body["biz_param"]["video_id_type"], json!(1));
    assert_eq!(body["biz_param"]["source"], json!(5));
    assert!(body["biz_param"].get("video_platform").is_none());
    upstream.shutdown();
}
