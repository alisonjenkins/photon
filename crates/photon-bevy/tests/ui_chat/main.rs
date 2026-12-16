//! US1 in the 3D interface, headless, against the client fake: sign in, see the rooms, select
//! one, and the open-room request reaches the client. No window, no GPU, no homeserver.
//!
//! One module per feature, so a feature's tests land in their own file. Shared imports and
//! helpers are in `support`.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

mod support;

mod basics;
mod composer;
mod focus;
mod older_history;
mod read_receipts;
mod shortcuts;
mod sign_in_form;
mod sso;
mod threads;
mod timeline_rows;
mod timeline_sending;
