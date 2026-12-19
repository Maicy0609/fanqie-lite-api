// fqapi_core - the Rust core for fanqie-api-collection.
//
// Ported from `fqapp/rust` (now ch6vip/novel-sound, GPL-3.0); the frozen
// upstream baseline is 11f463a9. Most files are byte-identical, with the
// registered deviations and local-only files listed in docs/UPSTREAM.md.
// This file keeps its upstream
// shape (`//` comments, no inner crate docs) so it stays diffable against the
// original.
//
// Layering:
//   runtime   - process-wide core state: init/shutdown, cancellation, deadlines
//   dispatch  - the single request dispatcher (HTTP-shaped: Request -> Response)
//   endpoints - route table and business handlers
//   upstream  - signed HTTP access, device rotation, DH/CM key exchange
//   device    - persistent device pool + registration
//   sign      - request signing primitives

// rustls 0.23.48+ deprecates the ring provider for lacking post-quantum
// algorithms. Ring is a deliberate choice here (no PQ key share is offered
// upstream either), so silence that one deprecation crate-wide instead of
// touching byte-identical call sites.
#![allow(deprecated)]

pub mod config;
pub mod core_log;
pub mod crypto;
pub mod device;
pub mod dispatch;
pub mod endpoints;
pub mod error;
pub mod filter;
pub mod json;
mod network;
pub mod runtime;
pub mod server;
pub mod sign;
pub mod static_files;
pub mod timeutil;
pub mod upstream;
