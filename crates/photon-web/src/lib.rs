//! The browser back-end every Photon GUI builds the same way (spec 017, T075).
//!
//! The native side has `photon-native`; this is its browser counterpart, written once so the
//! Bevy and iced browser builds wire the same client, secret store and calls. It names no GUI
//! toolkit (`scripts/check-crate-boundaries.sh` refuses `bevy`, `winit`, `iced` and `wgpu`
//! here).
//!
//! - [`client::WebClientPort`] keeps the real client on the page's one thread and hands a
//!   `Send + Sync` [`ClientPort`](photon_core::client_port::ClientPort) to the GUI.
//! - [`secrets`] is the `IndexedDB` secret store sealed under a passphrase, and the vault the
//!   passphrase gate opens it through.
//! - [`calls::WebCallBuilder`] runs a call on the client's thread over the browser's media.
//! - [`alerts`] shows notifications as the browser's own.
//! - [`voice`] turns the voice choices into the browser's own microphone processing.
//! - [`wire`] puts them together over the default store.
//!
//! The crate is empty on every target but `wasm32`.

#![cfg(target_arch = "wasm32")]

pub mod alerts;
pub mod calls;
pub mod client;
pub mod secrets;
pub mod voice;
pub mod wire;
