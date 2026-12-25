//! Messages in another language (spec 021 B68), over a translator that knows no words.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::EventId;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineApi;
use photon_api::translations::Translation;
use photon_api::translations::TranslationAsk;
use photon_api::translations::TranslationState;
use photon_api::translations::TranslationsApi;
use photon_core::Core;
use photon_core::FakeCore;
use photon_core::FakePort;
use photon_core::client_port::RoomsPort;
use photon_core::client_port::TimelineUpdate;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::ListDiff;
use photon_client::RoomChange;
use photon_client::TimelineItem;
use photon_platform::fake::FakeTranslator;
use support::SECRET;
use support::USER;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::own_message;
use support::room_summary;
use support::signed_in;

const ROOM: &str = "!talk:example.org";

struct World {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
}

/// `body` by the other person, or the room named so by them where it starts with "#".
fn said_by_other(id: &str, body: &str) -> TimelineItem {
    let mut item = message_from_other(id, body);
    if let (Some(name), ItemBody::Event(event)) = (body.strip_prefix('#'), &mut item.body) {
        event.content = ItemContent::Room {
            change: RoomChange::Name(Some(name.to_owned())),
        };
    }
    item
}

/// A room open on `said`, each by the other person, and one message of this account.
fn opened(translator: Option<FakeTranslator>, said: &[&str]) -> World {
    let client = fake_client();
    let ids = ["m0", "m1", "m2", "m3"];
    let mut items: Vec<_> = ids.iter().zip(said).map(|(id, body)| said_by_other(id, body)).collect();
    items.push(own_message("mine", "Hello"));
    drop(client.clone().with_room(room_summary(ROOM), items));
    let port = FakePort::new(client);
    let (core, entry) = Core::new(port.clone());
    let session = signed_in(&core, entry, USER, SECRET);
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    if let Some(translator) = translator {
        core.use_translator(Arc::new(translator));
    }
    World {
        core,
        port,
        session,
    }
}

impl World {
    /// The event of the message that says `body`.
    fn event(&self, body: &str) -> EventId {
        let timeline = self.core.timeline().snapshot();
        let row = timeline.rows.iter().find(|row| &*row.body == body).expect("it is there");
        row.event_id.clone().expect("it was sent")
    }

    fn ask(&self, body: &str, ask: TranslationAsk) -> Translation {
        let event = self.event(body);
        block_on(self.core.translate(&event, ask));
        let shown = self.core.translations().snapshot();
        shown.messages.get(&event).cloned().expect("something is shown")
    }
}

fn done(words: &str) -> TranslationState {
    TranslationState::Done(words.into())
}

#[test]
fn a_message_is_put_into_the_users_language() {
    let world = opened(Some(FakeTranslator::default()), &["Hallo du"]);
    let shown = world.ask("Hallo du", TranslationAsk::default());
    assert_eq!(shown.from.as_deref(), Some("de"));
    assert_eq!(&*shown.into, "en");
    assert_eq!(shown.state, done("(de-en) Hallo du"));
    let event = world.event("Hallo du");
    world.core.hide_translation(&event);
    assert!(world.core.translations().snapshot().messages.is_empty());
}

#[test]
fn a_language_nobody_can_tell_is_asked_for_and_the_answer_is_used() {
    let world = opened(Some(FakeTranslator::default()), &["Na", "Servus"]);
    let shown = world.ask("Na", TranslationAsk::default());
    assert_eq!(shown.state, TranslationState::WhichLanguage);
    let german = TranslationAsk {
        from: Some("de".into()),
        ..TranslationAsk::default()
    };
    assert_eq!(world.ask("Na", german).state, done("(de-en) Na"));
}

#[test]
fn a_few_words_are_told_by_what_the_same_person_wrote_besides() {
    let world = opened(Some(FakeTranslator::default()), &["Na", "Hallo du"]);
    let shown = world.ask("Na", TranslationAsk::default());
    assert_eq!(shown.state, done("(de-en) Na"));
}

#[test]
fn what_photon_says_of_the_room_tells_nothing_about_a_persons_language() {
    let world = opened(Some(FakeTranslator::default()), &["#Bonjour", "Na"]);
    let shown = world.ask("Na", TranslationAsk::default());
    assert_eq!(shown.state, TranslationState::WhichLanguage);
}

#[test]
fn a_message_in_another_language_than_the_rest_is_not_taken_for_the_users_own() {
    let world = opened(Some(FakeTranslator::default()), &["Hello you", "Moin"]);
    let shown = world.ask("Moin", TranslationAsk::default());
    assert_eq!(shown.state, done("(de-en) Moin"));
}

