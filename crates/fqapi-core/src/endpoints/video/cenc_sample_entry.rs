//! Which sample-entry format a decrypted track reports, and what happens to the
//! boxes that describe the ciphertext.
//!
//! Issue #1 (2026-11-24) reported that `enca` was hardcoded to `mp4a`, so an
//! Opus audio track came out labelled AAC and some players refused it. The
//! current code reads `sinf/frma` - the authoritative original format code -
//! and only falls back to the hardcoded value when that box is missing. Nothing
//! pinned that, so these tests do.
//!
//! The same issue noted that `senc` / `saiz` / `saio` survive decryption. They
//! do, and they still describe ciphertext; they are now blanked into `free`
//! boxes of the same size.

use std::collections::HashMap;

use super::{collect_sample_entry_patches, sample_entry_format, walk_boxes, CencPatch, Mp4Box};

/// A 32-bit box: size, type, payload.
fn boxed(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
    out.extend_from_slice(typ);
    out.extend_from_slice(payload);
    out
}

/// An `enca` sample entry whose child boxes start 28 bytes in: the
/// AudioSampleEntry header is 8 (SampleEntry) + 8 (version/revision/vendor)
/// + 2 (channel count) + 2 (sample size) + 2 + 2 + 4 (sample rate) = 28.
fn enca_with(sinf_payload: &[u8]) -> Vec<u8> {
    let mut payload = vec![0u8; 28];
    payload.extend_from_slice(&boxed(b"sinf", sinf_payload));
    boxed(b"enca", &payload)
}

/// `sinf` carrying `frma` (original format) and a `schm` stub.
fn sinf_with_frma(format: &[u8; 4]) -> Vec<u8> {
    let mut payload = boxed(b"frma", format);
    payload.extend_from_slice(&boxed(b"schm", &[0u8; 12]));
    payload
}

fn entry_at_zero(data: &[u8]) -> Mp4Box {
    Mp4Box {
        off: 0,
        size: data.len(),
        header: 8,
        typ: *b"enca",
    }
}

fn format_of(data: &[u8]) -> Option<[u8; 4]> {
    sample_entry_format(data, &entry_at_zero(data))
}

#[test]
fn an_opus_track_reports_opus_not_mp4a() {
    let data = enca_with(&sinf_with_frma(b"Opus"));
    assert_eq!(
        format_of(&data),
        Some(*b"Opus"),
        "an Opus audio track must not be relabelled as AAC"
    );
}

#[test]
fn an_aac_track_reports_mp4a() {
    let data = enca_with(&sinf_with_frma(b"mp4a"));
    assert_eq!(format_of(&data), Some(*b"mp4a"));
}

#[test]
fn an_hevc_video_track_reports_its_frma_too() {
    // The same rule covers `encv`: reading `frma` beats assuming hvc1.
    // VisualSampleEntry: 8 (SampleEntry) + 70 = 78 bytes before the children.
    let mut payload = vec![0u8; 78];
    payload.extend_from_slice(&boxed(b"sinf", &sinf_with_frma(b"avc1")));
    let data = boxed(b"encv", &payload);
    let entry = Mp4Box {
        off: 0,
        size: data.len(),
        header: 8,
        typ: *b"encv",
    };
    assert_eq!(sample_entry_format(&data, &entry), Some(*b"avc1"));
}

#[test]
fn a_missing_sinf_leaves_the_caller_default_in_place() {
    let mut payload = vec![0u8; 28];
    payload.extend_from_slice(&boxed(b"dOps", &[0u8; 8]));
    let data = boxed(b"enca", &payload);
    assert_eq!(
        format_of(&data),
        None,
        "without frma the caller's mp4a default applies"
    );
}

#[test]
fn a_non_printable_frma_is_rejected_rather_than_copied() {
    let data = enca_with(&sinf_with_frma(&[0x00, 0x01, 0x02, 0x03]));
    assert_eq!(
        format_of(&data),
        None,
        "a damaged box must not become a format"
    );
}

#[test]
fn decryption_blanks_the_boxes_that_describe_ciphertext() {
    let mut data = enca_with(&sinf_with_frma(b"Opus"));
    let senc_at = data.len();
    data.extend_from_slice(&boxed(b"senc", &[0xAAu8; 24]));
    let saiz_at = data.len();
    data.extend_from_slice(&boxed(b"saiz", &[0xBBu8; 12]));
    let saio_at = data.len();
    data.extend_from_slice(&boxed(b"saio", &[0xCCu8; 12]));

    let mut boxes: HashMap<[u8; 4], Vec<Mp4Box>> = HashMap::new();
    walk_boxes(&data, 0, data.len(), &mut boxes);
    let mut patches: Vec<CencPatch> = Vec::new();
    collect_sample_entry_patches(&data, &boxes, 0, &mut patches);

    let mut out = data.clone();
    for patch in &patches {
        let start = patch.off as usize;
        out[start..start + patch.bytes.len()].copy_from_slice(&patch.bytes);
    }

    assert_eq!(out.len(), data.len(), "blanking must not change any size");
    assert_eq!(
        &out[4..8],
        b"Opus",
        "the sample entry carries the real format"
    );

    for (at, typ) in [(senc_at, b"senc"), (saiz_at, b"saiz"), (saio_at, b"saio")] {
        assert_eq!(
            &out[at + 4..at + 8],
            b"free",
            "{} must be blanked so a strict parser stops seeing ciphertext",
            String::from_utf8_lossy(typ)
        );
        assert!(
            out[at + 8..at + 8 + 12].iter().all(|byte| *byte == 0),
            "{} payload must be zeroed",
            String::from_utf8_lossy(typ)
        );
    }
}

#[test]
fn a_64_bit_box_is_left_alone_rather_than_corrupted() {
    // A 16-byte header cannot be rewritten as a 32-bit size; the patch is
    // skipped instead of producing a broken box.
    let mut data = vec![0u8; 8];
    data[0..4].copy_from_slice(&32u32.to_be_bytes());
    data[4..8].copy_from_slice(b"senc");
    data.extend_from_slice(&[0u8; 24]);
    let big = Mp4Box {
        off: 0,
        size: 32,
        header: 16,
        typ: *b"senc",
    };
    let mut patches = Vec::new();
    super::blank_box(&data, &big, 0, &mut patches);
    assert!(
        patches.is_empty(),
        "a 64-bit box must not be half-rewritten"
    );
}
