//! `content` endpoint.

use futures::future::BoxFuture;
use serde_json::{json, Map, Value};

use crate::endpoints::base::{dragon_read_headers, Upstream, UpstreamMode, UpstreamRequestSpec};
use crate::endpoints::dhcontent::fetch_novel_reader_content;
use crate::endpoints::full::get_chapters;
use crate::endpoints::{Ctx, Params, Server};
use crate::error::{ApiError, ApiResult};

const CONTENT_FULL_URL: &str = "https://api5-normal-sinfonlinec.fqnovel.com/reading/reader/full/v/";
const CONTENT_BATCH_URL: &str =
    "https://api5-normal-sinfonlinec.fqnovel.com/reading/reader/batch_full/v";
// aid=8662 / 7.4.5.32 profile bag (2026-12-19 live-verified with the
// chapter envelope; the old aid=1967 legacy bag answers empty/110).
const CHAPTER_BAG: &str = "iid={install_id}&device_id={device_id}&ac=wifi&channel=vivo_8662_64&aid=8662&app_name=novelread&version_code=74532&version_name=7.4.5.32&device_platform=android&os=android&ssmix=a&device_type=P30&device_brand=Huawei&language=zh&os_api=30&os_version=12&manifest_version_code=74532&resolution=1280*720&dpi=240&update_version_code=74532&host_abi=armeabi-v7a&cdid={cdid}&openudid={openudid}";

fn build_content_url(item_id: &str, api_type: &str, book_id: &str) -> String {
    if api_type == "full" {
        format!("{CONTENT_FULL_URL}?{CHAPTER_BAG}&item_id={item_id}")
    } else {
        format!(
            "{CONTENT_BATCH_URL}?{CHAPTER_BAG}&item_ids={item_id}&key_register_ts=0&book_id={book_id}&req_type=1"
        )
    }
}

async fn handle_single(
    ctx: &Ctx,
    item_id: &str,
    api_type: &str,
    book_id_hint: &str,
) -> ApiResult<Value> {
    let up = Upstream::new(ctx.up.clone());
    let (raw, dev) = up
        .raw_with_device(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            raw_url: Some(build_content_url(item_id, api_type, book_id_hint)),
            chapter_envelope: true,
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await?;

    // 2026-12-19: reader/full 整面回空 body，parse 在此 500。空 body、
    // 解析失败、非零 code 或正文为空都走替代链（full 需 book_id，
    // 否则图文 DH novel），与段评 ugc 回退同型。
    let payload: Value = match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(_) => return fallback_single(ctx, item_id, book_id_hint).await,
    };
    drop(raw);
    let mut payload = payload;
    let content = payload
        .get("data")
        .and_then(|d| d.get("content"))
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_string();
    let code = payload.get("code").and_then(Value::as_i64).unwrap_or(0);
    if content.is_empty() || code != 0 {
        let book_id = if book_id_hint.is_empty() {
            payload
                .get("data")
                .and_then(|d| d.get("novel_data"))
                .and_then(|n| n.get("book_id"))
                .and_then(|b| b.as_str())
                .unwrap_or("")
                .to_string()
        } else {
            book_id_hint.to_string()
        };
        return match fallback_single(ctx, item_id, &book_id).await {
            Ok(v) => Ok(v),
            Err(_) => Ok(payload),
        };
    }
    let content = content.as_str();

    match crate::crypto::decrypt_upstream(content, &dev.secret_key) {
        Ok(plain) => {
            let text = String::from_utf8_lossy(&plain).into_owned();
            if let Some(data) = payload.get_mut("data").and_then(Value::as_object_mut) {
                data.insert("content".to_string(), Value::String(text));
            }
            Ok(payload)
        }
        Err(err) => {
            let mut book_id = book_id_hint.to_string();
            if book_id.is_empty() {
                book_id = payload
                    .get("data")
                    .and_then(|d| d.get("novel_data"))
                    .and_then(|n| n.get("book_id"))
                    .and_then(|b| b.as_str())
                    .unwrap_or("")
                    .to_string();
            }
            match fallback_single_from_full(ctx, payload, item_id, &book_id).await {
                Ok(v) => Ok(v),
                Err(_) => Err(ApiError::Internal(format!("decrypt content: {err}"))),
            }
        }
    }
}

async fn fallback_single(ctx: &Ctx, item_id: &str, book_id: &str) -> ApiResult<Value> {
    if !book_id.is_empty() {
        let payload = json!({"code": 0, "data": {}});
        if let Ok(v) = fallback_single_from_full(ctx, payload, item_id, book_id).await {
            return Ok(v);
        }
    }
    fetch_novel_reader_content(ctx, item_id).await
}

async fn fallback_single_from_full(
    ctx: &Ctx,
    mut payload: Value,
    item_id: &str,
    book_id: &str,
) -> ApiResult<Value> {
    if book_id.is_empty() {
        return Err(ApiError::Internal(
            "missing book_id for full fallback".to_string(),
        ));
    }
    let full_resp = get_chapters(ctx, book_id, &[item_id.to_string()]).await?;
    let (content, title, ok) = full_item_content(&full_resp, item_id);
    if !ok {
        return Err(ApiError::Internal(
            "full fallback content missing".to_string(),
        ));
    }
    let content = if !title.is_empty() && !content.contains(&title) {
        format!("{title}\n{content}")
    } else {
        content
    };
    if let Some(data) = payload.get_mut("data").and_then(Value::as_object_mut) {
        data.insert("content".to_string(), Value::String(content));
    }
    Ok(payload)
}

