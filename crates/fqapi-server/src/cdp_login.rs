//! Dedicated login window + CDP cookie capture, triggered over HTTP
//! (`POST /admin/api/cookie/login`, the primary path — this backend is
//! HTTP API throughout) or by the `fqapi-server login` subcommand
//! (kept as a headless/renew fallback).
//!
//! Launches the operator's own Chrome/Edge with an isolated
//! `--user-data-dir` (`<data-dir>/browser-profile`) and
//! `--remote-debugging-port=0`, opens the writer login page
//! (https://fanqienovel.com/main/writer/login) so the operator can
//! log in normally (including the QR scan inside the web login page),
//! then polls the DevTools Protocol for the login cookies and stores
//! them through [`CookieStore`] (pool-key encrypted `cookie.enc`).
//! The profile directory is kept, so `login --renew` can relaunch it
//! headless later and silently refresh the stored cookie while the
//! browser session is still valid. Manual paste in `/admin` remains the
//! fallback when no Chromium-family browser is installed.
//!
//! Why hand-rolled instead of a CDP crate: the whole feature needs one
//! CDP call (`Storage.getCookies`, falling back to
//! `Network.getAllCookies`). Both candidate libraries are maintained —
//! `chromiumoxide` 0.9.1 (Apache-2.0/MIT) and `headless_chrome` 1.0.22
//! (MIT), checked 2026-12-19 — but each pulls a large dependency tree
//! (generated protocol bindings, websocket stacks) into a binary whose
//! audit surface we keep small. The client below is a minimal
//! RFC 6455 / CDP implementation written for this project; protocol
//! facts follow the Chrome DevTools Protocol documentation
//! (https://chromedevtools.github.io/devtools-protocol/).
//!
//! Chrome 136+ ignores `--remote-debugging-port` on the default profile
//! directory; the dedicated `--user-data-dir` used here is exactly the
//! supported shape.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::cookie_store::CookieStore;

pub const LOGIN_URL: &str = "https://fanqienovel.com/main/writer/login";
const PROFILE_DIR: &str = "browser-profile";
const PID_FILE: &str = "fqapi-browser.pid";
const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// How long to wait for the DevTools port after launch. This is the
/// *startup* budget only, separate from the login budget
/// (`LoginOptions::timeout`), which starts once the port is ready:
/// a slow first-run profile creation must not eat the time the
/// operator needs to type/scan, and neither budget may kill a headed
/// window the operator is still using (see `run_login_job`).
const STARTUP_TIMEOUT_HEADED: Duration = Duration::from_secs(180);
const STARTUP_TIMEOUT_RENEW: Duration = Duration::from_secs(60);

fn startup_timeout(renew: bool) -> Duration {
    if renew {
        STARTUP_TIMEOUT_RENEW
    } else {
        STARTUP_TIMEOUT_HEADED
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginOptions {
    pub data_dir: PathBuf,
    pub browser: Option<PathBuf>,
    pub timeout: Duration,
    /// Headless relaunch of the kept profile to refresh the cookie.
    pub renew: bool,
}

impl Default for LoginOptions {
    fn default() -> Self {
        LoginOptions {
            data_dir: PathBuf::from("data"),
            browser: None,
            timeout: Duration::from_secs(300),
            renew: false,
        }
    }
}

/// Parses `login` subcommand arguments (after the `login` word itself).
pub fn parse_login_args(
    args: impl IntoIterator<Item = String>,
    env: impl Fn(&str) -> Option<String>,
) -> Result<LoginOptions, String> {
    let mut opts = LoginOptions::default();
    if let Some(dir) = env("FQ_DATA_DIR") {
        opts.data_dir = PathBuf::from(dir);
    }
    if let Some(browser) = env("FQ_BROWSER") {
        opts.browser = Some(PathBuf::from(browser));
    }
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--data-dir" => opts.data_dir = PathBuf::from(value("--data-dir")?),
            "--browser" => opts.browser = Some(PathBuf::from(value("--browser")?)),
            "--timeout-secs" => {
                let raw = value("--timeout-secs")?;
                let secs: u64 = raw
                    .parse()
                    .map_err(|_| format!("--timeout-secs: {raw:?} is not a number"))?;
                if !(10..=3600).contains(&secs) {
                    return Err("--timeout-secs must be between 10 and 3600".to_string());
                }
                opts.timeout = Duration::from_secs(secs);
            }
            "--renew" | "--headless" => opts.renew = true,
            other => return Err(format!("unknown login argument {other:?}; see --help")),
        }
    }
    if opts.renew && opts.timeout == LoginOptions::default().timeout {
        opts.timeout = Duration::from_secs(60);
    }
    Ok(opts)
}

