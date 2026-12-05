//! Startup sweep of stale in-flight cache leftovers.
//!
//! The LRU prune never touches `.part` / `.tmp` (a live download owns them), so
//! without this sweep a crashed or disk-full download leaks its partial file
//! forever. These tests pin which files the sweep may delete and which it must
//! leave alone.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::sweep_stale_cache_parts;

/// A unique scratch directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "fqapi-cache-sweep-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("create scratch dir");
        TempDir(base)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, body: &[u8], age: Option<Duration>) {
        let path = self.0.join(name);
        fs::write(&path, body).expect("write fixture");
        if let Some(age) = age {
            let when = SystemTime::now() - age;
            fs::File::options()
                .write(true)
                .open(&path)
                .expect("open fixture")
                .set_modified(when)
                .expect("set mtime");
        }
    }

    fn exists(&self, name: &str) -> bool {
        self.0.join(name).exists()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

use std::path::PathBuf;

const OLD: Duration = Duration::from_secs(3 * 60 * 60);
const FRESH: Duration = Duration::from_secs(60);

#[test]
fn removes_an_old_part_and_keeps_a_fresh_one() {
    let dir = TempDir::new("age");
    dir.write("a.mp4.part", b"partial", Some(OLD));
    dir.write("b.mp4.part", b"partial", Some(FRESH));

    let removed = sweep_stale_cache_parts(dir.path());

    assert_eq!(removed, 1);
    assert!(!dir.exists("a.mp4.part"), "the stale part must go");
    assert!(
        dir.exists("b.mp4.part"),
        "a download may still own the fresh part"
    );
}

#[test]
fn removes_old_tmp_leftovers_too() {
    let dir = TempDir::new("tmp");
    dir.write("c.mp4.tmp", b"partial", Some(OLD));

    assert_eq!(sweep_stale_cache_parts(dir.path()), 1);
    assert!(!dir.exists("c.mp4.tmp"));
}

#[test]
fn never_touches_completed_entries_or_their_keys() {
    let dir = TempDir::new("keep");
    dir.write("vid1.mp4", b"ciphertext", Some(OLD));
    dir.write("vid1.mp4.key", b"0011", Some(OLD));
    dir.write("img_abc.png", b"image", Some(OLD));
    dir.write("keep.txt", b"not ours", Some(OLD));

    assert_eq!(sweep_stale_cache_parts(dir.path()), 0);
    for name in ["vid1.mp4", "vid1.mp4.key", "img_abc.png", "keep.txt"] {
        assert!(dir.exists(name), "{name} must survive the sweep");
    }
}

#[test]
fn leaves_a_future_timestamp_alone() {
    let dir = TempDir::new("future");
    dir.write("clock.mp4.part", b"partial", None);
    let path = dir.path().join("clock.mp4.part");
    fs::File::options()
        .write(true)
        .open(&path)
        .expect("open fixture")
        .set_modified(SystemTime::now() + Duration::from_secs(3600))
        .expect("set mtime");

    // A clock that jumped forward is not evidence that the file is ancient.
    assert_eq!(sweep_stale_cache_parts(dir.path()), 0);
    assert!(dir.exists("clock.mp4.part"));
}

#[test]
fn a_missing_directory_is_not_an_error() {
    let missing = std::env::temp_dir().join("fqapi-cache-sweep-does-not-exist");
    let _ = fs::remove_dir_all(&missing);
    assert_eq!(sweep_stale_cache_parts(&missing), 0);
}

#[test]
fn an_empty_directory_removes_nothing() {
    let dir = TempDir::new("empty");
    assert_eq!(sweep_stale_cache_parts(dir.path()), 0);
}

#[test]
fn a_second_sweep_is_idempotent() {
    let dir = TempDir::new("idempotent");
    dir.write("a.mp4.part", b"partial", Some(OLD));

    assert_eq!(sweep_stale_cache_parts(dir.path()), 1);
    assert_eq!(sweep_stale_cache_parts(dir.path()), 0);
}
