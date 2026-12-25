//! Desktop notifications and sound effects in the iced GUI (spec 017, T046): the core's
//! notices and sounds reach the platform's notifier and player, and a click on a notice opens
//! its room.
#![allow(clippy::expect_used)]

mod support;

use std::sync::{Arc, Mutex, PoisonError};

use photon_client::{RoomSummary, UnreadCounts};
use photon_platform::sound::{SoundClip, SoundError, SoundOutput};
use photon_api::RoomId;
use photon_api::sounds::SoundId;
use photon_api::timeline::{NotificationKind, NotificationVm};
use photon_core::sounds::synth;
use photon_core::{Core, FakeCore, FakePort};
use photon_iced::alerts::{Alerts, Clicked, Notice, Notifier, OnClick, Pressed, REPLY_NOT_SENT, SoundPlayer};
use photon_iced::jump::SHOW_LATEST;
use photon_iced::shell::{Message, Shell};
use support::{client, message_from_bob, room, send, shows};

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

/// Stands in for the desktop: remembers the notices it was asked to show and the clips it
/// was asked to play, and clicks with the handler the wiring gave it.
#[derive(Default)]
struct Desktop {
    shown: Mutex<Vec<Notice>>,
    /// Each clip's length in samples, and its gain.
    played: Mutex<Vec<(usize, f32)>>,
    on_click: Mutex<Option<OnClick>>,
}

impl Notifier for Desktop {
    fn show(&self, notice: Notice) {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(notice);
    }
}

impl SoundOutput for Desktop {
    fn play(&self, clip: SoundClip, volume: f32) -> Result<(), SoundError> {
        self.played
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((clip.samples.len(), volume));
        Ok(())
    }
}

