//! The two services a Linux desktop may offer for keeping its screen on.

use std::collections::HashMap;

use ashpd::zbus::{Connection, Error, OwnedObjectPath, Variant};
use photon_types::product;

const SCREEN_SAVER: &str = "org.freedesktop.ScreenSaver";
const SCREEN_SAVER_PATH: &str = "/org/freedesktop/ScreenSaver";
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_INHIBIT: &str = "org.freedesktop.portal.Inhibit";
const PORTAL_REQUEST: &str = "org.freedesktop.portal.Request";

/// The portal's flag for not counting the session as idle.
const IDLE: u32 = 8;

/// The desktop's promise, and the connection it was made on: both services forget it when the
/// connection closes, so the screen is never kept on by an app that is gone.
#[derive(Debug)]
pub(super) struct Hold {
    bus: Connection,
    by: By,
}

/// Who made the promise, with its name for it.
#[derive(Debug, PartialEq, Eq)]
enum By {
    ScreenSaver(u32),
    Portal(OwnedObjectPath),
}

/// Ask this session's desktop to keep the screen on, saying `reason`.
///
/// # Errors
/// The portal's error when neither service made the promise, or the session bus's.
pub(super) async fn hold(reason: &str) -> Result<Hold, Error> {
    hold_on(Connection::session().await?, reason).await
}

/// [`hold`] over `bus`, which must be nobody else's.
async fn hold_on(bus: Connection, reason: &str) -> Result<Hold, Error> {
    let by = match screen_saver(&bus, reason).await {
        Ok(cookie) => By::ScreenSaver(cookie),
        Err(error) => {
            tracing::debug!(%error, "no screen saver service; asking the portal");
            By::Portal(portal(&bus, reason).await?)
        }
    };
    Ok(Hold { bus, by })
}

async fn screen_saver(bus: &Connection, reason: &str) -> Result<u32, Error> {
    let said = (product::DISPLAY_NAME, reason);
    let reply = bus
        .call_method(
            Some(SCREEN_SAVER),
            SCREEN_SAVER_PATH,
            Some(SCREEN_SAVER),
            "Inhibit",
            &said,
        )
        .await?;
    reply.body().deserialize()
}

async fn portal(bus: &Connection, reason: &str) -> Result<OwnedObjectPath, Error> {
    let options = HashMap::from([("reason", Variant::from(reason))]);
    // No parent window: nothing is shown.
    let asked = ("", IDLE, options);
    let reply = bus
        .call_method(
            Some(PORTAL),
            PORTAL_PATH,
            Some(PORTAL_INHIBIT),
            "Inhibit",
            &asked,
        )
        .await?;
    reply.body().deserialize()
}

impl Hold {
    /// Let the screen turn off again.
    pub(super) async fn release(self) {
        let released = match &self.by {
            By::ScreenSaver(cookie) => {
                self.bus
                    .call_method(
                        Some(SCREEN_SAVER),
                        SCREEN_SAVER_PATH,
                        Some(SCREEN_SAVER),
                        "UnInhibit",
                        cookie,
                    )
                    .await
            }
            By::Portal(request) => {
                self.bus
                    .call_method(Some(PORTAL), request, Some(PORTAL_REQUEST), "Close", &())
                    .await
            }
        };
        if let Err(error) = released {
            // Closing the connection, next, lets go of it too.
            tracing::debug!(%error, "the desktop did not take the release");
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::needless_pass_by_value,
    clippy::unwrap_used,
    clippy::used_underscore_binding
)]
mod tests {
    use std::sync::{Arc, Mutex};

    use zbus::{Guid, connection, fdo, interface};

    use super::*;

    /// What the desktop was asked, in order.
    type Log = Arc<Mutex<Vec<String>>>;

    struct ScreenSaver(Log);

    #[interface(name = "org.freedesktop.ScreenSaver")]
    impl ScreenSaver {
        fn inhibit(&self, app: &str, reason: &str) -> u32 {
            self.0.lock().unwrap().push(format!("{app}: {reason}"));
            7
        }

        fn un_inhibit(&self, cookie: u32) {
            self.0.lock().unwrap().push(format!("release {cookie}"));
        }
    }

    struct Portal(Log);

    #[interface(name = "org.freedesktop.portal.Inhibit")]
    impl Portal {
        fn inhibit(
            &self,
            _window: &str,
            flags: u32,
            options: HashMap<String, Variant<'_>>,
        ) -> fdo::Result<OwnedObjectPath> {
            let reason: String = options
                .get("reason")
                .and_then(|reason| reason.try_clone().ok())
                .and_then(|reason| reason.try_into().ok())
                .unwrap_or_default();
            self.0
                .lock()
                .unwrap()
                .push(format!("portal {flags}: {reason}"));
            OwnedObjectPath::try_from("/request/1").map_err(|e| fdo::Error::Failed(e.to_string()))
        }
    }

    struct Request(Log);

    #[interface(name = "org.freedesktop.portal.Request")]
    impl Request {
        fn close(&self) {
            self.0.lock().unwrap().push("close".to_owned());
        }
    }

    /// A connection to a desktop with a screen saver, a portal, both or neither.
    async fn desktop(screen_saver: bool, portal: bool) -> (Connection, Connection, Log) {
        let log = Log::default();
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut server = connection::Builder::unix_stream(theirs)
            .server(Guid::generate())
            // Always there, so that a call to a service that is not gets an answer.
            .serve_at("/request/1", Request(Arc::clone(&log)))
            .p2p();
        if screen_saver {
            let service = ScreenSaver(Arc::clone(&log));
            server = server.serve_at(SCREEN_SAVER_PATH, service);
        }
        if portal {
            server = server.serve_at(PORTAL_PATH, Portal(Arc::clone(&log)));
        }
        let client = connection::Builder::unix_stream(ours).p2p();
        let (server, client) = futures_util::try_join!(server.build(), client.build()).unwrap();
        (client, server, log)
    }

    fn told(log: &Log) -> Vec<String> {
        log.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn the_screen_saver_is_held_off_until_released() {
        let (bus, _desktop, log) = desktop(true, true).await;
        let hold = hold_on(bus, "In a call").await.unwrap();
        assert_eq!(hold.by, By::ScreenSaver(7));
        assert_eq!(told(&log), ["Photon: In a call"]);
        hold.release().await;
        assert_eq!(told(&log), ["Photon: In a call", "release 7"]);
    }

    #[tokio::test]
    async fn the_portal_is_asked_where_there_is_no_screen_saver() {
        let (bus, _desktop, log) = desktop(false, true).await;
        let hold = hold_on(bus, "In a call").await.unwrap();
        hold.release().await;
        assert_eq!(told(&log), ["portal 8: In a call", "close"]);
    }

    #[tokio::test]
    async fn a_desktop_with_neither_says_so() {
        let (bus, _desktop, _log) = desktop(false, false).await;
        assert!(hold_on(bus, "In a call").await.is_err());
    }
}
