//! Machine-readable service and plugin-protocol contract.
//!
//! Stage 1 of the plugin plan deliberately stops at the contract: this module
//! publishes what the server speaks and pins the signed-route mapping, but it
//! does not load or execute plugins. See `docs/PLUGIN-PROTOCOL.md`.

use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::http::AppState;

pub const PROTOCOL_VERSION: &str = "2.0";
pub const MANIFEST_VERSION: u32 = 2;

pub const CAPABILITIES: &[&str] = &[
    "home",
    "discover",
    "search",
    "categories",
    "rankings",
    "detail",
    "chapters",
    "content",
    "bookReviews",
    "chapterReviews",
    "commentReplies",
    "audio",
    "drama",
    "motion_comic",
    "comic",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignedRoute {
    pub upstream_path: &'static str,
    pub local_template: &'static str,
    pub required_query: &'static [&'static str],
    pub preserve_query: bool,
}

/// Upstream reading-API paths a future plugin host may ask the core to sign,
/// and the local route each one maps to. This table is the contract; changing
/// a row is a protocol change and must update `docs/PLUGIN-PROTOCOL.md`.
pub const SIGNED_ROUTES: &[SignedRoute] = &[
    SignedRoute {
        upstream_path: "/reading/bookapi/new_category/front/v",
        local_template: "/api/v1/category",
        required_query: &[],
        preserve_query: true,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/search/tab/v",
        local_template: "/api/v1/search",
        required_query: &[],
        preserve_query: true,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/homepage/v",
        local_template: "/api/v1/recommend/homepage",
        required_query: &[],
        preserve_query: true,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/rank/v",
        local_template: "/api/v1/rank/{rank_id}",
        required_query: &["rank_id"],
        preserve_query: true,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/detail/v",
        local_template: "/api/v1/books/{book_id}/detail",
        required_query: &["book_id"],
        preserve_query: false,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/directory/all_items/v",
        local_template: "/api/v1/books/{book_id}/directory",
        required_query: &["book_id"],
        preserve_query: false,
    },
    SignedRoute {
        upstream_path: "/reading/reader/full/v",
        local_template: "/api/v1/chapters/{item_id}",
        required_query: &["item_id"],
        preserve_query: false,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/comments/v",
        local_template: "/api/v1/books/{book_id}/comments",
        required_query: &["book_id"],
        preserve_query: true,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/reviews/v",
        local_template: "/api/v1/books/{book_id}/reviews",
        required_query: &["book_id"],
        preserve_query: true,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/chapter_reviews/v",
        local_template: "/api/v1/chapters/{item_id}/reviews",
        required_query: &["item_id"],
        preserve_query: true,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/comment_replies/v",
        local_template: "/api/v1/comments/{comment_id}/replies",
        required_query: &["comment_id"],
        preserve_query: true,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/audio/v",
        local_template: "/api/v1/audio/books/{book_id}/chapters/{item_id}",
        required_query: &["book_id", "item_id"],
        preserve_query: false,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/video/v",
        local_template: "/api/v1/videos/{item_id}",
        required_query: &["item_id"],
        preserve_query: true,
    },
    SignedRoute {
        upstream_path: "/reading/bookapi/manga/v",
        local_template: "/api/v1/manga/{item_id}",
        required_query: &["item_id"],
        preserve_query: true,
    },
];

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key && !v.is_empty()).then_some(v)
    })
}

fn is_safe_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Maps one upstream signed-request URL to the local route that serves it.
///
/// Only the exact paths in [`SIGNED_ROUTES`] are accepted. Required ids are
/// taken from the query and must be safe path segments; anything else is an
/// error rather than a best-effort rewrite, because a future plugin must not
/// be able to smuggle an arbitrary local path through this mapping.
pub fn map_signed_route(upstream_url: &str) -> Result<String, String> {
    let (path, query) = match upstream_url.split_once('?') {
        Some((path, query)) => (path, query),
        None => (upstream_url, ""),
    };
    // Exact path match only: a URL that merely ends with an allowed path, or
    // uses another scheme, is not an upstream signed request.
    let path = path
        .strip_prefix("https://")
        .and_then(|rest| rest.split_once('/').map(|(_, tail)| tail))
        .map(|tail| format!("/{tail}"))
        .ok_or_else(|| format!("unsupported signed route: {upstream_url}"))?;
    let route = SIGNED_ROUTES
        .iter()
        .find(|route| path == route.upstream_path)
        .ok_or_else(|| format!("unsupported signed route: {upstream_url}"))?;
    if query.bytes().any(|b| b <= b' ' || b == 0x7f || b == b'#') {
        return Err("invalid query".to_string());
    }
    for key in route.required_query {
        if query
            .split('&')
            .filter(|pair| pair.split('=').next() == Some(key))
            .count()
            > 1
        {
            return Err(format!("duplicate {key}"));
        }
    }

    let mut local = route.local_template.to_string();
    for key in route.required_query {
        let value = query_param(query, key)
            .filter(|value| is_safe_segment(value))
            .ok_or_else(|| format!("missing or invalid {key}"))?;
        local = local.replace(&format!("{{{key}}}"), value);
    }
    if route.upstream_path == "/reading/bookapi/audio/v" {
        let tone_id = query_param(query, "tone_id")
            .filter(|value| is_safe_segment(value))
            .unwrap_or("0");
        return Ok(format!("{local}?tone_id={tone_id}"));
    }
    if route.preserve_query && !query.is_empty() {
        // Rebuild rather than splice: internal keys (anything `_`-prefixed,
        // e.g. `_pinned_device`) must never be settable by a plugin.
        let kept: Vec<&str> = query
            .split('&')
            .filter(|pair| !pair.is_empty() && !pair.starts_with('_'))
            .collect();
        if kept.is_empty() {
            Ok(local)
        } else {
            Ok(format!("{local}?{}", kept.join("&")))
        }
    } else {
        Ok(local)
    }
}

