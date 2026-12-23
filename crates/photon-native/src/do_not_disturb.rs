//! Asks the desktop over D-Bus whether Do Not Disturb is on.
//!
//! There is no one way to ask, so each notification service is asked in its own: KDE and
//! those that follow it, dunst, mako and `SwayNotificationCenter`. GNOME keeps it as a setting.
//! Nothing is watched: the question is put when a sound is about to play, on a thread that
//! ends with the answer.

use std::process::Command;
use std::time::Duration;

use photon_platform::do_not_disturb::DoNotDisturb;
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::blocking::proxy::Builder as ProxyBuilder;
use zbus::proxy::CacheProperties;
use zbus::proxy::MethodFlags;
use zbus::zvariant::OwnedValue;

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const DUNST: &str = "org.dunstproject.cmd0";
const MAKO: &str = "fr.emersion.Mako";
const MAKO_PATH: &str = "/fr/emersion/Mako";
/// What people call the mode, which mako leaves to them; its manual says `do-not-disturb`.
const MAKO_MODES: [&str; 2] = ["do-not-disturb", "dnd"];
const SWAYNC: &str = "org.erikreider.swaync.cc";
const SWAYNC_PATH: &str = "/org/erikreider/swaync/cc";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// A sound this late is no use, so a service that does not answer is not waited for longer.
const PATIENCE: Duration = Duration::from_millis(500);

/// The desktop session's Do Not Disturb.
#[derive(Debug, Default, Clone, Copy)]
pub struct DesktopDoNotDisturb;

impl DoNotDisturb for DesktopDoNotDisturb {
    fn unless_on(&self, act: Box<dyn FnOnce() + Send>) {
        let spawned = std::thread::Builder::new()
            .name("do-not-disturb".to_owned())
            .spawn(move || {
                if is_on() {
                    tracing::debug!("held back; the desktop is in Do Not Disturb");
                } else {
                    act();
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not ask about Do Not Disturb");
        }
    }
}

fn is_on() -> bool {
    let desktop = Builder::session().and_then(|session| session.method_timeout(PATIENCE).build());
    match desktop {
        Ok(desktop) => service_says(&desktop) || (on_gnome() && gnome_says()),
        Err(error) => {
            tracing::debug!(%error, "no desktop session to ask about Do Not Disturb");
            false
        }
    }
}

/// Whether the notification service on `desktop` says Do Not Disturb is on. One that does not
/// know a question answers it with an error, and the next is asked.
fn service_says(desktop: &Connection) -> bool {
    let property = |interface: &str, name: &str| {
        let at = [NOTIFICATIONS, NOTIFICATIONS_PATH, PROPERTIES];
        ask::<OwnedValue>(desktop, at, "Get", &(interface, name))
            .and_then(|value| bool::try_from(value).ok())
    };
    property(NOTIFICATIONS, "Inhibited")
        .or_else(|| property(DUNST, "paused"))
        .or_else(|| {
            let modes: Vec<String> =
                ask(desktop, [NOTIFICATIONS, MAKO_PATH, MAKO], "ListModes", &())?;
            Some(modes.iter().any(|mode| MAKO_MODES.contains(&&**mode)))
        })
        .or_else(|| ask(desktop, [SWAYNC, SWAYNC_PATH, SWAYNC], "GetDnd", &()))
        .unwrap_or_default()
}

/// The answer of the service, path and interface in `at` to `question`. `None` when it does not
/// know the question or is not running; asking does not start it.
fn ask<T>(
    desktop: &Connection,
    [service, path, interface]: [&str; 3],
    question: &str,
    about: &(impl zbus::export::serde::Serialize + zbus::zvariant::DynamicType),
) -> Option<T>
where
    T: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    ProxyBuilder::<zbus::blocking::Proxy<'_>>::new(desktop)
        .destination(service)
        .and_then(|proxy| proxy.path(path))
        .and_then(|proxy| proxy.interface(interface))
        .and_then(|proxy| proxy.cache_properties(CacheProperties::No).build())
        .and_then(|proxy| proxy.call_with_flags(question, MethodFlags::NoAutoStart.into(), about))
        .ok()
        .flatten()
}

fn on_gnome() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|desktops| desktops.split(':').any(|desktop| desktop == "GNOME"))
}

/// GNOME's switch turns this setting off.
fn gnome_says() -> bool {
    Command::new("gsettings")
        .args(["get", "org.gnome.desktop.notifications", "show-banners"])
        .output()
        .is_ok_and(|said| said.stdout.trim_ascii() == b"false")
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::os::unix::net::UnixStream;

    use zbus::object_server::Interface;

    use super::*;

    struct Kde(bool);

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Kde {
        #[zbus(property)]
        fn inhibited(&self) -> bool {
            self.0
        }
    }

    struct Dunst(bool);

    #[zbus::interface(name = "org.dunstproject.cmd0")]
    impl Dunst {
        #[zbus(property, name = "paused")]
        fn paused(&self) -> bool {
            self.0
        }
    }

    struct Mako(&'static str);

    #[zbus::interface(name = "fr.emersion.Mako")]
    impl Mako {
        fn list_modes(&self) -> Vec<String> {
            vec!["default".to_owned(), self.0.to_owned()]
        }
    }

    struct Swaync(bool);

    #[zbus::interface(name = "org.erikreider.swaync.cc")]
    impl Swaync {
        fn get_dnd(&self) -> bool {
            self.0
        }
    }

    /// A service that knows nothing of Do Not Disturb.
    struct Plain(Vec<String>);

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Plain {
        fn get_capabilities(&self) -> Vec<String> {
            self.0.clone()
        }
    }

    /// What is made of a desktop whose service is `service`.
    fn says(path: &'static str, service: impl Interface) -> bool {
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        let desktop = std::thread::spawn(move || {
            Builder::async_io_unix_stream(theirs)
                .server(zbus::Guid::generate())
                .expect("a guid")
                .p2p()
                .serve_at(path, service)
                .expect("the object")
                .build()
                .expect("the desktop's end")
        });
        let photon = Builder::async_io_unix_stream(ours)
            .p2p()
            .build()
            .expect("Photon's end");
        let _desktop = desktop.join().expect("the desktop runs");
        service_says(&photon)
    }

    #[test]
    fn each_service_is_understood() {
        for on in [true, false] {
            assert_eq!(says(NOTIFICATIONS_PATH, Kde(on)), on, "KDE");
            assert_eq!(says(NOTIFICATIONS_PATH, Dunst(on)), on, "dunst");
            assert_eq!(says(SWAYNC_PATH, Swaync(on)), on, "swaync");
        }
        assert!(says(MAKO_PATH, Mako("do-not-disturb")), "mako");
        assert!(!says(MAKO_PATH, Mako("away")), "mako in another mode");
    }

    #[test]
    fn a_service_that_does_not_say_is_not_do_not_disturb() {
        assert!(!says(NOTIFICATIONS_PATH, Plain(Vec::new())));
    }
}
