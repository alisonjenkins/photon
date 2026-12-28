#![cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "the browser's ports are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
//! Native `MatrixRTC` signalling. The wire shapes are in
//! `specs/009-standalone-3d-rewrite/contracts/matrixrtc-wire.md`.

pub mod call_lock;
pub mod delayed_leave;
pub mod direct_word;
pub mod http;
pub mod keys;
pub mod membership;
pub mod membership_send;
pub mod namespace;
pub mod peer_word;
pub mod quick_keys;
pub mod screen_control;
pub mod sfu_grant;
pub mod sfu_plan;
pub mod share_mark;
pub mod to_device;
pub mod topic;
pub mod transports;
pub mod watch_word;
