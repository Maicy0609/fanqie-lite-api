//! HTTP front end for `fqapi_core`.
//!
//! The core owns routing, signing, the device pool and decryption; this crate
//! owns the transport concerns a public listener needs and the loopback
//! adapter (`fqapi_core::server`) deliberately does not have: bearer
//! authentication, CORS, a concurrency gate, request deadlines and graceful
//! shutdown.
//!
//! Most paths keep the upstream `/api/v1/*` shape, but authentication, media
//! URLs, account routes and some normalised fields still need client-side
//! adaptation; see `docs/API.md`.

#![warn(
    clippy::redundant_closure_for_method_calls,
    clippy::map_unwrap_or,
    clippy::manual_let_else,
    clippy::redundant_else,
    clippy::match_same_arms,
    clippy::single_match_else,
    clippy::uninlined_format_args,
    clippy::redundant_clone,
    clippy::cloned_instead_of_copied,
    clippy::filter_map_next,
    clippy::needless_pass_by_value,
    clippy::manual_string_new
)]
pub mod admin;
pub mod auth;
pub mod capabilities;
pub mod cdp_login;
pub mod config;
pub mod cookie_store;
pub mod health;
pub mod history;
pub mod http;
pub mod metrics;
pub mod poolkey;
pub mod tokens;