/// Progress of an HTTP-triggered login capture, for the admin state API.
/// One capture at a time: the browser profile is a single directory, so a
/// second concurrent launch would fight over it.
#[derive(Default)]
pub struct LoginJob {
    phase: Mutex<LoginPhase>,
}

#[derive(Clone, Default)]
enum LoginPhase {
    #[default]
    Idle,
    Running(Option<String>),
    Done(String),
    Failed(String),
}

/// Snapshot for JSON rendering: `state` is idle/running/done/failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginSnapshot {
    pub state: &'static str,
    pub message: Option<String>,
}

impl LoginJob {
    pub fn new() -> Arc<Self> {
        Arc::new(LoginJob::default())
    }

    /// Claims the single capture slot. `false` while one is running.
    pub fn try_start(&self) -> bool {
        let mut phase = self
            .phase
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(*phase, LoginPhase::Running(_)) {
            return false;
        }
        *phase = LoginPhase::Running(None);
        true
    }

    pub fn progress(&self, message: String) {
        let mut phase = self
            .phase
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(*phase, LoginPhase::Running(_)) {
            *phase = LoginPhase::Running(Some(message));
        }
    }

    pub fn finish(&self, result: &Result<String, String>) {
        let mut phase = self
            .phase
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *phase = match result {
            Ok(message) => LoginPhase::Done(message.clone()),
            Err(message) => LoginPhase::Failed(message.clone()),
        };
    }

    pub fn snapshot(&self) -> LoginSnapshot {
        match &*self
            .phase
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            LoginPhase::Idle => LoginSnapshot {
                state: "idle",
                message: None,
            },
            LoginPhase::Running(m) => LoginSnapshot {
                state: "running",
                message: m.clone(),
            },
            LoginPhase::Done(m) => LoginSnapshot {
                state: "done",
                message: Some(m.clone()),
            },
            LoginPhase::Failed(m) => LoginSnapshot {
                state: "failed",
                message: Some(m.clone()),
            },
        }
    }
}

/// Runs the login capture. The pool key must already be provisioned
/// (same requirement as [`CookieStore::save`]).
pub fn run_login(opts: &LoginOptions) -> Result<String, String> {
    run_login_into(opts, None)
}

/// Like [`run_login`], but saves through the server's shared store so the
/// in-memory cookie status updates without a restart (HTTP trigger path).
pub fn run_login_into(opts: &LoginOptions, store: Option<&CookieStore>) -> Result<String, String> {
    run_login_job(opts, store, None)
}

pub fn run_login_job(
    opts: &LoginOptions,
    store: Option<&CookieStore>,
    job: Option<&LoginJob>,
) -> Result<String, String> {
    let browser = match &opts.browser {
        Some(path) => {
            let cleaned = PathBuf::from(path.to_string_lossy().trim().trim_matches('"'));
            if !cleaned.is_file() {
                return Err(format!(
                    "指定的浏览器不存在：{}。检查 --browser/FQ_BROWSER 路径，                     或改用管理页 /admin 手动粘贴 Cookie。",
                    cleaned.display()
                ));
            }
            cleaned
        }
        None => find_browser().ok_or_else(|| {
            "未找到 Chrome/Edge/Chromium。请安装其一，或用 --browser <path> 指定，\
             或改用管理页 /admin 手动粘贴 Cookie。"
                .to_string()
        })?,
    };
    if !opts.renew && !gui_available() {
        return Err(
            "当前环境无图形桌面（未检测到 DISPLAY/WAYLAND_DISPLAY），无法打开登录窗口。\
             无桌面 Linux 兜底：①在有桌面的机器登录 fanqienovel.com 复制 Cookie，\
             到管理页 /admin 手动粘贴保存；②若此前已扫码登录过、profile 还在，\
             用「静默续期」（无头）刷新。"
                .to_string(),
        );
    }
    let profile = opts.data_dir.join(PROFILE_DIR);
    std::fs::create_dir_all(&profile).map_err(|e| format!("create {}: {e}", profile.display()))?;
    let profile = profile.canonicalize().unwrap_or_else(|_| profile.clone());

    // A previous capture may have left its headed window open on
    // purpose (startup/login timeout must not kill a window the
    // operator is typing in). If that browser is still reachable over
    // CDP, reuse it instead of launching a second instance into the
    // same profile — the second instance only forwards to the first,
    // fights it for the profile LevelDB locks, and never recreates
    // DevToolsActivePort. Do not delete the port file before probing:
    // it is the only handle on the still-running browser.
    if let Some(ws_url) = existing_ws_url(&profile) {
        if let Some(job) = job {
            job.progress("检测到上次登录窗口仍在，继续等待登录（窗口不会被关闭）。".to_string());
        }
        // Never close a window we did not launch in this run.
        return capture_from_ws(&ws_url, opts, store, false);
    }
    // No reachable browser: clear a stale/orphaned one holding the
    // profile lock before launching, or the new instance hits the
    // same LevelDB LOCK errors and its debug port never appears.
    cleanup_stale_profile(&profile)?;

    let log_path = profile.join("browser-launch.log");
    let mut child = launch(&browser, &profile, opts.renew, &log_path)?;
    let _ = std::fs::write(profile.join(PID_FILE), child.id().to_string());
    if let Some(job) = job {
        job.progress(format!(
            "已启动 {}（pid {}），请在打开的窗口完成登录。",
            browser.display(),
            child.id()
        ));
    }
    let result = capture(&profile, opts, store, &mut child, &browser, &log_path, job);
    match &result {
        Ok(_) => {
            // Browser.close already sent inside capture; reap so no
            // orphan keeps the profile locked.
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(profile.join(PID_FILE));
            let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
        }
        Err(_) if opts.renew => {
            // Headless: nobody is typing in it, always reap.
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(profile.join(PID_FILE));
        }
        Err(_) => {
            // Headed failure (startup or login timeout, CDP drop):
            // leave the window open. The operator may still be
            // typing/scanning in it; killing it here was the bug.
            // Dropping `child` detaches without killing, and the pid
            // file + DevToolsActivePort stay so the next trigger
            // reuses this window (or cleans it up if it has exited).
            drop(child);
        }
    }
    result
}

