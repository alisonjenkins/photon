//! Photon change: asking a window for a redraw, which in a browser waits for the one asked for
//! already.
//!
//! winit's web back-end drops the animation frame that is waiting and asks for a new one each
//! time. Asked again in every frame, as while two videos play, the window was never drawn.
use winit::window::Window;
use winit::window::WindowId;

#[cfg(target_arch = "wasm32")]
thread_local! {
    /// The windows whose redraw is on its way.
    static WAITING: std::cell::RefCell<std::collections::HashSet<WindowId>> =
        std::cell::RefCell::default();
}

/// Ask for `window` to be redrawn.
pub fn request(window: &Window) {
    #[cfg(target_arch = "wasm32")]
    if !WAITING.with_borrow_mut(|waiting| waiting.insert(window.id())) {
        return;
    }

    window.request_redraw();
}

/// The redraw of `window` has come, so the next request asks again.
pub fn came(window: WindowId) {
    #[cfg(target_arch = "wasm32")]
    let _ = WAITING.with_borrow_mut(|waiting| waiting.remove(&window));

    #[cfg(not(target_arch = "wasm32"))]
    let _ = window;
}