/// `fullItemContent`.
pub fn full_item_content(v: &Value, item_id: &str) -> (String, String, bool) {
    let item = match v
        .get("data")
        .and_then(|d| d.get("item_infos"))
        .and_then(|i| i.get(item_id))
    {
        Some(i) => i,
        None => return (String::new(), String::new(), false),
    };
    let content = item
        .get("content")
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_string();
    let title = item
        .get("title")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string();
    let ok = !content.trim().is_empty();
    (content, title, ok)
}

async fn handle_batch(ctx: &Ctx, item_ids: &str, book_id: &str) -> ApiResult<Value> {
    let up = Upstream::new(ctx.up.clone());
    let (raw, dev) = up
        .raw_with_device(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            raw_url: Some(build_content_url(item_ids, "batch", book_id)),
            chapter_envelope: true,
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await?;

    // 2026-12-19: batch_full 整面 code=110。带 book_id 时用 full/mget
    // 多章替代并映射回 batch 形状；无 book_id 透传原错误信封。
    let root: Value = match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(_) => return fallback_batch(ctx, item_ids, book_id).await,
    };
    let mut root = root;
    let code = root.get("code").and_then(Value::as_i64).unwrap_or(0);
    if code != 0 {
        return match fallback_batch(ctx, item_ids, book_id).await {
            Ok(v) => Ok(v),
            Err(_) => Ok(root),
        };
    }
    if !matches!(
        root.get("data").and_then(|d| d.as_object()),
        Some(d) if !d.is_empty()
    ) {
        return Ok(root);
    }
    // 745 信封下多章 batch 上游仍可能回 content="Invalid"（code=0）：
    // 带 book_id 时回退 full/mget 兜底，无 book_id 如实透传。
    let has_invalid = root
        .get("data")
        .and_then(|d| d.as_object())
        .map(|d| {
            d.values().any(|item| {
                matches!(
                    item.get("content").and_then(|c| c.as_str()),
                    Some("") | Some("Invalid") | None
                )
            })
        })
        .unwrap_or(false);
    if has_invalid && !book_id.is_empty() {
        if let Ok(v) = fallback_batch(ctx, item_ids, book_id).await {
            return Ok(v);
        }
    }
    // Take the map out of `root` instead of cloning it: every chapter body was
    // copied once only to replace the original immediately afterwards.
    let data = root
        .as_object_mut()
        .and_then(|root_obj| root_obj.get_mut("data"))
        .and_then(|d| d.as_object_mut())
        .expect("data is a non-empty object, checked above");

    let mut out: Map<String, Value> = Map::new();
    for (id, item) in std::mem::take(data) {
        match item {
            Value::Object(mut m) => {
                let enc = m
                    .get("content")
                    .and_then(|c| c.as_str())
                    .unwrap_or("")
                    .to_string();
                let crypt = m.get("crypt_status").and_then(Value::as_i64).unwrap_or(0);
                if !enc.is_empty() && crypt != 2 && enc != "Invalid" {
                    let plain =
                        crate::crypto::decrypt_upstream(&enc, &dev.secret_key).map_err(|err| {
                            ApiError::Internal(format!("decrypt content for chapter {id}: {err}"))
                        })?;
                    m.insert(
                        "content".to_string(),
                        Value::from(String::from_utf8_lossy(&plain).into_owned()),
                    );
                }
                out.insert(id, Value::Object(m));
            }
            other => {
                out.insert(id, other);
            }
        }
    }
    if let Some(root_obj) = root.as_object_mut() {
        root_obj.insert("data".to_string(), Value::Object(out));
    }
    Ok(root)
}

async fn fallback_batch(ctx: &Ctx, item_ids: &str, book_id: &str) -> ApiResult<Value> {
    if book_id.is_empty() {
        return Err(ApiError::Internal(
            "missing book_id for batch full fallback".to_string(),
        ));
    }
    let ids: Vec<String> = item_ids
        .split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if ids.is_empty() || ids.len() > 3000 {
        return Err(ApiError::BadRequest(
            "item_ids count out of range for batch fallback".to_string(),
        ));
    }
    let full_resp = get_chapters(ctx, book_id, &ids).await?;
    let mut out: Map<String, Value> = Map::new();
    for id in &ids {
        let (content, title, ok) = full_item_content(&full_resp, id);
        if ok {
            out.insert(id.clone(), json!({"title": title, "content": content}));
        }
    }
    if out.is_empty() {
        return Err(ApiError::Internal(
            "batch full fallback content missing".to_string(),
        ));
    }
    Ok(json!({"code": 0, "data": out}))
}

fn handle<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let item_ids = params.get_str("item_ids");
        if item_ids.is_empty() {
            return Err(ApiError::BadRequest(
                "missing item_ids parameter".to_string(),
            ));
        }
        let api_type = crate::endpoints::util::default_val(&params.get_str("api_type"), "full");

        let batch = item_ids.contains(',') || api_type == "batch";
        if batch {
            return handle_batch(ctx, &item_ids, &params.get_str("book_id")).await;
        }
        if api_type == "novel" {
            return fetch_novel_reader_content(ctx, &item_ids).await;
        }
        handle_single(ctx, &item_ids, &api_type, &params.get_str("book_id")).await
    })
}

pub fn register(s: &mut Server) {
    s.add_route("content", handle);
}
