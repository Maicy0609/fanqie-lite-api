//! Playback door health and identity-rotation pacing.
//!
//! Ported from `N3urda/hongguoTV` (`kotlin-tv/core/.../PlaybackRoutes.kt` and
//! the `streamLadder` ladder): every playback door keeps its own health entry,
//! an empty HTTP 200 body parks that door for [EMPTY_COOLDOWN], non-empty
//! failures park it for [ERROR_COOLDOWN], and consecutive all-empty rounds
//! eventually justify one anonymous-identity rotation.
//!
//! State is process-wide, monotonic-clock based, and stores only door/host
//! labels plus timestamps: no request parameters, identities, addresses or
//! response bytes. Callers that need deterministic behaviour pass their own
//! `now_ms`; nothing reads a wall clock.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// An empty body parks a door long enough that a retry loop cannot hammer it.
pub(crate) const EMPTY_COOLDOWN: Duration = Duration::from_secs(30);
/// A non-empty, non-auth failure (timeout, 5xx, unverified host) parks it briefly.
pub(crate) const ERROR_COOLDOWN: Duration = Duration::from_secs(5);
/// After a rotation that still produced empty models, wait this long before
/// rotating again: a replacement identity is scarce and worth reusing.
pub(crate) const ROTATE_COOLDOWN_SETTLED: Duration = Duration::from_secs(30);
/// After a rotation that could not even register, retry sooner.
pub(crate) const ROTATE_COOLDOWN_FAILED: Duration = Duration::from_secs(5);
/// Consecutive all-empty rounds before a foreground request rotates identity.
pub(crate) const EMPTY_ROTATE_ROUNDS: u32 = 2;

/// The v5 signed player door (single host, the one the app ships).
pub(crate) const V5_PLAYER_HOST: &str = "https://api5-normal-sinfonlinea.fqnovel.com";
/// +217 tries the `c` host before `a` (the table and the tag test both
/// flipped); with `a` first the ladder spent its budget before reaching `c`.
pub(crate) const VIDEO_MODEL_HOSTS: [&str; 2] = [
    "https://api5-normal-sinfonlinec.fqnovel.com",
    "https://api5-normal-sinfonlinea.fqnovel.com",
];
/// The signed `GET video_tab` fallback door.
///
/// The `hl`/`lf` hosts were dropped: on-device sampling showed every host
/// answering `HTTP 200` with zero bytes, so the extra hosts only added latency.
pub(crate) const VIDEO_TAB_HOSTS: [&str; 1] = ["https://api5-normal-sinfonlineb.fqnovel.com"];

/// Which upstream door a route addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Door {
    /// The enhanced anonymous V5 door registered with the mini-reel device
    /// profile and signed with the full Medusa/Gorgon envelope.
    AnonymousV5,
    /// `POST /novel/player/multi_video_model/player/v1` with the v5 signature.
    V5Player,
    /// `POST /novel/player/multi_video_model/v1/`, the official single-episode door,
    /// also signed with the v5 player envelope.
    VideoModel,
    /// `GET /reading/bookapi/video_tab/multi_video_model/v1/` signed with the
    /// regular request signer; the official app keeps this path.
    VideoTab,
}

/// One independently-tracked playback route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Route {
    pub door: Door,
    /// Index into the door's host table.
    pub host_index: u8,
}

impl Route {
    pub fn host(self) -> &'static str {
        match self.door {
            Door::AnonymousV5 => V5_PLAYER_HOST,
            Door::V5Player => V5_PLAYER_HOST,
            Door::VideoModel => VIDEO_MODEL_HOSTS
                .get(self.host_index as usize)
                .copied()
                .unwrap_or(VIDEO_MODEL_HOSTS[0]),
            Door::VideoTab => VIDEO_TAB_HOSTS
                .get(self.host_index as usize)
                .copied()
                .unwrap_or(VIDEO_TAB_HOSTS[0]),
        }
    }

    /// Short label for diagnostics; hosts themselves are not logged.
    pub fn tag(self) -> &'static str {
        match self.door {
            Door::AnonymousV5 => "anon",
            Door::V5Player => "v5",
            Door::VideoModel if self.host_index == 0 => "model-c",
            Door::VideoModel => "model-a",
            Door::VideoTab => "tab-b",
        }
    }
}

