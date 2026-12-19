//! Deterministic fuzz-style tests for untrusted-input parsers.
//!
//! No proptest/cargo-fuzz dependency: a seeded xorshift generator feeds
//! thousands of mutated inputs to the parsers that face upstream bytes.
//! The contract under test is "never panic, never allocate unboundedly";
//! exact error values are pinned by the unit tests elsewhere. Seeds are
//! fixed so a failure reproduces byte-for-byte.

use fqapi_core::crypto::{decrypt_upstream, gunzip_capped, GunzipError};
use fqapi_core::endpoints::{full::parse_item_ids, Params};
use fqapi_core::json::{first_map_string, strip_html_tags, value_to_string};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn bytes(&mut self, max: usize) -> Vec<u8> {
        let len = (self.next() as usize) % (max + 1);
        (0..len).map(|_| self.next() as u8).collect()
    }

    fn text(&mut self, max: usize) -> String {
        // Mix of ASCII soup, query metacharacters and multibyte chars.
        const POOL: &[char] = &[
            'a', 'Z', '0', '=', '&', '%', '+', ',', '<', '>', '/', '"', '\\', ' ', '\u{0}', '段',
            'é', '\u{2028}',
        ];
        let len = (self.next() as usize) % (max + 1);
        (0..len)
            .map(|_| POOL[(self.next() as usize) % POOL.len()])
            .collect()
    }
}

#[test]
fn gunzip_capped_never_panics_and_respects_cap() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..2000 {
        let mut data = rng.bytes(512);
        // Bias half the cases toward the gzip magic so the inflate path,
        // not just the header check, gets exercised.
        if rng.next().is_multiple_of(2) && data.len() >= 2 {
            data[0] = 0x1f;
            data[1] = 0x8b;
        }
        match gunzip_capped(&data, 4096) {
            Ok(out) => assert!(out.len() <= 4096),
            Err(GunzipError::OverLimit | GunzipError::Corrupt(_)) => {}
        }
    }
}

#[test]
fn decrypt_upstream_never_panics_on_arbitrary_input() {
    let mut rng = Rng(0x1234_5678_9abc_def0);
    let key = "00".repeat(16);
    for _ in 0..2000 {
        let input = rng.text(256);
        // Any outcome is acceptable except a panic.
        let _ = decrypt_upstream(&input, &key);
        let _ = decrypt_upstream(&input, &rng.text(64));
    }
}

#[test]
fn query_and_id_parsers_never_panic() {
    let mut rng = Rng(0xdead_beef_cafe_f00d);
    for _ in 0..2000 {
        let q = rng.text(256);
        let params = Params::parse(&q);
        let _ = params.get_int("offset", -1);
        let _ = params.encoded();
        let ids = parse_item_ids(&q);
        assert!(ids.len() <= q.len() + 1);
    }
}

#[test]
fn json_helpers_never_panic_on_arbitrary_shapes() {
    let mut rng = Rng(0x0bad_5eed_0bad_5eed);
    for _ in 0..2000 {
        let text = rng.text(128);
        let _ = strip_html_tags(&text);
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            let _ = value_to_string(&value);
            if let Some(map) = value.as_object() {
                let _ = first_map_string(map, &["a", "book_id", "title"]);
            }
        }
    }
}
