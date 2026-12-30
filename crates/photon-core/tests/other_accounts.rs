//! Notices for the accounts that are signed in here and not in use (backlog row B125).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::accounts::AccountChoice;
use photon_api::accounts::AccountId;
use photon_api::accounts::AccountsApi;
use photon_api::contract::events::Recorder;
use photon_api::events::Event;
use photon_api::events::EventsApi;
use photon_api::ids::RoomId;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::sounds::SoundId;
use photon_api::timeline::TimelineApi;
use photon_client::AccountNews;
use photon_client::ItemContent;
use photon_client::NoticeSaid;
use photon_client::NewsKind;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::own_message;
use support::room_summary;
use support::signed_in_core;

const ROOM: &str = "!general:example.org";
const WORK: AccountId = AccountId::new(2);

struct World {
    core: FakeCore,
    session: Session<SignedIn>,
    recorder: Arc<Recorder>,
}

impl World {
    fn new() -> Self {
        let client = fake_client().with_other_account("@work:example.org");
        let (core, session) = signed_in_core(&client);
        core.read_accounts();
        let recorder = Arc::new(Recorder::default());
        core.attach_events(recorder.clone());
        Self {
            core,
            session,
            recorder,
        }
    }

    fn poll(&self) {
        if let Some(work) = self.core.poll_other_accounts(&self.session) {
            block_on(work);
        }
    }

    fn hear(&self, room: &str, kind: NewsKind, age_ms: Option<u64>) {
        self.hear_said(room, kind, age_ms, None);
    }

    fn hear_said(
        &self,
        room: &str,
        kind: NewsKind,
        age_ms: Option<u64>,
        said: Option<NoticeSaid>,
    ) {
        let news = AccountNews {
            room_id: room.to_owned(),
            room_name: "Office".to_owned(),
            kind,
            age_ms,
            said,
        };
        self.core.port().deliver_other_news(WORK, news);
        self.poll();
    }

    fn told(&self) -> Vec<String> {
        let events = self.recorder.events().into_iter();
        events
            .filter_map(|event| match event {
                Event::NotifyOther { account, notice } => {
                    assert_eq!(account, WORK);
                    Some(format!("{}: {}", notice.title, notice.body))
                }
                _ => None,
            })
            .collect()
    }

    fn has_news(&self) -> bool {
        let accounts = self.core.accounts().snapshot();
        accounts.others().any(|account| account.has_news)
    }

    fn asked(&self) -> Vec<&'static str> {
        let asked = self.core.port().take_requests().into_iter();
        asked.filter(|name| name.ends_with("_other_accounts")).collect()
    }

    fn set(&self, on: bool) {
        self.core
            .edit_setting("notifications", "other-accounts", Edit::Toggle(on))
            .expect("the row takes the edit");
    }
}

#[test]
fn a_mention_names_the_room_and_the_account_and_marks_the_account() {
    let world = World::new();
    assert!(!world.has_news());

    world.hear("!office:example.org", NewsKind::Mention, Some(0));

    assert_eq!(world.told(), ["Office (@work:example.org): Mentioned you"]);
    assert!(world.has_news());
}

#[test]
fn a_call_is_told_and_rings_once_when_the_caller_asks_to_ring() {
    let world = World::new();
    world.hear("!office:example.org", NewsKind::Message, Some(0));
    world.hear("!office:example.org", NewsKind::Call { ring: true }, Some(0));

    assert_eq!(
        world.told().last().map(String::as_str),
        Some("Office (@work:example.org): Started a call")
    );
    let events = world.recorder.events().into_iter();
    let rings = events.filter(|event| {
        matches!(event, Event::PlaySound { sound, .. } if *sound == SoundId::Ring)
    });
    assert_eq!(rings.count(), 1);
}

#[test]
fn a_busy_room_tells_once_in_a_while_but_every_mention() {
    let world = World::new();
    world.hear("!office:example.org", NewsKind::Message, Some(0));
    world.hear("!office:example.org", NewsKind::Message, Some(0));
    assert_eq!(world.told().len(), 1);

    world.hear("!office:example.org", NewsKind::Mention, Some(0));
    world.hear("!lunch:example.org", NewsKind::Message, Some(0));
    assert_eq!(world.told().len(), 3);
}

#[test]
fn what_came_in_while_photon_was_closed_only_marks_the_account() {
    let world = World::new();
    world.hear("!office:example.org", NewsKind::Mention, Some(3_600_000));
    assert!(world.told().is_empty());
    assert!(world.has_news());
}

#[test]
fn the_others_sync_once_and_stop_when_switched_off() {
    let world = World::new();
    world.poll();
    world.poll();
    assert_eq!(world.asked(), ["follow_other_accounts"]);

    world.set(false);
    world.poll();
    world.poll();
    assert_eq!(world.asked(), ["leave_other_accounts"]);
    world.set(true);
    world.poll();
    assert_eq!(world.asked(), ["follow_other_accounts"]);
}

#[test]
fn one_account_alone_asks_for_nothing() {
    let (core, session) = signed_in_core(&fake_client());
    core.read_accounts();
    assert!(core.poll_other_accounts(&session).is_none());
}

#[test]
fn an_account_that_makes_way_leaves_no_open_room_behind() {
    let client = fake_client()
        .with_room(room_summary(ROOM), vec![own_message("$1", "for one account only")])
        .with_other_account("@work:example.org");
    let (core, session) = signed_in_core(&client);
    core.show_room(Some(ROOM));
    block_on(core.open_room(&session, RoomId::new(ROOM))).expect("the room opens");
    core.pump();
    assert!(!core.timeline().snapshot().rows.is_empty());

    let leaving = core.leave_account(session, AccountChoice::New);
    let left = block_on(leaving.map_err(|_| "refused").expect("nobody is in a call"));
    assert!(core.choose_account(&left, WORK));

    assert_eq!(core.timeline().snapshot().room, None);
    assert!(core.timeline().snapshot().rows.is_empty());
}

#[test]
fn a_message_says_who_wrote_what_and_to_which_account() {
    let world = World::new();
    let said = |by: &str| NoticeSaid {
        by: by.to_owned(),
        content: ItemContent::Text {
            body: "Lunch?".to_owned(),
        },
        formatted: None,
    };
    let room = "!office:example.org";
    world.hear_said(room, NewsKind::Message, Some(0), Some(said("Ana")));
    // The chat with one person has their name.
    world.hear_said("!dm:example.org", NewsKind::Message, Some(0), Some(said("Office")));

    assert_eq!(
        world.told(),
        [
            "Ana in Office (@work:example.org): Lunch?",
            "Office (@work:example.org): Lunch?"
        ]
    );
}
