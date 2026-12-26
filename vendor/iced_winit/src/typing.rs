//! Photon change: telling a page when the app wants text, and where.
//!
//! winit's web back-end does nothing with that, so no keyboard came up on a phone. Photon's page
//! listens for it in `photon-browser/src/typing.rs`.
use crate::core::Rectangle;
use crate::core::input_method::Purpose;
use winit::window::Window;

/// `at` is the text cursor in the window's own pixels, or `None` when no text is wanted.
#[cfg(target_arch = "wasm32")]
pub fn wanted(window: &Window, at: Option<(Rectangle, Purpose)>) {
    use winit::platform::web::WindowExtWebSys;

    let Some(canvas) = window.canvas() else {
        return;
    };

    let told = match at {
        Some((cursor, purpose)) => {
            let scale = window.scale_factor() as f32;
            let kind = match purpose {
                Purpose::Secure => "secret",
                Purpose::Normal | Purpose::Terminal => "text",
            };

            canvas.set_attribute(
                "data-typing",
                &format!(
                    "{kind} {} {} {}",
                    cursor.x / scale,
                    cursor.y / scale,
                    cursor.height / scale
                ),
            )
        }
        None => canvas.remove_attribute("data-typing"),
    };

    if told.is_ok()
        && let Ok(event) = web_sys::Event::new("photon-typing")
    {
        let _ = canvas.dispatch_event(&event);
    }
}

/// Elsewhere winit tells the window system.
#[cfg(not(target_arch = "wasm32"))]
pub fn wanted(_window: &Window, _at: Option<(Rectangle, Purpose)>) {}