/// Every route the playback chain may use, in preference order.
pub(crate) fn routes() -> Vec<Route> {
    let mut all = vec![
        Route {
            door: Door::AnonymousV5,
            host_index: 0,
        },
        Route {
            door: Door::V5Player,
            host_index: 0,
        },
    ];
    all.extend((0..VIDEO_MODEL_HOSTS.len()).map(|index| Route {
        door: Door::VideoModel,
        host_index: index as u8,
    }));
    all.extend((0..VIDEO_TAB_HOSTS.len()).map(|index| Route {
        door: Door::VideoTab,
        host_index: index as u8,
    }));
    all
}

#[derive(Debug, Clone, Copy, Default)]
struct Health {
    last_success_ms: Option<u64>,
    blocked_until_ms: u64,
    empty: bool,
}

/// Process-wide playback health plus identity-rotation pacing.
#[derive(Debug, Default)]
pub(crate) struct PlaybackRouteState {
    health: HashMap<Route, Health>,
    empty_rounds: u32,
    last_rotate_ms: Option<u64>,
    rotate_result: Option<bool>,
    rotations: u32,
}

impl PlaybackRouteState {
    /// Healthy routes first, blocked ones skipped entirely.
    ///
    /// A speculative (prefetch) caller never probes a cooling route: background
    /// work must not spend the failure budget the foreground needs.
    pub fn plan(&self, now_ms: u64, speculative: bool) -> Vec<Route> {
        let all = routes();
        let mut available: Vec<Route> = all
            .iter()
            .copied()
            .filter(|route| self.health_for(*route).blocked_until_ms <= now_ms)
            .collect();
        available.sort_by(|a, b| {
            self.health_for(*b)
                .last_success_ms
                .cmp(&self.health_for(*a).last_success_ms)
        });
        if speculative {
            return available.into_iter().take(1).collect();
        }
        if available.is_empty() {
            let mut cooling = all;
            cooling.sort_by_key(|route| self.health_for(*route).blocked_until_ms);
            return cooling;
        }
        available
    }

    fn health_for(&self, route: Route) -> Health {
        self.health.get(&route).copied().unwrap_or_default()
    }

    /// True while this door is parked by a cooldown.
    pub fn parked(&self, route: Route, now_ms: u64) -> bool {
        self.health_for(route).blocked_until_ms > now_ms
    }

    /// Every route is parked because of an empty body.
    pub fn exhausted(&self, now_ms: u64) -> bool {
        routes().iter().all(|route| {
            let health = self.health_for(*route);
            health.empty && health.blocked_until_ms > now_ms
        })
    }

    pub fn success(&mut self, route: Route, now_ms: u64) {
        let health = self.health.entry(route).or_default();
        health.last_success_ms = Some(now_ms);
        health.blocked_until_ms = 0;
        health.empty = false;
    }

    pub fn failed(&mut self, route: Route, now_ms: u64, empty: bool) {
        let cooldown = if empty {
            EMPTY_COOLDOWN
        } else {
            ERROR_COOLDOWN
        };
        let health = self.health.entry(route).or_default();
        health.blocked_until_ms = now_ms.saturating_add(cooldown.as_millis() as u64);
        health.empty = empty;
    }

    /// One completed round: did *every* attempt end in an empty body?
    pub fn note_round(&mut self, all_empty: bool) {
        if all_empty {
            self.empty_rounds = self.empty_rounds.saturating_add(1);
        } else {
            self.empty_rounds = 0;
        }
    }

    pub fn empty_rounds(&self) -> u32 {
        self.empty_rounds
    }

