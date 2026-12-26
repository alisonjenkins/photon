//! Typing in a page that is one canvas.
//!
//! A browser gives a canvas single key presses only. The keyboard on a phone's screen comes up
//! for nothing but a text field, and so do the ways to type Japanese, or an accent by itself.
//! So while the app wants text, a hidden field has the page's focus. What the field is given
//! is told to the canvas as key presses, which the app reads as ever.
//!
//! The patched `iced_winit` says on the canvas when text is wanted: see `vendor/README.md`.

pub mod text;

#[cfg(target_arch = "wasm32")]
mod field;

#[cfg(target_arch = "wasm32")]
pub use field::install;