/// Whether a headed browser window can open here. Windows/macOS always
/// have a desktop session in the self-hosted shape; Linux needs X11 or
/// Wayland. Headless renew does not consult this.
fn gui_available() -> bool {
    gui_available_from(
        std::env::var_os("DISPLAY").is_some(),
        std::env::var_os("WAYLAND_DISPLAY").is_some(),
    )
}

fn gui_available_from(display: bool, wayland: bool) -> bool {
    #[cfg(target_os = "linux")]
    {
        display || wayland
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (display, wayland);
        true
    }
}

/// Path as passed to Chrome. `canonicalize` on Windows yields a
/// verbatim `\\?\E:\\...` path; Chrome mishandles it as a profile
/// directory (LevelDB LOCK errors under the `\\?\` prefix), so strip
/// the verbatim prefix for the browser argument.
fn profile_arg(profile: &Path) -> String {
    let raw = profile.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    }
}

fn launch(
    browser: &Path,
    profile: &Path,
    headless: bool,
    log_path: &Path,
) -> Result<Child, String> {
    let mut cmd = Command::new(browser);
    cmd.arg(format!("--user-data-dir={}", profile_arg(profile)))
        .arg("--remote-debugging-port=0")
        .arg("--remote-debugging-address=127.0.0.1")
        .arg("--no-first-run")
        .arg("--no-default-browser-check");
    if headless {
        cmd.arg("--headless=new").arg("--disable-gpu");
    } else {
        cmd.arg("--new-window");
    }
    let stderr = std::fs::File::create(log_path).map_or_else(|_| Stdio::null(), Stdio::from);
    cmd.arg(LOGIN_URL)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);
    cmd.spawn().map_err(|e| {
        format!(
            "启动浏览器 {} 失败：{e}。确认 Chrome/Edge 可正常打开（无桌面环境请改用\
             管理页 /admin 手动粘贴 Cookie，或用静默续期无头刷新）。",
            browser.display()
        )
    })
}

fn capture(
    profile: &Path,
    opts: &LoginOptions,
    store: Option<&CookieStore>,
    child: &mut Child,
    browser: &Path,
    log_path: &Path,
    job: Option<&LoginJob>,
) -> Result<String, String> {
    // Startup budget only; the login budget starts in capture_from_ws
    // once the port is ready, so slow browser startup does not eat
    // the operator's typing/scanning time.
    let startup_deadline = Instant::now() + startup_timeout(opts.renew);
    let ws_url = wait_for_ws_url(profile, startup_deadline, child, browser, log_path, job)?;
    capture_from_ws(&ws_url, opts, store, true)
}