    /// Rotation pacing alone: a foreground caller, and a previous rotation that
    /// has settled. Independent of the empty streak so an in-round bail-out can
    /// reuse it.
    pub fn rotation_paced(&self, now_ms: u64, speculative: bool) -> bool {
        if speculative {
            return false;
        }
        let cooldown = match self.rotate_result {
            Some(false) => ROTATE_COOLDOWN_FAILED,
            _ => ROTATE_COOLDOWN_SETTLED,
        };
        match self.last_rotate_ms {
            None => true,
            Some(last) => now_ms.saturating_sub(last) >= cooldown.as_millis() as u64,
        }
    }

    /// A foreground request may rotate identity when the empty streak is long
    /// enough and the previous rotation has settled.
    pub fn rotate_due(&self, now_ms: u64, speculative: bool) -> bool {
        self.empty_rounds >= EMPTY_ROTATE_ROUNDS && self.rotation_paced(now_ms, speculative)
    }

    pub fn note_rotate(&mut self, now_ms: u64, registered: bool) {
        self.last_rotate_ms = Some(now_ms);
        self.rotate_result = Some(registered);
        if registered {
            self.rotations = self.rotations.saturating_add(1);
        }
    }

    pub fn rotations(&self) -> u32 {
        self.rotations
    }
}

fn state() -> &'static Mutex<PlaybackRouteState> {
    static STATE: OnceLock<Mutex<PlaybackRouteState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(PlaybackRouteState::default()))
}

fn process_start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// Base value of the deterministic test clock; far enough from zero that a
/// default `blocked_until_ms` of 0 always reads as "not parked".
const TEST_CLOCK_BASE_MS: u64 = 1_000_000;
/// Deterministic clock for integration tests, `u64::MAX` while disabled.
///
/// When enabled, every read advances the clock by exactly one millisecond.
/// That preserves the failure ordering the cooling-door plan sorts by, while
/// making cooldown expiry independent of how long the host actually takes
/// between two requests - the load sensitivity that made the recovery
/// scenarios flaky. Production never enables it.
static TEST_CLOCK_MS: AtomicU64 = AtomicU64::new(u64::MAX);

/// Monotonic milliseconds since this process started; never a wall clock.
pub(crate) fn now_ms() -> u64 {
    let test_now = TEST_CLOCK_MS.load(Ordering::SeqCst);
    if test_now != u64::MAX {
        return TEST_CLOCK_MS.fetch_add(1, Ordering::SeqCst);
    }
    process_start().elapsed().as_millis() as u64
}

/// Switches [`now_ms`] to the deterministic test clock.
///
/// Exposed for integration tests; production never calls it, so the shipped
/// behaviour stays on the real monotonic clock.
#[doc(hidden)]
pub fn use_deterministic_clock_for_tests() {
    TEST_CLOCK_MS.store(TEST_CLOCK_BASE_MS, Ordering::SeqCst);
}

/// Runs `f` against the shared state.
pub(crate) fn with_state<R>(f: impl FnOnce(&mut PlaybackRouteState) -> R) -> R {
    let mut guard = state().lock().unwrap_or_else(|error| error.into_inner());
    f(&mut guard)
}

/// Clears all health and pacing state.
///
/// Exposed for integration tests so one scenario cannot inherit another's
/// cooldowns; production never calls it.
#[doc(hidden)]
pub fn reset_state_for_tests() {
    with_state(|state| *state = PlaybackRouteState::default());
    // Re-base the deterministic clock too, so each scenario starts from the
    // same timestamps regardless of how many reads the previous one made.
    if TEST_CLOCK_MS.load(Ordering::SeqCst) != u64::MAX {
        TEST_CLOCK_MS.store(TEST_CLOCK_BASE_MS, Ordering::SeqCst);
    }
}

/// One playback door's current state, as `/metrics` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoorStatus {
    /// `Debug` form of the door enum, so a new door shows up here without
    /// touching this function.
    pub door: String,
    pub host: &'static str,
    /// Parked by a cooldown right now.
    pub blocked: bool,
    /// The last answer from this door was an empty body.
    pub empty: bool,
    /// How long ago this door last succeeded, if it ever has.
    pub last_success_age_ms: Option<u64>,
}