#[test]
fn the_language_picked_to_translate_into_is_kept_and_the_one_it_is_in_stays() {
    let world = opened(Some(FakeTranslator::default()), &["Hallo du", "Hello you"]);
    assert_eq!(world.ask("Hello you", TranslationAsk::default()).state, TranslationState::Same);
    let french = TranslationAsk {
        into: Some("fr".into()),
        ..TranslationAsk::default()
    };
    assert_eq!(world.ask("Hello you", french).state, done("(en-fr) Hello you"));
    assert_eq!(world.ask("Hallo du", TranslationAsk::default()).state, done("(de-fr) Hallo du"));
}

#[test]
fn a_language_is_fetched_only_once_the_user_agrees() {
    let world = opened(Some(FakeTranslator::without_model(8)), &["Hallo du"]);
    world.port.serve_file(vec![0; 7]);
    let shown = world.ask("Hallo du", TranslationAsk::default());
    assert_eq!(shown.state, TranslationState::NeedsModel { bytes: 8 });
    let fetch = || TranslationAsk {
        fetch: true,
        ..TranslationAsk::default()
    };
    let shown = world.ask("Hallo du", fetch());
    assert!(matches!(shown.state, TranslationState::Failed { .. }), "the file is not whole");
    world.port.serve_file(vec![0; 8]);
    assert_eq!(world.ask("Hallo du", fetch()).state, done("(de-en) Hallo du"));
}

#[test]
fn one_that_was_hidden_meanwhile_stays_hidden() {
    let world = opened(Some(FakeTranslator::default()), &["Hallo du"]);
    let event = world.event("Hallo du");
    let working = world.core.translate(&event, TranslationAsk::default());
    let shown = world.core.translations().snapshot();
    let state = shown.messages.get(&event).map(|shown| shown.state.clone());
    assert_eq!(state, Some(TranslationState::Working));
    world.core.hide_translation(&event);
    block_on(working);
    assert!(world.core.translations().snapshot().messages.is_empty());
}

#[test]
fn what_a_deleted_or_changed_message_said_goes_with_it() {
    let world = opened(Some(FakeTranslator::default()), &["Hallo du", "Hallo ihr", "Hallo wir"]);
    let kept = world.event("Hallo wir");
    for said in ["Hallo du", "Hallo ihr", "Hallo wir"] {
        world.ask(said, TranslationAsk::default());
    }
    let becomes = |index, item| {
        world.core.timeline_service().apply_batch(TimelineUpdate {
            room_id: ROOM.to_owned(),
            around: None,
            diffs: vec![ListDiff::Set { index, value: item }],
            unread_from: None,
        });
        world.core.pump();
    };
    let shown = || world.core.translations().snapshot().messages.len();
    world.core.pump();
    assert_eq!(shown(), 3, "nothing changed");
    let mut deleted = said_by_other("m0", "");
    if let ItemBody::Event(event) = &mut deleted.body {
        event.content = ItemContent::Unsupported {
            event_type: "redacted".to_owned(),
        };
    }
    becomes(0, deleted);
    assert_eq!(shown(), 2, "one was deleted");
    becomes(1, said_by_other("m1", "Hallo alle"));
    let left: Vec<_> = world.core.translations().snapshot().messages.keys().cloned().collect();
    assert_eq!(left, [kept], "one says something else");
    world.core.show_room(None);
    world.core.pump();
    assert_eq!(shown(), 1, "one that is not on show is kept");
}

#[test]
fn a_failure_is_said() {
    let world = opened(Some(FakeTranslator::default()), &["Hallo unreadable"]);
    let shown = world.ask("Hallo unreadable", TranslationAsk::default());
    let reason = "the model gave up".into();
    assert_eq!(shown.state, TranslationState::Failed { reason });
}

#[test]
fn nothing_is_offered_without_a_translator_nor_left_after_signing_out() {
    let world = opened(None, &["Hallo du"]);
    let event = world.event("Hallo du");
    block_on(world.core.translate(&event, TranslationAsk::default()));
    assert!(world.core.translations().snapshot().from.is_empty());
    assert!(world.core.translations().snapshot().messages.is_empty());

    let world = opened(Some(FakeTranslator::default()), &["Hallo du"]);
    world.ask("Hallo du", TranslationAsk::default());
    drop(block_on(world.core.sign_out(world.session)));
    let shown = world.core.translations().snapshot();
    assert!(shown.messages.is_empty());
    assert_eq!(shown.from.len(), 3, "the languages stay");
}