/// Polls CDP for the login cookie. `close_on_success` is false when
/// reusing a window left open by a previous run: we did not launch
/// it in this run, so we never close it. On timeout nothing is
/// closed either; the caller decides the child process's fate.
fn capture_from_ws(
    ws_url: &str,
    opts: &LoginOptions,
    store: Option<&CookieStore>,
    close_on_success: bool,
) -> Result<String, String> {
    let deadline = Instant::now() + opts.timeout;
    let mut cdp = Cdp::connect(ws_url)?;
    if !opts.renew {
        eprintln!("已打开番茄登录页，请在浏览器窗口完成登录（可扫码）；检测到登录态后自动保存…");
    }
    loop {
        let polled = poll_cookies(&mut cdp).map_err(|e| {
            format!(
                "与登录窗口的连接断开（窗口可能已关闭）：{e}。请重新点「扫码登录」，\
                 或改用管理页 /admin 手动粘贴 Cookie。"
            )
        })?;
        if let Some(cookie) = polled {
            let owned;
            let store = if let Some(store) = store {
                store
            } else {
                owned = CookieStore::load(&opts.data_dir);
                &owned
            };
            let status = store.save(&cookie)?;
            if close_on_success {
                let _ = cdp.call("Browser.close", &serde_json::json!({}));
            }
            return Ok(format!(
                "登录 Cookie 已保存到 {}（含 session{}）。",
                opts.data_dir.join("cookie.enc").display(),
                if status.has_csrf {
                    " 与 passport_csrf_token"
                } else {
                    "，但缺 passport_csrf_token，网页写接口可能不可用"
                }
            ));
        }
        if Instant::now() >= deadline {
            return Err(if opts.renew {
                "静默续期失败：浏览器 profile 登录态已失效，请重新扫码登录。".to_string()
            } else {
                "超时未检测到登录态，登录窗口未关闭：请在窗口完成登录后再次点\
                 「扫码登录」（会复用该窗口继续检测），或改用管理页 /admin 手动粘贴 Cookie。"
                    .to_string()
            });
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// One CDP cookie poll. `Ok(None)` = not logged in yet.
fn poll_cookies(cdp: &mut Cdp) -> Result<Option<String>, String> {
    // Storage.getCookies is the current browser-level call;
    // Network.getAllCookies is the older name for the same data.
    let result = match cdp.call("Storage.getCookies", &serde_json::json!({})) {
        Ok(v) => v,
        Err(_) => cdp.call("Network.getAllCookies", &serde_json::json!({}))?,
    };
    let cookies = result
        .get("cookies")
        .and_then(|c| c.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(cookie_header_from_cdp(&cookies))
}

/// Builds a `Cookie:` header value from CDP cookie objects, keeping only
/// fanqienovel.com cookies. Returns `None` until a session cookie with a
/// non-empty value exists; a session without CSRF is accepted only as a
/// last resort by the caller timing out — here we require both so the
/// stored cookie is immediately usable for web write routes, unless the
/// session is present and CSRF never arrives (handled by timeout error
/// message pointing at manual paste).
fn cookie_header_from_cdp(cookies: &[serde_json::Value]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut has_session = false;
    let mut has_csrf = false;
    for cookie in cookies {
        let (Some(name), Some(value), Some(domain)) = (
            cookie.get("name").and_then(|v| v.as_str()),
            cookie.get("value").and_then(|v| v.as_str()),
            cookie.get("domain").and_then(|v| v.as_str()),
        ) else {
            continue;
        };
        if value.is_empty() || !domain.trim_start_matches('.').ends_with("fanqienovel.com") {
            continue;
        }
        // Header safety: CDP values should already be cookie-safe; skip
        // anything that could break the header shape.
        if !name
            .bytes()
            .all(|b| (0x21..=0x7e).contains(&b) && b != b'=' && b != b';')
            || !value
                .bytes()
                .all(|b| (0x20..=0x7e).contains(&b) && b != b';')
        {
            continue;
        }
        if matches!(name, "sessionid" | "sessionid_ss" | "sid_tt") {
            has_session = true;
        }
        if name == "passport_csrf_token" {
            has_csrf = true;
        }
        if !parts.iter().any(|p| p.starts_with(&format!("{name}="))) {
            parts.push(format!("{name}={value}"));
        }
    }
    (has_session && has_csrf).then(|| parts.join("; "))
}

fn stderr_tail(log_path: &Path) -> String {
    std::fs::read_to_string(log_path).map_or_default(|t| {
        let tail: Vec<&str> = t.lines().rev().take(3).collect();
        let joined = tail.into_iter().rev().collect::<Vec<_>>().join(" | ");
        // Chrome stderr lines are huge; keep the status message readable.
        let mut chars = joined.chars();
        let head: String = chars.by_ref().take(500).collect();
        if chars.next().is_some() {
            format!("{head}…")
        } else {
            head
        }
    })
}

fn wait_for_ws_url(
    profile: &Path,
    startup_deadline: Instant,
    child: &mut Child,
    browser: &Path,
    log_path: &Path,
    job: Option<&LoginJob>,
) -> Result<String, String> {
    let started = Instant::now();
    let mut last_progress = started;
    loop {
        if let Some(url) = existing_ws_url(profile) {
            return Ok(url);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "浏览器 {} 启动后即退出（{status}），窗口未打开。stderr: {}。\
                 或改用管理页 /admin 手动粘贴 Cookie。",
                browser.display(),
                stderr_tail(log_path)
            ));
        }
        if Instant::now() >= startup_deadline {
            return Err(format!(
                "浏览器 {} 调试端口 {} 秒未就绪，登录窗口未关闭：若窗口已打开，\
                 请在窗口完成登录后再次点「扫码登录」（会复用该窗口）；若窗口未打开，\
                 请先关闭旧的登录窗口再重试。stderr: {}。",
                browser.display(),
                started.elapsed().as_secs(),
                stderr_tail(log_path)
            ));
        }
        if let Some(job) = job {
            if last_progress.elapsed() >= Duration::from_secs(15) {
                last_progress = Instant::now();
                job.progress(format!(
                    "浏览器已启动（pid {}），等待调试端口就绪…窗口打开后请继续登录，不要关闭。",
                    child.id()
                ));
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// WS URL of a browser already running on this profile, if its
/// DevTools port still answers. Validates the URL shape so a stale
/// port file pointing at an unrelated local service is not trusted.
fn existing_ws_url(profile: &Path) -> Option<String> {
    let text = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok()?;
    let (port, _path) = parse_active_port(&text)?;
    let body = http_get_local(port, "/json/version").ok()?;
    let value: serde_json::Value = serde_json::from_str(&body).ok()?;
    let url = value.get("webSocketDebuggerUrl")?.as_str()?;
    url.contains("/devtools/browser").then(|| url.to_string())
}

/// Clears an orphaned browser holding the profile lock when its
/// DevTools port no longer answers (so it cannot be reused).
/// Kills only a recorded pid whose process image is still a
/// Chromium-family browser (guards against pid reuse), then removes
/// stale singleton/port files. If a lock file cannot be removed, a
/// live process still holds the profile: fail with guidance instead
/// of launching into LevelDB LOCK errors.
fn cleanup_stale_profile(profile: &Path) -> Result<(), String> {
    let mut pids: Vec<u32> = Vec::new();
    if let Ok(text) = std::fs::read_to_string(profile.join(PID_FILE)) {
        if let Some(pid) = parse_pid(&text) {
            pids.push(pid);
        }
    }
    if let Some(pid) = singleton_lock_pid(profile) {
        if !pids.contains(&pid) {
            pids.push(pid);
        }
    }
    for pid in pids {
        if pid != std::process::id() && process_is_browser(pid) {
            kill_process_tree(pid);
            for _ in 0..30 {
                if !process_is_browser(pid) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    let _ = std::fs::remove_file(profile.join(PID_FILE));
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    let mut locked = Vec::new();
    for name in [
        "SingletonLock",
        "SingletonCookie",
        "SingletonSocket",
        "lockfile",
    ] {
        let path = profile.join(name);
        if (path.exists() || path.symlink_metadata().is_ok())
            && std::fs::remove_file(&path).is_err()
            && path.exists()
        {
            locked.push(name);
        }
    }
    if locked.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "登录 profile 被旧浏览器进程占用（{} 无法清理）。请先关闭上次的登录\
             窗口（或结束其 Chrome/Edge 进程）后重试，或改用管理页 /admin 手动粘贴 Cookie。",
            locked.join("、")
        ))
    }
}

fn parse_pid(text: &str) -> Option<u32> {
    text.trim().parse().ok()
}

/// On Linux/macOS `SingletonLock` is a symlink to `<hostname>-<pid>`.
fn singleton_lock_pid(profile: &Path) -> Option<u32> {
    let target = std::fs::read_link(profile.join("SingletonLock")).ok()?;
    parse_singleton_lock_target(&target.to_string_lossy())
}

fn parse_singleton_lock_target(target: &str) -> Option<u32> {
    target.rsplit('-').next()?.trim().parse().ok()
}

fn is_browser_process_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["chrome", "chromium", "msedge", "microsoft-edge", "edge"]
        .iter()
        .any(|needle| lower.contains(needle))
}

fn process_is_browser(pid: u32) -> bool {
    #[cfg(windows)]
    {
        Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .is_ok_and(|out| is_browser_process_name(&String::from_utf8_lossy(&out.stdout)))
    }
    #[cfg(unix)]
    {
        Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "comm="])
            .output()
            .is_ok_and(|out| {
                out.status.success()
                    && is_browser_process_name(&String::from_utf8_lossy(&out.stdout))
            })
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = pid;
        false
    }
}

fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .arg(pid.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        std::thread::sleep(Duration::from_millis(500));
        if process_is_browser(pid) {
            let _ = Command::new("kill")
                .args(["-9", &pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = pid;
    }
}

/// `DevToolsActivePort` is two lines: port, then the browser WS path.
fn parse_active_port(text: &str) -> Option<(u16, String)> {
    let mut lines = text.lines();
    let port: u16 = lines.next()?.trim().parse().ok()?;
    let path = lines.next().unwrap_or("").trim().to_string();
    Some((port, path))
}

fn http_get_local(port: u16, path: &str) -> Result<String, String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .map_err(|e| format!("connect devtools port: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).map_err(|e| e.to_string())?;
    let (_, body) = raw
        .split_once("\r\n\r\n")
        .ok_or_else(|| "devtools http: malformed response".to_string())?;
    Ok(body.to_string())
}

/// Browser discovery: PATH names first, then well-known install paths.
fn find_browser() -> Option<PathBuf> {
    const NAMES: &[&str] = &[
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "microsoft-edge",
        "microsoft-edge-stable",
        "chrome",
        "msedge",
    ];
    if let Some(paths) = std::env::var_os("PATH") {
        let found = std::env::split_paths(&paths).find_map(|dir| {
            NAMES.iter().find_map(|name| {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
                #[cfg(windows)]
                {
                    let exe = dir.join(format!("{name}.exe"));
                    if exe.is_file() {
                        return Some(exe);
                    }
                }
                None
            })
        });
        if found.is_some() {
            return found;
        }
    }
    known_browser_paths().into_iter().find(|c| c.is_file())
}

fn known_browser_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(target_os = "windows")]
    {
        // Chrome first across all roots: Edge ships in ProgramFiles by
        // default and would otherwise always win over a per-user Chrome.
        let mut roots: Vec<PathBuf> = ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .collect();
        if let Some(home) = std::env::var_os("USERPROFILE") {
            roots.push(PathBuf::from(home).join("AppData\\Local"));
        }
        for rel in [
            "Google\\Chrome\\Application\\chrome.exe",
            "Microsoft\\Edge\\Application\\msedge.exe",
        ] {
            for root in &roots {
                paths.push(root.join(rel));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        paths.push(PathBuf::from(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ));
        paths.push(PathBuf::from(
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ));
        paths.push(PathBuf::from(
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ));
    }
    #[cfg(target_os = "linux")]
    {
        for p in [
            "/usr/bin/google-chrome",
            "/usr/bin/chromium",
            "/usr/bin/microsoft-edge",
            "/snap/bin/chromium",
        ] {
            paths.push(PathBuf::from(p));
        }
    }
    paths
}

// ---------------------------------------------------------------------
// Minimal RFC 6455 client + CDP request/response matching.
// Only what the login capture needs: text messages, ping/pong, close.
// ---------------------------------------------------------------------

struct Cdp {
    stream: TcpStream,
    next_id: u64,
    read_buf: Vec<u8>,
}

impl Cdp {
    fn connect(ws_url: &str) -> Result<Self, String> {
        let (host, port, path) = parse_ws_url(ws_url)?;
        let mut stream = TcpStream::connect((host.as_str(), port))
            .map_err(|e| format!("connect devtools websocket: {e}"))?;
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| e.to_string())?;
        // Sec-WebSocket-Key: 16 random bytes, base64. Entropy quality is
        // not security-critical here (loopback, cache-busting only).
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let mut key_bytes = [0u8; 16];
        for (i, b) in key_bytes.iter_mut().enumerate() {
            *b = ((nonce >> (i % 16 * 4)) ^ (std::process::id() as u128) >> (i % 8)) as u8;
        }
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nUpgrade: websocket\r\n\
             Connection: Upgrade\r\nSec-WebSocket-Key: {}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n",
            base64_encode(&key_bytes)
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|e| e.to_string())?;
        // Read headers byte-wise so no frame bytes are swallowed.
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).map_err(|e| e.to_string())? == 0 {
                return Err("devtools websocket: closed during handshake".to_string());
            }
            head.push(byte[0]);
            if head.len() > 16 * 1024 {
                return Err("devtools websocket: handshake too large".to_string());
            }
        }
        let head = String::from_utf8_lossy(&head);
        if !head.starts_with("HTTP/1.1 101") {
            return Err(format!(
                "devtools websocket handshake failed: {}",
                head.lines().next().unwrap_or("")
            ));
        }
        Ok(Cdp {
            stream,
            next_id: 1,
            read_buf: Vec::new(),
        })
    }

    fn call(
        &mut self,
        method: &str,
        params: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = serde_json::json!({ "id": id, "method": method, "params": params });
        self.send_text(&payload.to_string())?;
        loop {
            let message = self.recv_text()?;
            let value: serde_json::Value = serde_json::from_str(&message)
                .map_err(|e| format!("devtools message parse: {e}"))?;
            if value.get("id").and_then(serde_json::Value::as_u64) != Some(id) {
                continue; // CDP event, not our response.
            }
            if let Some(error) = value.get("error") {
                return Err(format!("{method}: {error}"));
            }
            return Ok(value
                .get("result")
                .cloned()
                .unwrap_or(serde_json::Value::Null));
        }
    }

    fn send_text(&mut self, text: &str) -> Result<(), String> {
        let frame = encode_client_frame(0x1, text.as_bytes());
        self.stream.write_all(&frame).map_err(|e| e.to_string())
    }

    fn recv_text(&mut self) -> Result<String, String> {
        let mut assembled: Vec<u8> = Vec::new();
        loop {
            let (fin, opcode, payload) = self.recv_frame()?;
            match opcode {
                0x0..=0x2 => {
                    assembled.extend_from_slice(&payload);
                    if fin {
                        return String::from_utf8(assembled)
                            .map_err(|e| format!("devtools message utf8: {e}"));
                    }
                }
                0x9 => {
                    // Ping -> pong with the same payload.
                    let frame = encode_client_frame(0xA, &payload);
                    self.stream.write_all(&frame).map_err(|e| e.to_string())?;
                }
                0x8 => return Err("devtools websocket closed by browser".to_string()),
                _ => {}
            }
        }
    }

    fn recv_frame(&mut self) -> Result<(bool, u8, Vec<u8>), String> {
        let header = self.read_exact(2)?;
        let fin = header[0] & 0x80 != 0;
        let opcode = header[0] & 0x0f;
        let masked = header[1] & 0x80 != 0;
        let mut len = u64::from(header[1] & 0x7f);
        if len == 126 {
            let ext = self.read_exact(2)?;
            len = u64::from(u16::from_be_bytes([ext[0], ext[1]]));
        } else if len == 127 {
            let ext = self.read_exact(8)?;
            len = u64::from_be_bytes(ext.try_into().map_err(|_| "frame len".to_string())?);
        }
        if len > 16 * 1024 * 1024 {
            return Err("devtools frame too large".to_string());
        }
        let mask = if masked {
            Some(self.read_exact(4)?)
        } else {
            None
        };
        let mut payload = self.read_exact(len as usize)?;
        if let Some(mask) = mask {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= mask[i % 4];
            }
        }
        Ok((fin, opcode, payload))
    }

    fn read_exact(&mut self, n: usize) -> Result<Vec<u8>, String> {
        while self.read_buf.len() < n {
            let mut chunk = [0u8; 8192];
            let read = self.stream.read(&mut chunk).map_err(|e| e.to_string())?;
            if read == 0 {
                return Err("devtools websocket closed".to_string());
            }
            self.read_buf.extend_from_slice(&chunk[..read]);
        }
        Ok(self.read_buf.drain(..n).collect())
    }
}

fn parse_ws_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("ws://")
        .ok_or_else(|| format!("unsupported devtools url {url:?}"))?;
    let (authority, path) = match rest.split_once('/') {
        Some((a, p)) => (a, format!("/{p}")),
        None => (rest, "/".to_string()),
    };
    let (host, port) = authority
        .rsplit_once(':')
        .ok_or_else(|| format!("devtools url missing port {url:?}"))?;
    let port: u16 = port
        .parse()
        .map_err(|_| format!("devtools url bad port {url:?}"))?;
    Ok((host.to_string(), port, path))
}

