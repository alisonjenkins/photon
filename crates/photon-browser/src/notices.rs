//! Notifications from a page, and the browser's leave to show them.

use std::cell::RefCell;
use std::collections::VecDeque;

use wasm_bindgen::JsCast as _;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::Notification;
use web_sys::NotificationOptions;
use web_sys::NotificationPermission;

/// How many notifications can still be clicked. Older ones only close.
const CLICKABLE: usize = 16;

/// A notification and what a click on it does.
type Shown = (Notification, Closure<dyn FnMut()>);

thread_local! {
    /// The browser does not say when one is gone from its list, so the newest are kept.
    static SHOWN: RefCell<VecDeque<Shown>> = const { RefCell::new(VecDeque::new()) };
}

/// Whether the browser lets this page show notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    Given,
    Refused,
    /// The user has not been asked, or closed the question.
    NotAsked,
}

/// Whether the browser lets this page show notifications. A page it offers none is refused.
#[must_use]
pub fn leave() -> Leave {
    let offered = web_sys::window()
        .is_some_and(|window| js_sys::Reflect::has(&window, &"Notification".into()) == Ok(true));
    if !offered {
        return Leave::Refused;
    }
    match Notification::permission() {
        NotificationPermission::Granted => Leave::Given,
        NotificationPermission::Default => Leave::NotAsked,
        _ => Leave::Refused,
    }
}

/// Have the browser ask the user for its leave. It may ask only just after a click, or not at
/// all.
///
/// # Errors
/// The browser's error value.
pub async fn ask() -> Result<Leave, JsValue> {
    JsFuture::from(Notification::request_permission()?).await?;
    Ok(leave())
}

/// Show a notification. A click on it brings the page to the front and runs `clicked`.
///
/// # Errors
/// The browser's error value, such as where only a service worker may show one.
pub fn show(title: &str, body: &str, clicked: impl Fn() + 'static) -> Result<(), JsValue> {
    let options = NotificationOptions::new();
    options.set_body(body);
    // Photon plays its own sound, by its own settings.
    options.set_silent(Some(true));
    let notification = Notification::new_with_options(title, &options)?;
    let clicked_one = notification.clone();
    let on_click = Closure::<dyn FnMut()>::new(move || {
        if let Some(window) = web_sys::window() {
            let _ = window.focus();
        }
        clicked_one.close();
        clicked();
    });
    notification.set_onclick(Some(on_click.as_ref().unchecked_ref()));
    SHOWN.with_borrow_mut(|shown| {
        shown.push_back((notification, on_click));
        if shown.len() > CLICKABLE
            && let Some((oldest, _)) = shown.pop_front()
        {
            oldest.set_onclick(None);
        }
    });
    Ok(())
}
