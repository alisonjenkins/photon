//! Keeps the screen on by asking the desktop over D-Bus (`org.freedesktop.ScreenSaver`),
//! which GNOME, KDE, niri and others answer.
//!
//! One thread asks, then sleeps until the call ends: nothing polls, and out of a call there is
//! no thread and no connection. A desktop drops the request by itself if Photon dies.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};

use photon_platform::awake::StayAwake;
use photon_text::tr;
use zbus::{Connection, block_on};

const SERVICE: &str = "org.freedesktop.ScreenSaver";
const PATH: &str = "/org/freedesktop/ScreenSaver";

/// The desktop session's screen saver.
#[derive(Debug, Default)]
pub struct DesktopAwake {
    /// Dropped to end the running request.
    held: Mutex<Option<Sender<()>>>,
}

impl StayAwake for DesktopAwake {
    fn set(&self, awake: bool) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if !awake {
            *held = None;
            return;
        }
        if held.is_some() {
            return;
        }
        let (until_dropped, ended) = channel();
        let spawned = std::thread::Builder::new()
            .name("stay-awake".to_owned())
            .spawn(move || {
                let kept =
                    block_on(Connection::session()).and_then(|desktop| keep_on(&desktop, &ended));
                if let Err(error) = kept {
                    tracing::info!(%error, "the desktop does not keep the screen on for a call");
                }
            });
        match spawned {
            Ok(_) => *held = Some(until_dropped),
            Err(error) => tracing::warn!(%error, "could not start the thread that keeps the screen on"),
        }
    }
}

/// Asks `desktop` to keep the screen on until the other end of `ended` is dropped.
///
/// Each call runs in its own [`block_on`]; the wait between them is outside both, so the thread
/// sleeps on the channel, and zbus's runtime keeps the connection itself going.
fn keep_on(desktop: &Connection, ended: &Receiver<()>) -> zbus::Result<()> {
    let ask = ("Photon", tr!("In a call"));
    let reply = block_on(desktop.call_method(Some(SERVICE), PATH, Some(SERVICE), "Inhibit", &ask))?;
    let cookie: u32 = reply.body().deserialize()?;
    tracing::info!("the desktop keeps the screen on for the call");
    // Nothing is ever sent: this returns when the sender is dropped.
    let _ = ended.recv();
    block_on(desktop.call_method(Some(SERVICE), PATH, Some(SERVICE), "UnInhibit", &(cookie,)))?;
    tracing::info!("the desktop may turn the screen off again");
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::time::Duration;

    use zbus::connection::Builder;

    use super::*;

    /// A screen saver that tells the test each request.
    struct ScreenSaver(Sender<String>);

    #[zbus::interface(name = "org.freedesktop.ScreenSaver")]
    impl ScreenSaver {
        fn inhibit(&self, app: &str, reason: &str) -> u32 {
            let _ = self.0.send(format!("on: {app}, {reason}"));
            7
        }

        #[zbus(name = "UnInhibit")]
        fn un_inhibit(&self, cookie: u32) {
            let _ = self.0.send(format!("off: {cookie}"));
        }
    }

    #[test]
    fn the_request_lasts_until_it_is_let_go() {
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        let (tell, told) = channel();
        let desktop = std::thread::spawn(move || {
            block_on(
                Builder::unix_stream(theirs)
                    .server(zbus::Guid::generate())
                    .p2p()
                    .serve_at(PATH, ScreenSaver(tell))
                    .build(),
            )
            .expect("the desktop's end")
        });
        let photon = block_on(Builder::unix_stream(ours).p2p().build()).expect("Photon's end");
        let _desktop = Arc::new(desktop.join().expect("the desktop runs"));
        let wait = Duration::from_secs(10);

        let (hold, ended) = channel();
        let asking = std::thread::spawn(move || keep_on(&photon, &ended));
        assert_eq!(
            told.recv_timeout(wait).as_deref(),
            Ok("on: Photon, In a call")
        );
        assert!(told.try_recv().is_err(), "it was let go at once");

        drop(hold);
        assert_eq!(told.recv_timeout(wait).as_deref(), Ok("off: 7"));
        asking.join().expect("it ends").expect("both were answered");
    }
}
