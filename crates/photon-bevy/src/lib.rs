#![recursion_limit = "256"]
//! Library half of the Elementium app: the parts that tests drive without starting Bevy.

pub mod assembly;
pub mod call;
pub mod client_bridge;
pub mod core_events;
pub use photon_native::diagnostics_buffer;
pub use photon_native::diagnostics_export;
pub use photon_core::client_port;
pub mod frontend;
pub use photon_native::logging;
pub mod network;
pub mod notifications;
pub mod obs;
#[cfg(all(feature = "otlp", not(target_arch = "wasm32")))]
pub use photon_native::otlp;
pub mod platform;
pub mod redraw;
pub mod runtime;
pub use photon_core::session_meta;
pub mod settings;
pub mod share;
pub mod sounds;
#[cfg(feature = "test-control")]
pub mod test_control;
pub mod ui;
pub use platform::tracing_setup;
pub mod xr;
