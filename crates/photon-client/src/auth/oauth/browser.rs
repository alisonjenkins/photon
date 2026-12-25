//! The browser build's sign-in: the authorization page in a pop-up, its redirect posted back.
//!
//! The pop-up is opened as soon as the authorization URL is ready, which is a moment after the
//! user's click: browsers let a page open one within a few seconds of a click, so this is not
//! blocked in practice. If it is, the sign-in fails with [`OAuthSignInError::PopupBlocked`]
//! rather than waiting. Closing the pop-up ends the sign-in with
//! [`OAuthSignInError::WindowClosed`] at once, not after the timeout.
//!
//! The redirect never crosses the network to this page: `sso-callback.html` (same origin) posts
//! its own address to its opener and closes. Only a message from this page's origin carrying
//! this sign-in's `state` is believed ([`page_redirect::accepted_callback`]).

use std::cell::RefCell;
use std::rc::Rc;

use photon_platform::SecretStore;
use futures_channel::oneshot;
use matrix_sdk::authentication::oauth::registration::ApplicationType;
use url::Url;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::OAuthSignInRequest;
use super::flow::{self, Registration};
use crate::Connection;
use crate::auth::page_redirect;
use crate::error::OAuthSignInError;
use crate::{CorrelationId, SignedIn, StoreLocation};

/// How often to look whether the user closed the pop-up, in milliseconds.
const CLOSED_CHECK_MS: i32 = 500;

/// The pop-up's window name and size, as `window.open` takes them.
const POPUP_NAME: &str = "photon-sign-in";
const POPUP_FEATURES: &str = "popup,width=520,height=720";

#[allow(
    clippy::future_not_send,
    reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
)]
pub(super) async fn sign_in(
    connection: &Connection,
    request: &OAuthSignInRequest<'_>,
    secrets: &dyn SecretStore,
    store: &StoreLocation,
    session_id: CorrelationId,
) -> Result<SignedIn, OAuthSignInError> {
    let window = web_sys::window().ok_or(OAuthSignInError::Unsupported)?;
    let location = window.location();
    let page = location.href().unwrap_or_default();
    let (client_uri, redirect_uri) =
        page_redirect::page_urls(&page).map_err(|source| OAuthSignInError::ClientUri {
            value: page.clone(),
            source,
        })?;
    let origin = location.origin().unwrap_or_default();
    let pending = flow::start(
        connection,
        Registration {
            homeserver: request.homeserver,
            kind: ApplicationType::Web,
            redirect_uri: redirect_uri.clone(),
            client_uri,
            client_name: request.client_name,
            create_account: request.create_account,
        },
        store,
    )
    .await?;
    let redirect = wait_in_popup(
        &window,
        &pending.authorization.url,
        Expected {
            origin,
            redirect_uri,
            state: pending.authorization.state.secret().to_owned(),
        },
        request.timeout,
    )
    .await;
    flow::finish(pending, redirect, request.homeserver, secrets, session_id).await
}

/// What a believable callback message looks like.
struct Expected {
    origin: String,
    redirect_uri: Url,
    state: String,
}

type Outcome = Result<Url, OAuthSignInError>;

/// The one sender of the outcome, taken by whichever of the message, the closed check or the
/// timeout comes first.
type Slot = Rc<RefCell<Option<oneshot::Sender<Outcome>>>>;

fn settle(slot: &Slot, outcome: Outcome) {
    if let Some(sender) = slot.borrow_mut().take() {
        let _ = sender.send(outcome);
    }
}

async fn wait_in_popup(
    window: &web_sys::Window,
    url: &Url,
    expected: Expected,
    timeout: std::time::Duration,
) -> Outcome {
    let Ok(Some(popup)) =
        window.open_with_url_and_target_and_features(url.as_str(), POPUP_NAME, POPUP_FEATURES)
    else {
        return Err(OAuthSignInError::PopupBlocked);
    };
    let (sender, receiver) = oneshot::channel();
    let slot: Slot = Rc::new(RefCell::new(Some(sender)));

    let on_message = {
        let slot = Rc::clone(&slot);
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            let Some(data) = event.data().as_string() else {
                return;
            };
            if let Some(url) = page_redirect::accepted_callback(
                &event.origin(),
                &expected.origin,
                &data,
                &expected.redirect_uri,
                &expected.state,
            ) {
                settle(&slot, Ok(url));
            }
        })
    };
    let listening = window
        .add_event_listener_with_callback("message", on_message.as_ref().unchecked_ref())
        .is_ok();

    let deadline = timeout.as_secs_f64().mul_add(1000.0, js_sys::Date::now());
    let on_tick = {
        let slot = Rc::clone(&slot);
        let popup = popup.clone();
        Closure::<dyn FnMut()>::new(move || {
            if popup.closed().unwrap_or(true) {
                settle(&slot, Err(OAuthSignInError::WindowClosed));
            } else if js_sys::Date::now() > deadline {
                settle(&slot, Err(OAuthSignInError::Timeout { after: timeout }));
            }
        })
    };
    let interval = window
        .set_interval_with_callback_and_timeout_and_arguments_0(
            on_tick.as_ref().unchecked_ref(),
            CLOSED_CHECK_MS,
        )
        .ok();

    let outcome = if listening {
        receiver
            .await
            .unwrap_or(Err(OAuthSignInError::WindowClosed))
    } else {
        Err(OAuthSignInError::Unsupported)
    };

    if let Some(interval) = interval {
        window.clear_interval_with_handle(interval);
    }
    let _ = window
        .remove_event_listener_with_callback("message", on_message.as_ref().unchecked_ref());
    // The callback page closes itself; this covers a timeout or an error page.
    let _ = popup.close();
    drop((on_message, on_tick));
    outcome
}
