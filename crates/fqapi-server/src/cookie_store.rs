//! Optional local storage for the operator's Fanqie web cookie.
//!
//! Self-hosted positioning: the service runs on the operator's own device
//! and does not serve anyone else, so the cookie may live locally instead
//! of being pasted into every account request. It is still a credential:
//! the file is encrypted with the provisioned pool key (same
//! AES-256-CBC + HMAC-SHA256 construction as the device pool, via
//! `fqapi_core::device::pool_crypto`), written `0600` on Unix, and the
//! value is never returned by the admin API, logged, or echoed — only
//! presence/shape status is exposed.
//!
//! Account routes keep accepting a per-request cookie in the POST body;
//! the stored cookie is only a fallback when the body carries none.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use fqapi_core::device::pool_crypto;

const FILE_NAME: &str = "cookie.enc";
/// Same bound the account handlers enforce on a body cookie.
const MAX_COOKIE_LEN: usize = 12 * 1024;

pub struct CookieStore {
    path: PathBuf,
    cookie: RwLock<Option<String>>,
    saved_at: RwLock<Option<u64>>,
}

/// Presence/shape only — never the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CookieStatus {
    pub stored: bool,
    pub has_session: bool,
    pub has_csrf: bool,
    pub saved_at: Option<u64>,
}

impl CookieStore {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE_NAME);
        let (cookie, saved_at) = read_stored(&path);
        CookieStore {
            path,
            cookie: RwLock::new(cookie),
            saved_at: RwLock::new(saved_at),
        }
    }

    pub fn status(&self) -> CookieStatus {
        let cookie = self.cookie.read().map_or_default(|c| c.clone());
        CookieStatus {
            stored: cookie.is_some(),
            has_session: cookie.as_deref().is_some_and(has_session),
            has_csrf: cookie
                .as_deref()
                .is_some_and(|c| field(c, "passport_csrf_token").is_some()),
            saved_at: self.saved_at.read().map_or_default(|s| *s),
        }
    }

    /// The stored cookie for account-route fallback injection.
    pub fn cookie(&self) -> Option<String> {
        self.cookie.read().map_or_default(|c| c.clone())
    }

    pub fn save(&self, raw: &str) -> Result<CookieStatus, String> {
        let cookie = normalize(raw)?;
        let saved_at = fqapi_core::timeutil::now_secs().max(0) as u64;
        let plain = serde_json::json!({ "cookie": cookie, "saved_at": saved_at }).to_string();
        let blob = pool_crypto::encrypt_pool_file(plain.as_bytes())
            .map_err(|_| "pool key 未就绪，无法加密保存 Cookie".to_string())?;
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = self.path.with_extension("enc.tmp");
        std::fs::write(&tmp, &blob).map_err(|e| format!("write cookie store: {e}"))?;
        restrict(&tmp);
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("commit cookie store: {e}"))?;
        if let Ok(mut slot) = self.cookie.write() {
            *slot = Some(cookie);
        }
        if let Ok(mut slot) = self.saved_at.write() {
            *slot = Some(saved_at);
        }
        Ok(self.status())
    }

    pub fn clear(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("remove cookie store: {e}")),
        }
        if let Ok(mut slot) = self.cookie.write() {
            *slot = None;
        }
        if let Ok(mut slot) = self.saved_at.write() {
            *slot = None;
        }
        Ok(())
    }
}

/// Accepts a raw `Cookie:` header value, a bare `a=b; c=d` string, or
/// DevTools copy output with newlines; returns the canonical `; `-joined
/// form. Rejects anything without a session field.
fn normalize(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    let raw = raw
        .strip_prefix("Cookie:")
        .or_else(|| raw.strip_prefix("cookie:"))
        .map_or(raw, str::trim);
    let parts: Vec<String> = raw
        .split([';', '\n', '\r'])
        .map(str::trim)
        .filter(|part| part.contains('='))
        .map(str::to_string)
        .collect();
    let cookie = parts.join("; ");
    if cookie.is_empty() || cookie.len() > MAX_COOKIE_LEN {
        return Err("Cookie 为空或过长".to_string());
    }
    if !cookie.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return Err("Cookie 含非法字符".to_string());
    }
    if !has_session(&cookie) {
        return Err(
            "Cookie 缺少 sessionid/sessionid_ss/sid_tt，请确认已登录 fanqienovel.com 后复制整串"
                .to_string(),
        );
    }
    Ok(cookie)
}

fn field<'a>(cookie: &'a str, name: &str) -> Option<&'a str> {
    cookie.split(';').find_map(|part| {
        let (k, v) = part.trim().split_once('=')?;
        (k == name && !v.is_empty()).then_some(v)
    })
}

fn has_session(cookie: &str) -> bool {
    ["sessionid", "sessionid_ss", "sid_tt"]
        .iter()
        .any(|name| field(cookie, name).is_some())
}

fn read_stored(path: &Path) -> (Option<String>, Option<u64>) {
    let Ok(blob) = std::fs::read(path) else {
        return (None, None);
    };
    let Ok(plain) = pool_crypto::decrypt_pool_file(&blob) else {
        // Wrong/rotated pool key or tampering: treat as absent rather than
        // failing startup; the operator re-pastes from the admin page.
        return (None, None);
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&plain) else {
        return (None, None);
    };
    let cookie = value
        .get("cookie")
        .and_then(|c| c.as_str())
        .filter(|c| has_session(c))
        .map(str::to_string);
    let saved_at = value.get("saved_at").and_then(serde_json::Value::as_u64);
    (cookie, saved_at)
}

#[cfg(unix)]
fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fqapi-cookie-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn provision() {
        // Same key for every test: the pool key is process-global.
        let _ = pool_crypto::provision_pool_key(vec![0x42; 32]);
    }

    #[test]
    fn normalize_accepts_header_and_newline_forms() {
        assert_eq!(
            normalize("Cookie: sessionid=abc; passport_csrf_token=xyz").expect("header"),
            "sessionid=abc; passport_csrf_token=xyz"
        );
        assert_eq!(
            normalize("sessionid=abc\npassport_csrf_token=xyz\n").expect("lines"),
            "sessionid=abc; passport_csrf_token=xyz"
        );
    }

    #[test]
    fn normalize_rejects_missing_session() {
        assert!(normalize("passport_csrf_token=xyz").is_err());
        assert!(normalize("").is_err());
        assert!(normalize("sessionid=").is_err());
    }

    #[test]
    fn saved_cookie_is_encrypted_at_rest_and_reloads() {
        provision();
        let dir = temp_dir("roundtrip");
        let store = CookieStore::load(&dir);
        assert!(!store.status().stored);
        let status = store
            .save("sessionid=secret-value; passport_csrf_token=csrf-value")
            .expect("save");
        assert!(status.stored && status.has_session && status.has_csrf);
        let on_disk = std::fs::read(dir.join(FILE_NAME)).expect("file");
        assert!(
            !on_disk
                .windows(b"secret-value".len())
                .any(|w| w == b"secret-value"),
            "plaintext cookie must never reach disk"
        );
        let reloaded = CookieStore::load(&dir);
        assert_eq!(
            reloaded.cookie().as_deref(),
            Some("sessionid=secret-value; passport_csrf_token=csrf-value")
        );
        reloaded.clear().expect("clear");
        assert!(!CookieStore::load(&dir).status().stored);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_never_carries_the_value() {
        provision();
        let dir = temp_dir("status");
        let store = CookieStore::load(&dir);
        store.save("sessionid=only-session").expect("save");
        let status = store.status();
        assert!(status.stored && status.has_session && !status.has_csrf);
        assert!(status.saved_at.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
