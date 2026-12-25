//! Lets other programs press Photon's call keys, over the session's D-Bus.
//!
//! Wayland gives a window no keys while another has the keyboard, but every desktop can run a
//! command on a key. `photon-iced --toggle-mute` is that command: it asks the running Photon,
//! which [`serve`]s the call's keys under its application id, and ends.

use std::sync::Arc;

use photon_core::outside_keys::CallKey;
use photon_types::product::APP_ID;
use zbus::connection::Builder;
use zbus::{Connection, block_on, interface};

const PATH: &str = "/com/alisonjenkins/photon";
const INTERFACE: &str = "com.alisonjenkins.photon.Call";

/// Presses a key in the running call; false when no call is up.
pub type Press = Arc<dyn Fn(CallKey) -> bool + Send + Sync>;

/// Why a key did not reach a call.
#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("Photon is not running, or did not answer")]
    NotRunning(#[from] zbus::Error),
    #[error("Photon is not in a call, or has no share to save")]
    NoCall,
}

struct CallKeys(Press);

#[interface(name = "com.alisonjenkins.photon.Call")]
impl CallKeys {
    fn toggle_mute(&self) -> bool {
        (self.0)(CallKey::Mute)
    }

    fn toggle_deafen(&self) -> bool {
        (self.0)(CallKey::Deafen)
    }

    fn save_clip(&self) -> bool {
        (self.0)(CallKey::SaveClip)
    }
}

/// Hands every key pressed from outside to `press`, for as long as this runs. Ends at once
/// where there is no session bus, or another Photon has the name already.
pub async fn serve(press: Press) {
    match offer(press).await {
        Ok(_desktop) => {
            tracing::info!("other programs can mute and deafen the call");
            // The connection serves until it is dropped.
            std::future::pending::<()>().await;
        }
        Err(error) => tracing::info!(%error, "keys outside Photon do not reach the call"),
    }
}

async fn offer(press: Press) -> zbus::Result<Connection> {
    // The object first, so whoever finds the name finds the keys.
    let desktop = Builder::session()
        .serve_at(PATH, CallKeys(press))
        .build()
        .await?;
    desktop.request_name(APP_ID).await?;
    Ok(desktop)
}

/// Presses `key` in the Photon that is running.
///
/// # Errors
/// [`SendError`] when there is none, or it is not in a call.
pub fn send(key: CallKey) -> Result<(), SendError> {
    block_on(async { press_on(&Connection::session().await?, key).await })
}

async fn press_on(desktop: &Connection, key: CallKey) -> Result<(), SendError> {
    let method = match key {
        CallKey::Mute => "ToggleMute",
        CallKey::Deafen => "ToggleDeafen",
        CallKey::SaveClip => "SaveClip",
    };
    let reply = desktop
        .call_method(Some(APP_ID), PATH, Some(INTERFACE), method, &())
        .await?;
    let pressed: bool = reply.body().deserialize()?;
    if pressed { Ok(()) } else { Err(SendError::NoCall) }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn the_service_is_named_for_the_app() {
        assert_eq!(PATH, format!("/{}", APP_ID.replace('.', "/")));
        assert_eq!(INTERFACE, format!("{APP_ID}.Call"));
    }

    #[test]
    fn a_key_reaches_the_call_and_says_when_there_is_none() {
        let pressed = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&pressed);
        // In a call for the microphone, out of it again for the next key.
        let press: Press = Arc::new(move |key| {
            log.lock().expect("no test panicked").push(key);
            key == CallKey::Mute
        });
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        let photon = std::thread::spawn(move || {
            block_on(
                Builder::unix_stream(theirs)
                    .server(zbus::Guid::generate())
                    .p2p()
                    .serve_at(PATH, CallKeys(press))
                    .build(),
            )
            .expect("Photon's end")
        });
        let command =
            block_on(Builder::unix_stream(ours).p2p().build()).expect("the command's end");
        let _photon = photon.join().expect("Photon runs");

        assert!(block_on(press_on(&command, CallKey::Mute)).is_ok());
        assert!(matches!(
            block_on(press_on(&command, CallKey::Deafen)),
            Err(SendError::NoCall)
        ));
        let pressed = pressed.lock().expect("no test panicked").clone();
        assert_eq!(pressed, [CallKey::Mute, CallKey::Deafen]);
    }
}
