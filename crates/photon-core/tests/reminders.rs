//! Reminders about messages, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::contract::events::Recorder;
use photon_api::events::Event;
use photon_api::events::EventsApi;
use photon_api::jump::JumpApi;
use photon_api::reminders::ReminderFailed;
use photon_api::reminders::RemindersApi;
use photon_api::rooms::RoomsApi;
use photon_api::saved::SaveFailed;
use photon_api::saved::SavedApi;
use photon_api::scheduled::NotScheduled;
use photon_api::scheduled::SendAt;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::NotificationVm;
use photon_client::SavedRef;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_core::notifications::REMINDED;
use support::block_on;
use support::fake_client;
use support::room_summary;
use support::signed_in_core;

const GAMES: &str = "!games:example.org";
const MINUTE: u64 = 60 * 1000;

thread_local! {
    /// 2026-03-28 15:30 UTC.
    static NOW: Cell<u64> = const { Cell::new(1_774_711_800_000) };
}

fn now() -> u64 {
    NOW.get()
}

fn pass(minutes: u64) {
    NOW.set(now().saturating_add(minutes.saturating_mul(MINUTE)));
}

/// One launch of the app on a device of the account.
struct World {
    core: FakeCore,
    session: Session<SignedIn>,
    recorder: Arc<Recorder>,
}

impl World {
    fn new(client: &FakeClient) -> Self {
        let (core, session) = signed_in_core(client);
        core.set_wall_clock(now);
        let recorder = Arc::new(Recorder::default());
        core.attach_events(recorder.clone());
        block_on(core.start_room_list(&session)).expect("the list opens");
        core.poll_room_list(&session);
        block_on(core.read_reminders(&session));
        Self {
            core,
            session,
            recorder,
        }
    }

    fn set(&self, event: &str, at: Option<&SendAt>) -> Result<(), ReminderFailed> {
        let room = RoomId::new(GAMES);
        let event = EventId::new(event);
        block_on(self.core.set_reminder(&self.session, &room, &event, at))
    }

    fn remind(&self, event: &str, minutes: u64) {
        let at = now().saturating_add(minutes.saturating_mul(MINUTE));
        self.set(event, Some(&SendAt::At(at))).expect("it is set");
    }

    /// What comes when the reminders are looked at now.
    fn notices(&self) -> Vec<NotificationVm> {
        block_on(self.core.give_reminders(&self.session));
        let events = self.recorder.events();
        let notices = events.into_iter().filter_map(|event| match event {
            Event::Notify(notice) => Some(notice),
            _ => None,
        });
        notices.collect()
    }

    fn line(&self, event: &str) -> Option<String> {
        let vm = self.core.reminders().snapshot();
        vm.of(&EventId::new(event)).map(|row| row.line.to_string())
    }
}

fn client() -> FakeClient {
    let mut room = room_summary(GAMES);
    "Games".clone_into(&mut room.display_name);
    fake_client().with_room(room, Vec::new())
}

#[test]
fn a_reminder_comes_once_at_its_time_and_leads_to_the_message() {
    let world = World::new(&client());
    world.remind("$rules", 20);
    assert!(world.core.saved().snapshot().is_saved(&EventId::new("$rules")));
    let line = "Reminder on Saturday 28 March 2026 at 15:50";
    assert_eq!(world.line("$rules").as_deref(), Some(line));
    assert_eq!(world.notices(), []);
    assert_eq!(world.core.next_reminder(), Some(Duration::from_mins(1)));

    pass(20);
    assert!(world.core.next_reminder() < Some(Duration::from_secs(1)));
    let notice = NotificationVm {
        room: RoomId::new(GAMES),
        title: "Reminder in Games".to_owned(),
        body: REMINDED.to_owned(),
        kind: NotificationKind::Reminder,
    };
    assert_eq!(world.notices(), std::slice::from_ref(&notice));
    assert_eq!(world.notices(), [notice], "it came twice");
    assert_eq!(world.core.next_reminder(), None);
    let line = "You were reminded on Saturday 28 March 2026 at 15:50";
    assert_eq!(world.line("$rules").as_deref(), Some(line));
    let message = world
        .core
        .notified_message(&RoomId::new(GAMES), NotificationKind::Reminder);
    assert_eq!(message, Some(EventId::new("$rules")));
}

#[test]
fn one_set_before_the_app_was_closed_comes_when_it_starts() {
    let client = client();
    World::new(&client).remind("$rules", 5);
    pass(60);
    assert_eq!(World::new(&client).notices().len(), 1);
    assert!(World::new(&client).notices().is_empty(), "it was given");
}

#[test]
fn one_dropped_on_another_device_is_not_given_here() {
    let client = client();
    let world = World::new(&client);
    world.remind("$rules", 5);
    let id = SavedRef {
        room_id: GAMES.to_owned(),
        event_id: "$rules".to_owned(),
    };
    block_on(client.set_reminder(&id, None)).expect("dropped elsewhere");
    pass(5);
    assert_eq!(world.notices(), []);
    assert_eq!(world.line("$rules"), None);
}

#[test]
fn a_homeserver_that_does_not_answer_does_not_hold_back_a_reminder() {
    let client = client();
    let world = World::new(&client);
    world.remind("$rules", 5);
    pass(5);
    client.fail_next(Operation::Saved, "server down");
    assert_eq!(world.notices().len(), 1);
    assert_eq!(world.notices().len(), 1, "it came twice");
}

#[test]
fn a_reminder_is_dropped_by_itself_and_with_its_saved_message() {
    let world = World::new(&client());
    world.remind("$rules", 5);
    world.set("$rules", None).expect("dropped");
    assert_eq!(world.line("$rules"), None);
    assert!(world.core.saved().snapshot().is_saved(&EventId::new("$rules")));

    world.remind("$rules", 5);
    let room = RoomId::new(GAMES);
    let event = EventId::new("$rules");
    block_on(world.core.set_saved(&world.session, &room, &event, false)).expect("taken off");
    assert_eq!(world.core.next_reminder(), None);
    pass(5);
    assert_eq!(world.notices(), []);
}

#[test]
fn what_cannot_be_set_is_said_and_changes_nothing() {
    let client = client();
    let world = World::new(&client);
    let typed = SendAt::Typed("soon".to_owned());
    let refused = world.set("$rules", Some(&typed));
    assert_eq!(refused, Err(ReminderFailed::Time(NotScheduled::NotATime)));
    client.fail_next(Operation::SetSaved, "server down");
    let later = SendAt::At(now().saturating_add(MINUTE));
    let refused = world.set("$rules", Some(&later));
    assert_eq!(refused, Err(ReminderFailed::Saved(SaveFailed::Refused)));
    assert_eq!(world.line("$rules"), None);
}

#[test]
fn signing_out_drops_the_reminders() {
    let world = World::new(&client());
    world.remind("$rules", 5);
    let World { core, session, .. } = world;
    drop(block_on(core.sign_out(session)));
    assert_eq!(core.next_reminder(), None);
    assert!(core.reminders().snapshot().rows.is_empty());
}