/// A read-only snapshot of every playback route, including untouched ones.
///
/// `/metrics` is the only caller. Iterating `routes()` rather than the health
/// map means a door that has never been probed still appears, as healthy -
/// otherwise a freshly started process would report an empty door list and look
/// like every door had failed. The state lock is held only for the copy.
pub fn door_snapshot() -> Vec<DoorStatus> {
    let now = now_ms();
    with_state(|state| {
        let mut rows: Vec<DoorStatus> = routes()
            .into_iter()
            .map(|route| {
                let health = state.health_for(route);
                DoorStatus {
                    door: format!("{:?}", route.door),
                    host: route.host(),
                    blocked: health.blocked_until_ms > now,
                    empty: health.empty,
                    last_success_age_ms: health.last_success_ms.map(|ms| now.saturating_sub(ms)),
                }
            })
            .collect();
        rows.sort_by(|a, b| (a.door.as_str(), a.host).cmp(&(b.door.as_str(), b.host)));
        rows
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(duration: Duration) -> u64 {
        duration.as_millis() as u64
    }

    #[test]
    fn empty_body_parks_a_door_for_thirty_seconds_and_success_clears_it() {
        let mut state = PlaybackRouteState::default();
        let v5 = routes()[0];
        state.failed(v5, 1_000, true);
        assert!(!state
            .plan(1_000 + ms(EMPTY_COOLDOWN) - 1, false)
            .contains(&v5));
        assert!(state.plan(1_000 + ms(EMPTY_COOLDOWN), false).contains(&v5));
        state.success(v5, 2_000);
        let health = state.health_for(v5);
        assert_eq!(health.blocked_until_ms, 0);
        assert!(!health.empty);
        // The successful door is offered first.
        assert_eq!(state.plan(3_000, false).first(), Some(&v5));
    }

    #[test]
    fn non_empty_failures_only_park_a_door_briefly() {
        let mut state = PlaybackRouteState::default();
        let tab = Route {
            door: Door::VideoTab,
            host_index: 0,
        };
        state.failed(tab, 10_000, false);
        assert!(!state.plan(10_000, false).contains(&tab));
        assert!(state
            .plan(10_000 + ms(ERROR_COOLDOWN), false)
            .contains(&tab));
        // A briefly-parked door is not "exhausted": only empty bodies are.
        assert!(!state.exhausted(10_000));
    }

    #[test]
    fn speculative_planning_never_probes_a_cooling_door() {
        let mut state = PlaybackRouteState::default();
        for route in routes() {
            state.failed(route, 0, true);
        }
        assert!(state.plan(1, true).is_empty());
        let cooling = state.plan(1, false);
        assert_eq!(cooling.len(), routes().len());
        assert_eq!(cooling, routes());
        assert!(state.exhausted(1));
    }

    #[test]
    fn a_foreground_plan_orders_cooling_doors_by_recovery_time() {
        let mut state = PlaybackRouteState::default();
        let all = routes();
        for (index, route) in all.iter().enumerate() {
            let failed_at = if index == all.len() - 1 {
                0
            } else {
                5_000 + index as u64 * 1_000
            };
            state.failed(*route, failed_at, true);
        }
        let mut expected = vec![*all.last().unwrap()];
        expected.extend_from_slice(&all[..all.len() - 1]);
        assert_eq!(state.plan(8_000, false), expected);
    }

    #[test]
    fn exhausted_needs_every_door_empty_and_blocked() {
        let mut state = PlaybackRouteState::default();
        let all = routes();
        for route in &all[..all.len() - 1] {
            state.failed(*route, 0, true);
        }
        assert!(!state.exhausted(1));
        state.failed(*all.last().unwrap(), 0, true);
        assert!(state.exhausted(1));
    }

    #[test]
    fn rotation_needs_two_empty_rounds_and_a_foreground_caller() {
        let mut state = PlaybackRouteState::default();
        state.note_round(true);
        assert!(
            !state.rotate_due(1_000, false),
            "one empty round is not enough"
        );
        assert!(!state.rotate_due(1_000, true), "prefetch must never rotate");
        state.note_round(true);
        assert!(state.rotate_due(1_000, false));
        // A non-empty round resets the streak.
        state.note_round(false);
        assert_eq!(state.empty_rounds(), 0);
        assert!(!state.rotate_due(1_000, false));
    }

    #[test]
    fn a_settled_rotation_costs_thirty_seconds_and_a_failed_one_five() {
        let mut state = PlaybackRouteState::default();
        state.note_round(true);
        state.note_round(true);

        state.note_rotate(5_000, false);
        assert!(!state.rotate_due(5_000 + ms(ROTATE_COOLDOWN_FAILED) - 1, false));
        assert!(state.rotate_due(5_000 + ms(ROTATE_COOLDOWN_FAILED), false));
        assert_eq!(state.rotations(), 0);

        state.note_rotate(20_000, true);
        assert!(!state.rotate_due(20_000 + ms(ROTATE_COOLDOWN_SETTLED) - 1, false));
        assert!(state.rotate_due(20_000 + ms(ROTATE_COOLDOWN_SETTLED), false));
        assert_eq!(state.rotations(), 1);
    }

    #[test]
    fn pacing_alone_blocks_a_second_in_round_rotation() {
        // A fully parked round may rotate on its own, but never twice inside the
        // cooldown: the pool is bounded, so identity churn has to stay rare.
        let mut state = PlaybackRouteState::default();
        state.note_rotate(1_000, true);
        assert!(!state.rotation_paced(1_000, false));
        assert!(!state.rotation_paced(1_000 + ms(ROTATE_COOLDOWN_SETTLED) - 1, false));
        assert!(state.rotation_paced(1_000 + ms(ROTATE_COOLDOWN_SETTLED), false));
        assert!(!state.rotation_paced(9_999_999, true));
    }

    #[test]
    fn a_door_is_parked_exactly_until_its_cooldown_lapses() {
        let mut state = PlaybackRouteState::default();
        let v5 = routes()[0];
        assert!(!state.parked(v5, 1_000));
        state.failed(v5, 1_000, true);
        assert!(state.parked(v5, 1_001));
        assert!(!state.parked(v5, 1_000 + ms(EMPTY_COOLDOWN)));
    }

    #[test]
    fn route_tags_stay_short_and_address_free() {
        let tags: Vec<&str> = routes().iter().map(|route| route.tag()).collect();
        assert_eq!(tags, vec!["anon", "v5", "model-c", "model-a", "tab-b"]);
        assert_ne!(routes()[2].host(), routes()[3].host());
        assert!(tags.iter().all(|tag| !tag.contains("fqnovel")));
        assert!(routes()
            .iter()
            .all(|route| route.host().starts_with("https://api5-normal-")));
    }

    #[test]
    fn the_snapshot_lists_every_door_even_when_none_was_probed() {
        let rows = door_snapshot();
        assert_eq!(
            rows.len(),
            routes().len(),
            "every route must appear, probed or not"
        );
        assert!(rows.iter().all(|row| !row.host.is_empty()));
        assert!(rows.iter().all(|row| !row.door.is_empty()));
        // Deliberately no "all healthy" assertion: the state is process-wide and
        // the tests in `endpoints::video` park doors on it from parallel
        // threads, so cleanliness cannot be asserted here. What matters is that
        // the snapshot never omits a route - an empty door list would read as
        // "every door failed". The parked case is covered below.
    }

    #[test]
    fn the_snapshot_reports_a_parked_door() {
        reset_state_for_tests();
        let v5 = routes()[0];
        with_state(|state| state.failed(v5, now_ms(), true));

        let rows = door_snapshot();
        let row = rows
            .iter()
            .find(|row| row.door == format!("{:?}", v5.door) && row.host == v5.host())
            .expect("the parked door is in the snapshot");
        assert!(
            row.blocked,
            "a door inside its cooldown must read as blocked"
        );
        reset_state_for_tests();
    }
}
