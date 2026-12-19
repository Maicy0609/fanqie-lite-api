//! A hand-written `/metrics` endpoint.
//!
//! Prometheus text exposition, no client library: the project keeps its
//! dependency list short on purpose and this is a few dozen lines. The format is
//! the standard one, so a scraper parses it without any crate on our side.
//!
//! Deliberately **not** here: upstream error classes (`DeviceFailed` /
//! `Transient` / `EmptyPlaybackBody` / `Other`; transport `TooLarge` maps to
//! `Other`). `endpoints/base.rs` flattens `ClientError` into
//! `ApiError::Internal` at the boundary, so by the time the server sees a
//! response the class is gone; counting it would mean changing the core/server
//! error contract. The status-code counters already show the error volume.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::http::AppState;

/// How long a cache-size probe is reused. Walking `src/` is cheap but not free,
/// and a scrape interval is usually far shorter than the cache changes.
const CACHE_PROBE_TTL: Duration = Duration::from_secs(30);

/// Counters filled by the access-log middleware. CORS preflights handled by
/// outer layers do not reach it.
pub struct Metrics {
    by_status: Mutex<BTreeMap<u16, u64>>,
    count: AtomicU64,
    sum_micros: AtomicU64,
    max_micros: AtomicU64,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    pub fn new() -> Self {
        Metrics {
            by_status: Mutex::new(BTreeMap::new()),
            count: AtomicU64::new(0),
            sum_micros: AtomicU64::new(0),
            max_micros: AtomicU64::new(0),
        }
    }

    /// Records one response that reached the access-log middleware, including
    /// token-layer rejections. Duration includes queueing, body reads,
    /// dispatch and response construction, but not streamed body transfer or
    /// outer gzip/CORS handling.
    pub fn record(&self, status: u16, micros: u64) {
        {
            let mut map = self
                .by_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *map.entry(status).or_insert(0) += 1;
        }
        self.count.fetch_add(1, Ordering::Relaxed);
        self.sum_micros.fetch_add(micros, Ordering::Relaxed);
        self.max_micros.fetch_max(micros, Ordering::Relaxed);
    }

    fn snapshot(&self) -> (BTreeMap<u16, u64>, u64, u64, u64) {
        let by_status = self
            .by_status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        (
            by_status,
            self.count.load(Ordering::Relaxed),
            self.sum_micros.load(Ordering::Relaxed),
            self.max_micros.load(Ordering::Relaxed),
        )
    }
}

/// Escapes a label value for the text format: backslash, quote and newline.
fn escape_label(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct CacheStats {
    pub bytes: u64,
    pub entries: u64,
}

fn cache_probe_slot() -> &'static Mutex<Option<(Instant, CacheStats)>> {
    static SLOT: OnceLock<Mutex<Option<(Instant, CacheStats)>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// Top-level regular files in the media cache directory, re-walked at most
/// once per [`CACHE_PROBE_TTL`]. Sidecars, partials, markers and unrelated
/// files are included. The probe slot is process-global and not keyed by
/// directory, so a reinitialised core can briefly report the previous
/// directory's stats.
///
/// Returns `None` when no media cache directory is available.
pub fn cache_stats() -> Option<CacheStats> {
    let dir = fqapi_core::runtime::media_cache_dir()?;
    let slot = cache_probe_slot();
    let mut guard = slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, stats)) = guard.as_ref() {
        if at.elapsed() < CACHE_PROBE_TTL {
            return Some(*stats);
        }
    }
    let mut stats = CacheStats::default();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            stats.entries += 1;
            stats.bytes += meta.len();
        }
    }
    *guard = Some((Instant::now(), stats));
    Some(stats)
}

/// Renders the exposition body. Split out so it can be tested without a server.
pub fn render(
    metrics: &Metrics,
    devices: Option<u64>,
    cache: Option<CacheStats>,
    doors: &[fqapi_core::upstream::DoorStatus],
) -> String {
    let (by_status, count, sum_micros, max_micros) = metrics.snapshot();
    let mut out = String::new();

    out.push_str("# HELP fqapi_build_info Build information.\n");
    out.push_str("# TYPE fqapi_build_info gauge\n");
    out.push_str(&format!(
        "fqapi_build_info{{version=\"{}\"}} 1\n",
        escape_label(env!("CARGO_PKG_VERSION"))
    ));

    out.push_str("# HELP fqapi_requests_total Responses served, by status code.\n");
    out.push_str("# TYPE fqapi_requests_total counter\n");
    for (status, seen) in &by_status {
        out.push_str(&format!(
            "fqapi_requests_total{{status=\"{status}\"}} {seen}\n"
        ));
    }

    out.push_str("# HELP fqapi_request_duration_seconds Request duration in seconds.\n");
    out.push_str("# TYPE fqapi_request_duration_seconds summary\n");
    out.push_str(&format!("fqapi_request_duration_seconds_count {count}\n"));
    out.push_str(&format!(
        "fqapi_request_duration_seconds_sum {:.6}\n",
        sum_micros as f64 / 1_000_000.0
    ));
    out.push_str(&format!(
        "fqapi_request_duration_seconds_max {:.6}\n",
        max_micros as f64 / 1_000_000.0
    ));

    if let Some(devices) = devices {
        out.push_str(
            "# HELP fqapi_devices Device pool entries, including entries without a secret key.\n",
        );
        out.push_str("# TYPE fqapi_devices gauge\n");
        out.push_str(&format!("fqapi_devices {devices}\n"));
    }

    if let Some(cache) = cache {
        out.push_str("# HELP fqapi_cache_bytes Bytes in top-level regular files in the media cache directory.\n");
        out.push_str("# TYPE fqapi_cache_bytes gauge\n");
        out.push_str(&format!("fqapi_cache_bytes {}\n", cache.bytes));
        out.push_str(
            "# HELP fqapi_cache_entries Top-level regular files in the media cache directory.\n",
        );
        out.push_str("# TYPE fqapi_cache_entries gauge\n");
        out.push_str(&format!("fqapi_cache_entries {}\n", cache.entries));
    }

    if !doors.is_empty() {
        out.push_str(
            "# HELP fqapi_playback_door_blocked 1 while a door is parked by a cooldown.\n",
        );
        out.push_str("# TYPE fqapi_playback_door_blocked gauge\n");
        for door in doors {
            out.push_str(&format!(
                "fqapi_playback_door_blocked{{door=\"{}\",host=\"{}\"}} {}\n",
                escape_label(&door.door),
                escape_label(door.host),
                u8::from(door.blocked)
            ));
        }
        out.push_str(
            "# HELP fqapi_playback_door_empty 1 when a door's last answer was an empty body.\n",
        );
        out.push_str("# TYPE fqapi_playback_door_empty gauge\n");
        for door in doors {
            out.push_str(&format!(
                "fqapi_playback_door_empty{{door=\"{}\",host=\"{}\"}} {}\n",
                escape_label(&door.door),
                escape_label(door.host),
                u8::from(door.empty)
            ));
        }
        out.push_str(
            "# HELP fqapi_playback_door_last_success_age_seconds Seconds since a door last \
             succeeded, -1 when it never has.\n",
        );
        out.push_str("# TYPE fqapi_playback_door_last_success_age_seconds gauge\n");
        for door in doors {
            let age = match door.last_success_age_ms {
                Some(ms) => format!("{:.3}", ms as f64 / 1000.0),
                None => "-1".to_string(),
            };
            out.push_str(&format!(
                "fqapi_playback_door_last_success_age_seconds{{door=\"{}\",host=\"{}\"}} {age}\n",
                escape_label(&door.door),
                escape_label(door.host)
            ));
        }
    }

    out
}

