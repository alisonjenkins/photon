//! What the user writes in the reply field of a notification.
//!
//! KDE and `SwayNotificationCenter` show such a field for an action named `inline-reply`, and
//! say what was written in a signal of their own, which `notify-rust` does not listen for. One
//! thread does, from the first notification with a field; it sleeps until something is written.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

use futures_lite::StreamExt as _;
use zbus::Connection;
use zbus::MatchRule;
use zbus::MessageStream;
use zbus::block_on;
use zbus::connection::Builder;
use zbus::fdo::DBusProxy;
use zbus::message::Type;

use super::super::OnClick;
use super::super::Pressed;

/// The action that is a reply field, and what a service that shows one says it can do.
pub(super) const REPLY: &str = "inline-reply";

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const WRITTEN: &str = "NotificationReplied";

/// A notification shown is not held up for longer by a desktop that does not answer.
const PATIENCE: Duration = Duration::from_secs(2);

/// The notifications whose reply field is open, by what the service calls them.
#[derive(Default)]
struct Open {
    /// The bus the thread listens on, while it does.
    desktop: Option<Connection>,
    rooms: HashMap<Asked, String>,
}

/// One notification: the program that showed it, and its number there. Another service that
/// takes over begins its numbers again, and what is written there is not for this one. There is
/// no program to name when no bus is between the two.
type Asked = (Option<String>, u32);

/// Listens for what is written.
#[derive(Clone)]
pub(super) struct Replies {
    open: Arc<Mutex<Open>>,
    on_click: OnClick,
}

impl Replies {
    pub(super) fn new(on_click: OnClick) -> Self {
        Self {
            open: Arc::default(),
            on_click,
        }
    }

    /// Listen, if that is not done yet. The program that shows the notifications now, or `None`
    /// when nothing written could be heard.
    pub(super) fn ready(&self) -> Option<String> {
        let heard = block_on(async {
            let known = self.lock().desktop.clone();
            let desktop = match known {
                Some(desktop) => desktop,
                None => {
                    let desktop = Builder::session().method_timeout(PATIENCE).build().await?;
                    self.listen(&desktop).await?;
                    desktop
                }
            };
            let bus = DBusProxy::new(&desktop).await?;
            let owner = bus.get_name_owner(NOTIFICATIONS.try_into()?).await?;
            zbus::Result::Ok(owner.to_string())
        });
        heard
            .map_err(|error| tracing::debug!(%error, "replies to notifications cannot be heard"))
            .ok()
    }

    /// Hear what is written on `desktop`, until it is gone.
    async fn listen(&self, desktop: &Connection) -> zbus::Result<()> {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface(NOTIFICATIONS)?
            .member(WRITTEN)?
            .build();
        let mut written = MessageStream::for_match_rule(rule, desktop, None).await?;
        self.lock().desktop = Some(desktop.clone());
        let replies = self.clone();
        let hear = move || {
            while let Some(Ok(signal)) = block_on(written.next()) {
                let from = signal.header().sender().map(ToString::to_string);
                match signal.body().deserialize::<(u32, String)>() {
                    Ok((id, text)) => replies.heard((from, id), text),
                    Err(error) => tracing::debug!(%error, "a reply that cannot be read"),
                }
            }
            tracing::debug!("the desktop session is gone; no longer listening for replies");
            replies.lock().desktop = None;
        };
        let spawned = std::thread::Builder::new()
            .name("notice-replies".to_owned())
            .spawn(hear);
        if spawned.is_err() {
            self.lock().desktop = None;
        }
        spawned.map(drop).map_err(Into::into)
    }

    /// Hand on what was written in notification `asked`, unless another program showed it.
    fn heard(&self, asked: Asked, text: String) {
        let room = self.lock().rooms.remove(&asked);
        if let Some(room) = room
            && !text.trim().is_empty()
        {
            (self.on_click)(room, Pressed::Reply(text));
        }
    }

    /// What is written in notification `asked` is for `room`.
    pub(super) fn open(&self, asked: Asked, room: &str) {
        self.lock().rooms.insert(asked, room.to_owned());
    }

    /// Notification `asked` is closed.
    pub(super) fn close(&self, asked: &Asked) {
        self.lock().rooms.remove(asked);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::channel;

    use super::*;

    const PATH: &str = "/org/freedesktop/Notifications";

    #[test]
    fn what_is_written_goes_to_the_room_of_its_notification_once() {
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        let service = std::thread::spawn(move || {
            let served = Builder::unix_stream(theirs)
                .server(zbus::Guid::generate())
                .p2p();
            block_on(served.build()).expect("the service's end")
        });
        let photon = block_on(Builder::unix_stream(ours).p2p().build()).expect("Photon's end");
        let service = service.join().expect("the service runs");

        let (sender, pressed) = channel();
        let replies = Replies::new(Arc::new(move |room, what| {
            sender.send((room, what)).expect("the test listens");
        }));
        block_on(replies.listen(&photon)).expect("it listens");
        for (id, room) in [
            (3, "!plans:example.org"),
            (4, "!closed:example.org"),
            (5, "!team:example.org"),
        ] {
            replies.open((None, id), room);
        }
        replies.close(&(None, 4));
        for (id, text) in [
            (9, "another app's"),
            (4, "too late"),
            (3, "on my way"),
            (3, "again"),
            (5, "yes"),
        ] {
            block_on(service.emit_signal(
                None::<&str>,
                PATH,
                NOTIFICATIONS,
                WRITTEN,
                &(id as u32, text),
            ))
            .expect("it is said");
        }
        let hear = || {
            pressed
                .recv_timeout(Duration::from_secs(10))
                .expect("a reply")
        };
        let reply = |room: &str, text: &str| (room.to_owned(), Pressed::Reply(text.to_owned()));
        assert_eq!(hear(), reply("!plans:example.org", "on my way"));
        assert_eq!(hear(), reply("!team:example.org", "yes"));
    }

    #[test]
    fn another_program_with_the_same_number_is_not_answered_for() {
        let (sender, pressed) = channel();
        let replies = Replies::new(Arc::new(move |room, _| {
            sender.send(room).expect("the test listens");
        }));
        replies.open((Some(":1.7".to_owned()), 3), "!plans:example.org");
        replies.heard((Some(":1.9".to_owned()), 3), "for someone else".to_owned());
        assert!(pressed.try_recv().is_err());
        replies.heard((Some(":1.7".to_owned()), 3), "on my way".to_owned());
        assert_eq!(pressed.try_recv().as_deref(), Ok("!plans:example.org"));
    }
}
