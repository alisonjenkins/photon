//! Desktop notifications and sound effects in the iced GUI (spec 017, T046): the core's
//! notices and sounds reach the platform's notifier and player, and a click on a notice opens
//! its room.
#![allow(clippy::expect_used)]

mod support;

use std::sync::{Arc, Mutex, PoisonError};

use elementium_client::{RoomSummary, UnreadCounts};
use photon_api::RoomId;
use photon_api::sounds::SoundId;
use photon_api::timeline::{NotificationKind, NotificationVm};
use photon_core::{Core, FakeCore, FakePort};
use photon_iced::alerts::{Alerts, Notifier, OnClick, SoundPlayer};
use photon_iced::shell::{Message, Shell};
use support::{client, message_from_bob, room, send, shows};

const GENERAL: &str = "!general:example.org";

/// Remembers what it was asked to show and play, and clicks with the handler it was given.
#[derive(Default)]
struct Desktop {
    shown: Mutex<Vec<NotificationVm>>,
    played: Mutex<Vec<(SoundId, u8)>>,
    on_click: Mutex<Option<OnClick>>,
}

impl Notifier for Desktop {
    fn show(&self, notice: &NotificationVm) {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(notice.clone());
    }
}

impl SoundPlayer for Desktop {
    fn play(&self, sound: SoundId, volume: u8) {
        self.played
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((sound, volume));
    }
}

impl Desktop {
    fn notices(&self) -> Vec<NotificationVm> {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn sounds(&self) -> Vec<SoundId> {
        self.played
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(sound, _)| *sound)
            .collect()
    }

    /// Click the first notice shown, as the desktop would: its room id to the handler.
    fn click_first(&self) {
        let room = self
            .shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .first()
            .map(|notice| notice.room.as_str().to_owned())
            .expect("a notice was shown");
        let on_click = self
            .on_click
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .expect("the wiring gave the notifier a click handler");
        on_click(room);
    }
}

fn alerts(desktop: &Arc<Desktop>) -> Alerts {
    let notifier: Arc<dyn Notifier> = Arc::<Desktop>::clone(desktop);
    let sounds: Arc<dyn SoundPlayer> = Arc::<Desktop>::clone(desktop);
    let alerts = Alerts::new(Some(notifier), Some(sounds));
    *desktop
        .on_click
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(alerts.on_click());
    alerts
}

fn mentioned(highlights: u64) -> RoomSummary {
    RoomSummary {
        unread: UnreadCounts {
            messages: highlights,
            notifications: highlights,
            highlights,
        },
        ..room(GENERAL, "General")
    }
}

/// A signed-in shell over the real core with `alerts`, General listed with nothing unread, and
/// the port that reports the next room list.
fn signed_in(alerts: Alerts) -> (Shell<FakeCore>, FakePort) {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "are you there, Alice?")],
    );
    let port = FakePort::new(client);
    let (core, signed_out) = Core::new(port.clone());
    let mut shell = Shell::new(Arc::new(core), signed_out).with_alerts(alerts);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    port.report_rooms(vec![mentioned(0)]);
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

#[test]
fn a_mention_in_a_room_not_being_read_notifies_and_plays_its_sound() {
    let desktop = Arc::new(Desktop::default());
    let (mut shell, port) = signed_in(alerts(&desktop));

    port.report_rooms(vec![mentioned(1)]);
    send(&mut shell, Message::CoreChanged);

    let notices = desktop.notices();
    assert_eq!(notices.len(), 1, "expected one notice, got {notices:?}");
    let notice = notices.first().expect("one notice");
    assert_eq!(notice.room, RoomId::new(GENERAL));
    assert_eq!(notice.kind, NotificationKind::Mention);
    assert_eq!(desktop.sounds(), vec![SoundId::Mention]);
}

#[test]
fn clicking_a_notice_opens_its_room() {
    let desktop = Arc::new(Desktop::default());
    let (mut shell, port) = signed_in(alerts(&desktop));
    port.report_rooms(vec![mentioned(1)]);
    send(&mut shell, Message::CoreChanged);
    assert!(
        !shows(&shell, "are you there, Alice?"),
        "the room was open already"
    );

    desktop.click_first();
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::CoreChanged);

    assert!(
        shows(&shell, "are you there, Alice?"),
        "the click did not open the room"
    );
}

#[test]
fn a_click_is_acted_on_once() {
    let desktop = Arc::new(Desktop::default());
    let alerts = alerts(&desktop);
    let notice = NotificationVm {
        room: RoomId::new(GENERAL),
        title: "General".to_owned(),
        body: "Bob mentioned you".to_owned(),
        kind: NotificationKind::Mention,
    };
    alerts.notify(&notice);
    desktop.click_first();
    assert_eq!(alerts.take_clicked(), vec![RoomId::new(GENERAL)]);
    assert_eq!(alerts.take_clicked(), Vec::<RoomId>::new());
}

#[test]
fn a_click_for_a_room_never_notified_opens_nothing() {
    let desktop = Arc::new(Desktop::default());
    let alerts = alerts(&desktop);
    (alerts.on_click())("!elsewhere:example.org".to_owned());
    assert_eq!(alerts.take_clicked(), Vec::<RoomId>::new());
}

#[test]
fn the_volume_reaches_the_player_as_given() {
    let desktop = Arc::new(Desktop::default());
    alerts(&desktop).play(SoundId::CallJoin, 40);
    assert_eq!(
        *desktop
            .played
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
        vec![(SoundId::CallJoin, 40)]
    );
}

#[test]
fn without_a_platform_notices_and_sounds_are_dropped_quietly() {
    let (mut shell, port) = signed_in(Alerts::default());
    port.report_rooms(vec![mentioned(1)]);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "General"), "the shell stopped drawing");
}

#[test]
fn debug_says_which_back_ends_are_there() {
    let desktop = Arc::new(Desktop::default());
    let shown = format!("{:?}", alerts(&desktop));
    assert!(shown.contains("notifier: true"), "{shown}");
    assert!(shown.contains("sounds: true"), "{shown}");
    let none = format!("{:?}", Alerts::default());
    assert!(none.contains("notifier: false"), "{none}");
}