pub async fn handler(State(state): State<AppState>) -> Response {
    let devices = crate::health::device_report(&state)
        .await
        .map(|(count, _)| count);
    let doors = fqapi_core::upstream::door_snapshot();
    let body = render(&state.metrics, devices, cache_stats(), &doors);
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_responses_per_status_and_totals_the_duration() {
        let metrics = Metrics::new();
        metrics.record(200, 1_000);
        metrics.record(200, 3_000);
        metrics.record(401, 500);

        let (by_status, count, sum, max) = metrics.snapshot();
        assert_eq!(by_status.get(&200), Some(&2));
        assert_eq!(by_status.get(&401), Some(&1));
        assert_eq!(count, 3);
        assert_eq!(sum, 4_500);
        assert_eq!(max, 3_000);
    }

    #[test]
    fn the_body_carries_the_expected_series() {
        let metrics = Metrics::new();
        metrics.record(200, 1_500_000);
        let body = render(
            &metrics,
            Some(5),
            Some(CacheStats {
                bytes: 1024,
                entries: 2,
            }),
            &[fqapi_core::upstream::DoorStatus {
                door: "V5Player".to_string(),
                host: "https://example.test",
                blocked: true,
                empty: false,
                last_success_age_ms: Some(2_500),
            }],
        );

        assert!(body.contains("fqapi_build_info{version=\""));
        assert!(body.contains("fqapi_requests_total{status=\"200\"} 1"));
        assert!(body.contains("fqapi_request_duration_seconds_sum 1.500000"));
        assert!(body.contains("fqapi_request_duration_seconds_max 1.500000"));
        assert!(body.contains("fqapi_devices 5\n"));
        assert!(body.contains("fqapi_cache_bytes 1024\n"));
        assert!(body.contains("fqapi_cache_entries 2\n"));
        assert!(body.contains(
            "fqapi_playback_door_blocked{door=\"V5Player\",host=\"https://example.test\"} 1"
        ));
        assert!(body.contains(
            "fqapi_playback_door_last_success_age_seconds{door=\"V5Player\",host=\"https://example.test\"} 2.500"
        ));
        // Every series must be introduced by HELP and TYPE.
        assert_eq!(
            body.matches("# TYPE ").count(),
            body.matches("# HELP ").count()
        );
    }

    #[test]
    fn a_door_that_never_succeeded_reports_minus_one() {
        let metrics = Metrics::new();
        let body = render(
            &metrics,
            None,
            None,
            &[fqapi_core::upstream::DoorStatus {
                door: "VideoModel".to_string(),
                host: "https://example.test",
                blocked: false,
                empty: false,
                last_success_age_ms: None,
            }],
        );
        assert!(body.contains("last_success_age_seconds{door=\"VideoModel\""));
        assert!(body.trim_end().ends_with("-1"));
    }

    #[test]
    fn unknown_devices_and_cache_are_omitted_rather_than_reported_as_zero() {
        let metrics = Metrics::new();
        let body = render(&metrics, None, None, &[]);
        assert!(!body.contains("fqapi_devices"));
        assert!(!body.contains("fqapi_cache_bytes"));
        assert!(!body.contains("fqapi_playback_door_"));
    }

    #[test]
    fn label_values_are_escaped() {
        assert_eq!(escape_label("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
        assert_eq!(
            escape_label("https://api5-normal.example/x"),
            "https://api5-normal.example/x"
        );
    }

    #[test]
    fn an_empty_counter_set_still_renders_a_valid_body() {
        let metrics = Metrics::new();
        let body = render(&metrics, Some(0), Some(CacheStats::default()), &[]);
        assert!(body.contains("fqapi_requests_total counter\n"));
        assert!(body.contains("fqapi_request_duration_seconds_count 0\n"));
        assert!(body.contains("fqapi_devices 0\n"));
    }
}