/// RFC 6455 client frame: FIN set, payload masked (mandatory for clients).
fn encode_client_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    // Fixed mask is acceptable: masking is cache-poisoning protection,
    // not confidentiality, and this socket is loopback-only.
    const MASK: [u8; 4] = [0x5a, 0x3c, 0x96, 0x69];
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x80 | opcode);
    let len = payload.len();
    if len < 126 {
        frame.push(0x80 | len as u8);
    } else if len <= 0xffff {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(&MASK);
    frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ MASK[i % 4]));
    frame
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, value: &str, domain: &str) -> serde_json::Value {
        serde_json::json!({ "name": name, "value": value, "domain": domain })
    }

    #[test]
    fn cookie_header_requires_session_and_csrf() {
        let only_session = vec![cookie("sessionid", "s", ".fanqienovel.com")];
        assert_eq!(cookie_header_from_cdp(&only_session), None);
        let both = vec![
            cookie("sessionid", "s", ".fanqienovel.com"),
            cookie("passport_csrf_token", "c", "fanqienovel.com"),
            cookie("other", "x", ".example.com"),
            cookie("sessionid", "dup", ".fanqienovel.com"),
        ];
        assert_eq!(
            cookie_header_from_cdp(&both).as_deref(),
            Some("sessionid=s; passport_csrf_token=c")
        );
    }

    #[test]
    fn cookie_header_rejects_unsafe_and_empty() {
        let bad = vec![
            cookie("sessionid", "", ".fanqienovel.com"),
            cookie("passport_csrf_token", "a;b", ".fanqienovel.com"),
            cookie("sid_tt", "ok", ".fanqienovel.com"),
        ];
        // sid_tt counts as session but CSRF value was unsafe -> not ready.
        assert_eq!(cookie_header_from_cdp(&bad), None);
    }

    #[test]
    fn parse_active_port_and_ws_url() {
        assert_eq!(
            parse_active_port("9222\n/devtools/browser/abc\n"),
            Some((9222, "/devtools/browser/abc".to_string()))
        );
        assert_eq!(parse_active_port("nope"), None);
        assert_eq!(
            parse_ws_url("ws://127.0.0.1:9222/devtools/browser/abc").unwrap(),
            (
                "127.0.0.1".to_string(),
                9222,
                "/devtools/browser/abc".to_string()
            )
        );
    }

    #[test]
    fn client_frame_is_masked_and_roundtrips_lengths() {
        for len in [0usize, 5, 125, 126, 1000, 70000] {
            let payload = vec![b'a'; len];
            let frame = encode_client_frame(0x1, &payload);
            assert_eq!(frame[0], 0x81);
            assert!(frame[1] & 0x80 != 0, "client frames must be masked");
            let header_len = match frame[1] & 0x7f {
                126 => 4,
                127 => 10,
                _ => 2,
            };
            let mask = &frame[header_len..header_len + 4];
            let body = &frame[header_len + 4..];
            assert_eq!(body.len(), len);
            assert!(body
                .iter()
                .enumerate()
                .all(|(i, b)| b ^ mask[i % 4] == b'a'));
        }
    }

    #[test]
    fn base64_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
    }

    #[test]
    fn login_job_is_single_flight_and_reports_outcome() {
        let job = LoginJob::default();
        assert_eq!(job.snapshot().state, "idle");
        assert!(job.try_start());
        assert!(
            !job.try_start(),
            "second concurrent capture must be refused"
        );
        assert_eq!(job.snapshot().state, "running");
        job.finish(&Err("boom".to_string()));
        assert_eq!(job.snapshot().state, "failed");
        assert_eq!(job.snapshot().message.as_deref(), Some("boom"));
        assert!(job.try_start(), "slot frees after failure");
        job.finish(&Ok("saved".to_string()));
        assert_eq!(job.snapshot().state, "done");
    }

    #[test]
    fn gui_detection_linux_needs_display() {
        #[cfg(target_os = "linux")]
        {
            assert!(!gui_available_from(false, false));
            assert!(gui_available_from(true, false));
            assert!(gui_available_from(false, true));
        }
        #[cfg(not(target_os = "linux"))]
        assert!(gui_available_from(false, false));
    }

    #[test]
    fn login_url_is_writer_login_page() {
        assert_eq!(LOGIN_URL, "https://fanqienovel.com/main/writer/login");
    }

    #[test]
    fn startup_budget_is_separate_and_longer_than_old_30s() {
        // Regression: 30s port cap killed the window mid-typing.
        assert!(startup_timeout(false) >= Duration::from_secs(120));
        assert!(startup_timeout(true) >= Duration::from_secs(60));
        assert!(startup_timeout(false) > startup_timeout(true));
    }

    #[test]
    fn profile_arg_strips_windows_verbatim_prefix() {
        assert_eq!(
            profile_arg(Path::new(r"\\?\E:\0\data\browser-profile")),
            r"E:\0\data\browser-profile"
        );
        assert_eq!(
            profile_arg(Path::new(r"\\?\UNC\host\share\browser-profile")),
            r"\\host\share\browser-profile"
        );
        assert_eq!(
            profile_arg(Path::new("/tmp/data/browser-profile")),
            "/tmp/data/browser-profile"
        );
    }

    #[test]
    fn stale_profile_pid_parsing_and_browser_name_guard() {
        assert_eq!(parse_pid(" 20876\n"), Some(20876));
        assert_eq!(parse_pid("nope"), None);
        assert_eq!(parse_singleton_lock_target("myhost-20876"), Some(20876));
        assert_eq!(parse_singleton_lock_target("myhost"), None);
        assert!(is_browser_process_name("chrome.exe"));
        assert!(is_browser_process_name("msedge.exe"));
        assert!(is_browser_process_name("/usr/bin/chromium"));
        assert!(!is_browser_process_name("fqapi-server"));
        assert!(!is_browser_process_name("notepad.exe"));
    }

    #[test]
    fn login_args_parse_and_bounds() {
        let opts =
            parse_login_args(["--data-dir", "d", "--renew"].map(String::from), |_| None).unwrap();
        assert_eq!(opts.data_dir, PathBuf::from("d"));
        assert!(opts.renew);
        assert_eq!(opts.timeout, Duration::from_secs(60));
        assert!(parse_login_args(["--timeout-secs", "5"].map(String::from), |_| None).is_err());
        assert!(parse_login_args(["--nope"].map(String::from), |_| None).is_err());
    }
}
