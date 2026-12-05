//! Pins the gzip bytes that V5 playback signing consumes.
//!
//! `sign/v5.rs` documents that `compressed_body` "must be the exact
//! gzip-compressed bytes that the HTTP client sends", and `video.rs` builds
//! three such bodies with `flate2::write::GzEncoder` at the default level. The
//! deflate implementation is therefore part of the signature input: miniz_oxide
//! and zlib both produce valid gzip, but not the same bytes.
//!
//! What a failure here means:
//!
//! * a pinned digest changed - the signature input changed with it, so a request
//!   shape upstream used to accept may now be rejected;
//! * `x-ss-stub` stopped matching the MD5 of the body - signing no longer
//!   consumes exactly the bytes it is documented to consume.
//!
//! The signature itself is deliberately **not** pinned: `sign_playback_v5` mixes
//! in a per-process nonce and the current time, so its output changes on every
//! call. `x-ss-stub` is the deterministic half of the contract.
//!
//! The bodies below mirror `video.rs::v5_playback_body` and
//! `video.rs::anonymous_playback_body` with fixed values. If `serde_json`'s
//! `preserve_order` feature is ever enabled or disabled, key order changes and
//! these digests change too - which is a real drift and is why the pin exists.

use std::io::Write;

use fqapi_core::sign::v5::{sign_playback_v5, V5Identity};
use md5::Md5;
use sha2::Sha256;

const BASE: &str =
    "https://api5-normal-sinfonlinea.fqnovel.com/novel/player/multi_video_model/player/v1";
const VIDEO_ID: &str = "7399999999999999999";

/// `video.rs::v5_playback_body`, with a fixed video id.
fn identified_body() -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "biz_param": {
            "detail_page_version": 0,
            "device_level": 1,
            "disable_digg_stat": false,
            "disable_video_relate_book": false,
            "need_all_video_definition": true,
            "need_mp4_align": false,
            "use_os_player": false,
            "use_server_dns": false,
            "video_platform": 1024,
        },
        "mixed_video_id_map": {
            "1004": [VIDEO_ID],
        },
        "dr_scene": "player",
    }))
    .expect("marshal identified playback body")
}

/// `video.rs::anonymous_playback_body`, with a fixed video id.
fn anonymous_body() -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "biz_param": {
            "detail_page_version": 0,
            "device_level": 1,
            "disable_digg_stat": false,
            "disable_video_relate_book": false,
            "need_all_video_definition": true,
            "need_mp4_align": false,
            "use_os_player": false,
            "use_server_dns": false,
            "video_platform": 1024,
        },
        "dr_scene": "player",
        "mixed_video_id_map": {
            "1004": [VIDEO_ID],
        },
        "video_id": VIDEO_ID,
        "content_type": 1,
    }))
    .expect("marshal anonymous playback body")
}

/// The exact call the production body builders make.
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).expect("write gzip body");
    encoder.finish().expect("finish gzip body")
}

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(<Sha256 as sha2::Digest>::digest(data))
}

fn md5_hex_upper(data: &[u8]) -> String {
    hex::encode_upper(<Md5 as md5::Digest>::digest(data))
}

#[test]
fn the_gzip_of_the_identified_playback_body_is_pinned() {
    let compressed = gzip(&identified_body());
    assert_eq!(
        compressed.len(),
        207usize,
        "identified body gzip length changed: the V5 signature input changed with it"
    );
    assert_eq!(
        sha256_hex(&compressed),
        "ac546675d84ca53932baaa82786f62bc02c45d4bafea01113429652f7c349101",
        "identified body gzip bytes changed: the V5 signature input changed with it"
    );
}

#[test]
fn the_gzip_of_the_anonymous_playback_body_is_pinned() {
    let compressed = gzip(&anonymous_body());
    assert_eq!(
        compressed.len(),
        223usize,
        "anonymous body gzip length changed: the V5 signature input changed with it"
    );
    assert_eq!(
        sha256_hex(&compressed),
        "c291a929e3af5e69a0261bad67f9d3805a2031f0aedce481924d4787676e39a4",
        "anonymous body gzip bytes changed: the V5 signature input changed with it"
    );
}

#[test]
fn signing_consumes_exactly_the_compressed_bytes() {
    let compressed = gzip(&identified_body());
    let identity = V5Identity {
        device_id: "7000000000000000001",
        install_id: "7100000000000000001",
        cdid: "7200000000000000001",
    };
    let signed = sign_playback_v5(BASE, &compressed, &identity).expect("sign playback body");

    let stub = signed
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("x-ss-stub"))
        .map(|(_, value)| value.as_str())
        .expect("a body request carries x-ss-stub");
    assert_eq!(
        stub,
        md5_hex_upper(&compressed),
        "x-ss-stub is no longer the MD5 of the compressed body"
    );

    let encoding = signed
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-encoding"))
        .map(|(_, value)| value.as_str());
    assert_eq!(encoding, Some("gzip"), "a body request must declare gzip");
}

#[test]
fn the_two_bodies_stay_different() {
    // A guard against the fixtures collapsing into one shape: the anonymous
    // door carries `video_id` and `content_type`, the identified one does not,
    // and signing them with the same bytes would be a real bug.
    assert_ne!(identified_body(), anonymous_body());
    assert_ne!(gzip(&identified_body()), gzip(&anonymous_body()));
}