pub async fn handler(State(state): State<AppState>) -> Response {
    let signed_routes: Vec<_> = SIGNED_ROUTES
        .iter()
        .map(|route| {
            serde_json::json!({
                "upstreamPath": route.upstream_path,
                "localTemplate": route.local_template,
                "requiredQuery": route.required_query,
                "preserveQuery": route.preserve_query,
            })
        })
        .collect();
    let body = serde_json::json!({
        "service": "fanqie-api-collection",
        "version": env!("CARGO_PKG_VERSION"),
        "protocolVersion": PROTOCOL_VERSION,
        "manifestVersion": MANIFEST_VERSION,
        "pluginRuntime": false,
        "capabilities": CAPABILITIES,
        "signedRoutes": signed_routes,
        "auth": {
            "bearer": true,
            "anonymousRead": state.anonymous_read,
            "accountRoutes": state.account_routes,
            "pluginCapability": "planned",
        },
        "envelope": {
            "ok": "boolean",
            "data": "any|null",
            "error": "null|{code,message,retryable}",
        },
    });
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        body.to_string(),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_route_table_has_fourteen_unique_rows() {
        assert_eq!(SIGNED_ROUTES.len(), 14);
        let mut paths: Vec<_> = SIGNED_ROUTES.iter().map(|r| r.upstream_path).collect();
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), 14);
    }

    #[test]
    fn maps_query_preserving_routes() {
        assert_eq!(
            map_signed_route("https://api5-normal-sinfonlineb.fqnovel.com/reading/bookapi/search/tab/v?query=x&offset=0").unwrap(),
            "/api/v1/search?query=x&offset=0"
        );
        assert_eq!(
            map_signed_route(
                "https://host/reading/bookapi/rank/v?rank_id=7098235271900037133&algo_type=101"
            )
            .unwrap(),
            "/api/v1/rank/7098235271900037133?rank_id=7098235271900037133&algo_type=101"
        );
    }

    #[test]
    fn maps_id_routes_without_leaking_query() {
        assert_eq!(
            map_signed_route("https://host/reading/bookapi/detail/v?book_id=123&secret=1").unwrap(),
            "/api/v1/books/123/detail"
        );
        assert_eq!(
            map_signed_route("https://host/reading/bookapi/audio/v?book_id=1&item_id=2&tone_id=4")
                .unwrap(),
            "/api/v1/audio/books/1/chapters/2?tone_id=4"
        );
        assert_eq!(
            map_signed_route("https://host/reading/bookapi/audio/v?book_id=1&item_id=2").unwrap(),
            "/api/v1/audio/books/1/chapters/2?tone_id=0"
        );
    }

    #[test]
    fn rejects_unknown_routes_and_unsafe_ids() {
        assert!(map_signed_route("https://host/reading/bookapi/unknown/v").is_err());
        assert!(map_signed_route("https://host/reading/bookapi/detail/v").is_err());
        assert!(
            map_signed_route("https://host/reading/bookapi/detail/v?book_id=../admin").is_err()
        );
        assert!(map_signed_route("https://host/reading/bookapi/detail/v?book_id=a%2Fb").is_err());
        assert!(map_signed_route(
            "https://evil.example/anything/reading/bookapi/search/tab/v?query=x"
        )
        .is_err());
        assert!(map_signed_route("file:///reading/bookapi/search/tab/v?query=x").is_err());
        assert!(
            map_signed_route("https://host/reading/bookapi/search/tab/v?query=x&_pinned_device=1")
                .unwrap()
                == "/api/v1/search?query=x"
        );
        assert!(map_signed_route("https://host/reading/bookapi/search/tab/v?query=a b").is_err());
        assert!(
            map_signed_route("https://host/reading/bookapi/rank/v?rank_id=1&rank_id=2").is_err()
        );
    }
}