impl Desktop {
    fn notices(&self) -> Vec<Notice> {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn played(&self) -> Vec<(usize, f32)> {
        self.played
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Click the first notice shown, as the desktop would: its room id to the handler.
    fn click_first(&self) {
        self.press_first(Pressed::Open);
    }

    fn press_first(&self, pressed: Pressed) {
        let room = self
            .notices()
            .first()
            .map(|notice| notice.room_id.clone())
            .expect("a notice was shown");
        let on_click = self
            .on_click
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .expect("the wiring gave the notifier a click handler");
        on_click(room, pressed);
    }
}

/// Alerts over `desktop`, wired as `photon_native::wire` would: the notifier gets the alerts'
/// click handler, the player plays on the desktop's output.
fn alerts(desktop: &Arc<Desktop>) -> Alerts {
    let alerts = Alerts::default();
    *desktop
        .on_click
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(alerts.on_click());
    let notifier: Arc<dyn Notifier> = Arc::<Desktop>::clone(desktop);
    let output: Arc<dyn SoundOutput + Send + Sync> = Arc::<Desktop>::clone(desktop);
    alerts.with_back_ends(Some(notifier), Some(SoundPlayer::new(output)))
}

fn mention_clip() -> usize {
    synth::clip(SoundId::Mention).samples.len()
}

fn mentioned_in_general(highlights: u64) -> RoomSummary {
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
    port.report_rooms(vec![mentioned_in_general(0)]);
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

#[test]
fn a_mention_in_a_room_not_being_read_notifies_and_plays_its_sound() {
    let desktop = Arc::new(Desktop::default());
    let (mut shell, port) = signed_in(alerts(&desktop));

    port.report_rooms(vec![mentioned_in_general(1)]);
    send(&mut shell, Message::CoreChanged);

    let notices = desktop.notices();
    assert_eq!(notices.len(), 1, "expected one notice, got {notices:?}");
    let notice = notices.first().expect("one notice");
    assert_eq!(notice.room_id, GENERAL);
    assert_eq!(notice.title, "General");
    assert!(!notice.body.is_empty(), "the notice says nothing");
    let played = desktop.played();
    assert_eq!(played.len(), 1, "expected one sound, got {played:?}");
    assert_eq!(played.first().map(|(len, _)| *len), Some(mention_clip()));
}

#[test]
fn clicking_a_notice_opens_its_room() {
    let desktop = Arc::new(Desktop::default());
    let (mut shell, port) = signed_in(alerts(&desktop));
    port.report_rooms(vec![mentioned_in_general(1)]);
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

/// A signed-in shell over General, whose newest message mentions nobody, and Random, with
/// `mentioned` as the message of General the user was told about. Random is open.
fn told_about(mentioned: &str) -> (Shell<FakeCore>, FakePort, Arc<Desktop>) {
    let desktop = Arc::new(Desktop::default());
    let old = |at: usize| message_from_bob(&format!("m{at}"), &format!("old {at}"));
    let client = client()
        .with_room(
            room(GENERAL, "General"),
            vec![message_from_bob("newest", "the newest")],
        )
        .with_history(GENERAL, (0..60).map(old).collect())
        .with_room(room(RANDOM, "Random"), vec![message_from_bob("r1", "in random")]);
    client.set_notified(GENERAL, true, mentioned);
    let port = FakePort::new(client);
    let (core, signed_out) = Core::new(port.clone());
    let mut shell = Shell::new(Arc::new(core), signed_out).with_alerts(alerts(&desktop));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    port.report_rooms(vec![mentioned_in_general(0), room(RANDOM, "Random")]);
    send(&mut shell, Message::CoreChanged);
    support::click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);
    port.report_rooms(vec![mentioned_in_general(1), room(RANDOM, "Random")]);
    send(&mut shell, Message::CoreChanged);
    (shell, port, desktop)
}

fn click_notice(shell: &mut Shell<FakeCore>, desktop: &Desktop) {
    desktop.click_first();
    send(shell, Message::CoreChanged);
    send(shell, Message::CoreChanged);
}

#[test]
fn clicking_a_notice_goes_to_the_old_message_it_was_about() {
    let (mut shell, _port, desktop) = told_about("$m4");
    assert!(shows(&shell, "in random"));

    click_notice(&mut shell, &desktop);

    assert!(shows(&shell, "old 4"), "the message is not on screen");
    assert!(shows(&shell, SHOW_LATEST), "no way to the newest messages");
}

#[test]
fn a_message_among_the_newest_leaves_the_room_live() {
    let (mut shell, _port, desktop) = told_about("$newest");

    click_notice(&mut shell, &desktop);

    assert!(shows(&shell, "the newest"));
    assert!(!shows(&shell, SHOW_LATEST), "the room is not live");
}

#[test]
fn a_room_picked_after_the_click_stays_open() {
    let (mut shell, _port, desktop) = told_about("$m4");
    click_notice(&mut shell, &desktop);

    support::click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "in random"), "the clicked message came back");
    assert!(!shows(&shell, "old 4"));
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
    alerts.notify(&notice, true);
    desktop.click_first();
    let clicked = Clicked {
        pressed: Pressed::Open,
        room: RoomId::new(GENERAL),
        kind: NotificationKind::Mention,
    };
    assert_eq!(alerts.take_clicked(), vec![clicked]);
    assert_eq!(alerts.take_clicked(), Vec::<Clicked>::new());
}

#[test]
fn a_click_for_a_room_never_notified_opens_nothing() {
    let desktop = Arc::new(Desktop::default());
    let alerts = alerts(&desktop);
    (alerts.on_click())("!elsewhere:example.org".to_owned(), Pressed::Open);
    assert_eq!(alerts.take_clicked(), Vec::<Clicked>::new());
}

#[test]
fn a_sound_plays_its_clip_at_the_volume_given() {
    let desktop = Arc::new(Desktop::default());
    alerts(&desktop).play(SoundId::CallJoin, 40);
    let played = desktop.played();
    assert_eq!(played.len(), 1);
    let (len, gain) = played.first().copied().expect("one sound");
    assert_eq!(len, synth::clip(SoundId::CallJoin).samples.len());
    assert!((gain - 0.4).abs() < 1e-6, "gain {gain}");
}

#[test]
fn a_notice_carries_its_room_title_and_body() {
    let desktop = Arc::new(Desktop::default());
    alerts(&desktop).notify(&NotificationVm {
        room: RoomId::new(GENERAL),
        title: "General".to_owned(),
        body: "Bob mentioned you".to_owned(),
        kind: NotificationKind::Mention,
    }, true);
    assert_eq!(
        desktop.notices(),
        vec![Notice {
            room_id: GENERAL.to_owned(),
            title: "General".to_owned(),
            body: "Bob mentioned you".to_owned(),
            can_mark_read: true,
            can_reply: true,
        }]
    );
}

#[test]
fn only_a_notice_about_messages_can_be_marked_read() {
    let desktop = Arc::new(Desktop::default());
    let alerts = alerts(&desktop);
    for kind in [
        NotificationKind::Mention,
        NotificationKind::Messages(2),
        NotificationKind::Invite,
        NotificationKind::Call,
    ] {
        alerts.notify(&NotificationVm {
            room: RoomId::new(GENERAL),
            title: "General".to_owned(),
            body: String::new(),
            kind,
        }, true);
    }
    let offered: Vec<bool> = desktop
        .notices()
        .iter()
        .map(|notice| notice.can_mark_read)
        .collect();
    assert_eq!(offered, [true, true, false, false]);
}

#[test]
fn marking_a_notice_read_leaves_the_open_room_open() {
    let (mut shell, port, desktop) = told_about("$m4");
    assert_eq!(port.client().receipts_sent(GENERAL), 0);

    desktop.press_first(Pressed::MarkRead);
    send(&mut shell, Message::CoreChanged);

    assert_eq!(port.client().receipts_sent(GENERAL), 1);
    assert!(shows(&shell, "in random"), "the window moved");
}

#[test]
fn an_answer_in_a_notice_is_sent_and_leaves_the_open_room_open() {
    let (mut shell, port, desktop) = told_about("$m4");
    desktop.press_first(Pressed::Reply("on my way".to_owned()));
    send(&mut shell, Message::CoreChanged);

    let sent = port.sent_messages();
    assert_eq!(sent.len(), 1);
    let sent = sent.first().expect("one message");
    assert_eq!((&*sent.room_id, &*sent.body), (GENERAL, "on my way"));
    assert_eq!(port.client().receipts_sent(GENERAL), 1);
    assert!(shows(&shell, "in random"), "the window moved");
    assert_eq!(desktop.notices().len(), 1, "it says it was not sent");
}

#[test]
fn an_answer_that_could_not_go_is_told_of_and_waits_in_the_room() {
    let (mut shell, port, desktop) = told_about("$m4");
    desktop.press_first(Pressed::Reply("/leave".to_owned()));
    send(&mut shell, Message::CoreChanged);

    assert!(port.sent_messages().is_empty());
    let titles: Vec<_> = desktop.notices().into_iter().map(|notice| notice.title).collect();
    assert_eq!(titles.last().map(|title| &**title), Some(REPLY_NOT_SENT));
    support::click(&mut shell, "General");
    assert!(shows(&shell, "/leave"), "what was written is lost");
}

#[test]
fn what_was_written_in_a_notice_stays_out_of_logs() {
    let shown = format!("{:?}", Pressed::Reply("a secret".to_owned()));
    assert_eq!(shown, "Reply");
}

#[test]
fn without_a_platform_notices_and_sounds_are_dropped_quietly() {
    let (mut shell, port) = signed_in(Alerts::default());
    port.report_rooms(vec![mentioned_in_general(1)]);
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
