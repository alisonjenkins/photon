//! Whether Photon can open windows beside its main one.

/// A page in a browser has one window: a second one gets no picture there and ends the app. So
/// what opens one is left out where this is false.
pub const POSSIBLE: bool = !cfg!(target_arch = "wasm32");
