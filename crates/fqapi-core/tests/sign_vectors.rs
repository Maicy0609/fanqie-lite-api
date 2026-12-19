//! Golden-vector regression for the a_bogus and legacy x-gorgon signers.
//!
//! Provenance / strength, stated plainly:
//! - `ab_sm3` and `rc4` are pinned against independent standard vectors
//!   (GM/T 0004-2012 SM3 examples; the classic RC4 Key/Plaintext vector).
//! - The composed a_bogus / x-gorgon outputs are deterministic snapshots
//!   cross-computed with an independent Python transcription of the
//!   algorithm (2026-12-19), not captured from the upstream service. They
//!   pin current wire bytes against accidental drift; they do not prove
//!   upstream acceptance. Note two known divergences from the public
//!   FQ-novel PHP reference (liangsp21/FQ-novel@7ce4a07): the UA RC4 key
//!   here is `[1, 32, 14]` vs PHP `[0, 1, 14]`, and the legacy gorgon
//!   payload here is 16 bytes vs PHP 20. The current bytes are the ones
//!   with live evidence (device registration and directory/fanqie both
//!   succeed), so the snapshots pin them as-is rather than "fixing" them
//!   toward the PHP variant without a live A/B.

use fqapi_core::sign::abogus::{
    ab_generate_rc4_bb_str, ab_result_encrypt, ab_sm3, generate_a_bogus, generate_a_bogus_at, rc4,
};
use fqapi_core::sign::gorgon::{generate_x_gorgon, generate_x_gorgon_at};

const BOOK_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/136.0.0.0 Mobile Safari/537.36";
const WINDOW_ENV: &str = "1536|747|1536|834|0|30|0|0|1536|834|1536|864|1525|747|24|24|Win32";

#[test]
fn ab_sm3_matches_standard_vectors() {
    assert_eq!(
        hex::encode(ab_sm3(b"")),
        "1ab21d8355cfa17f8e61194831e81a8f22bec8c728fefb747ed035eb5082aa2b"
    );
    assert_eq!(
        hex::encode(ab_sm3(b"abc")),
        "66c7f0f462eeedd9d1f2d46bdc10e4e24167c4875cf2f7a2297da02b8f4ba8e0"
    );
    // GM/T 0004-2012 example 2: "abcd" repeated 16 times (64 bytes,
    // exercises the two-block padding path).
    assert_eq!(
        hex::encode(ab_sm3(&b"abcd".repeat(16))),
        "debe9ff92275b8a138604889c18e5a4d6fdb70e5387e5765293dcba39c0c5732"
    );
}

#[test]
fn rc4_matches_classic_vectors() {
    assert_eq!(hex::encode(rc4(b"Plaintext", b"Key")), "bbf316e8d940af0ad3");
    assert_eq!(hex::encode(rc4(b"pedia", b"Wiki")), "1021bf0420");
    assert_eq!(
        hex::encode(rc4(b"Attack at dawn", b"Secret")),
        "45a01f645fc35b383552544b9bf5"
    );
}

#[test]
fn ab_result_encrypt_tables_are_pinned() {
    // s0 is the standard base64 alphabet.
    assert_eq!(ab_result_encrypt(b"hello world", "s0"), "aGVsbG8gd29ybGQ=");
    assert_eq!(ab_result_encrypt(b"hello world", "s3"), "54Xu+4SEQ9tn+4f");
    // s4 has no padding char in-table; short inputs pad from index 64 of
    // the s4 string itself ("="), which the snapshots pin.
    assert_eq!(ab_result_encrypt(&[0x00], "s4"), "DD==");
    assert_eq!(ab_result_encrypt(&[0x00, 0xff], "s4"), "DMS=");
    assert_eq!(ab_result_encrypt(&[0x00, 0xff, 0x10], "s4"), "DMSf");
}

#[test]
fn ab_generate_rc4_bb_str_snapshot() {
    let got = ab_generate_rc4_bb_str(
        "bookId=7069948840148732967",
        BOOK_USER_AGENT,
        WINDOW_ENV,
        "cus",
        [0, 1, 14],
        1_735_689_600_000,
        1_735_689_600_000,
    );
    assert_eq!(got.len(), 110);
    assert_eq!(
        hex::encode(got),
        "699ba44284e75125d3a03c5a37dce03c01905424dc8a44f6dcfa00dbf8a68872514283308893845bfa30d19178a53985cca1b4327950d9c364386684240f01b9f5c6266370693872fa440e80d86068525ef6fdcc251cd986e84c9a55bef28d057c27b168159fa9419bb6634ed9fa"
    );
}

#[test]
fn generate_a_bogus_at_snapshot() {
    let random_part: Vec<u8> = (0u8..12).collect();
    let got = generate_a_bogus_at(
        "bookId=7069948840148732967",
        BOOK_USER_AGENT,
        &random_part,
        1_735_689_600_000,
        1_735_689_600_000,
    );
    assert_eq!(
        got,
        "DDgdDjfhkEWmdfYB54KLfY3q6V13YpJ50trEMD2fXd3WxL39HMYD9exoxZsvfY8jxs/gIeYjy4hbT3ohrQ2y8qwf9W0L/25gsDSkKl12so0j53inCLf/E0iE5hsAtFH8svr4iKi8owICSYyhldAJ5kIlO62-zo0/9lY=="
    );
}

#[test]
fn generate_a_bogus_shape() {
    let got = generate_a_bogus("bookId=7069948840148732967", BOOK_USER_AGENT);
    assert!(got.ends_with('='), "a_bogus ends with padding: {got}");
    assert_eq!(got.len(), 165, "a_bogus length: {got}");
}

#[test]
fn generate_x_gorgon_at_snapshots() {
    assert_eq!(
        generate_x_gorgon_at(
            "aid=1967&device_id=123&iid=456",
            1_735_689_600,
            [0x12, 0x34]
        ),
        "840412340000b03ad288dcd81ab45ccc685aba5682c3"
    );
    assert_eq!(
        generate_x_gorgon_at("", 0, [0, 0]),
        "8404000000005d534d2b389f2838fe5b89e58225863c"
    );
    assert_eq!(
        generate_x_gorgon_at("bookId=7069948840148732967", 1_767_225_600, [0xab, 0xcd]),
        "8404abcd000018c18abb3c106d9ad6b5cc6fe17038c4"
    );
}

#[test]
fn generate_x_gorgon_shape() {
    let got = generate_x_gorgon("aid=1967&device_id=123&iid=456");
    assert_eq!(got.len(), 44, "x-gorgon length: {got}");
    assert!(got.starts_with("8404"), "x-gorgon prefix: {got}");
    assert!(
        got.bytes().all(|b| b.is_ascii_hexdigit()),
        "x-gorgon is hex: {got}"
    );
}
