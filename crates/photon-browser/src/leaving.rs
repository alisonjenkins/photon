//! Asking the user before the page goes away.

use wasm_bindgen::JsCast as _;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::Closure;
use web_sys::Event;

/// Have the browser ask before the page is closed, reloaded or left while `busy` says so.
///
/// The words are the browser's own, and it asks only once the user has used the page. This
/// holds for as long as the page does.
///
/// # Errors
/// The browser's error value.
pub fn ask_while(busy: impl Fn() -> bool + 'static) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let leaving = Closure::<dyn Fn(Event)>::new(move |event: Event| {
        if busy() {
            event.prevent_default();
        }
    });
    window.add_event_listener_with_callback("beforeunload", leaving.as_ref().unchecked_ref())?;
    leaving.forget();
    Ok(())
}
