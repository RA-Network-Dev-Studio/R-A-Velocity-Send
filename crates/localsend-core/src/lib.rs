//! Headless LocalSend library.
//!
//! The protocol modules (`crypto`, `discovery`, `http`, `model`, `multicast`,
//! `util`, `webrtc`) come from the upstream `packages/core` crate. The modules a
//! UI talks to (`engine`, `settings`, `identity`, `storage`, `paths`) replace
//! what the Flutter app did in Dart.

#[cfg(feature = "crypto")]
pub mod crypto;
#[cfg(feature = "discovery")]
pub mod discovery;
#[cfg(feature = "http")]
pub mod http;
pub mod model;
#[cfg(feature = "multicast")]
pub mod multicast;
pub mod util;
#[cfg(feature = "webrtc-signaling")]
pub mod webrtc;

#[cfg(feature = "discovery")]
pub mod engine;
#[cfg(feature = "http")]
pub mod identity;
pub mod install;
pub mod paths;
pub mod settings;
pub mod storage;

#[cfg(feature = "http")]
pub use reqwest;
pub use serde_json;
