//! The appearance page's choices reach the GUI at once, and are there at the next start.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::accent::Accent;
use photon_api::emoji::EmojiApi;
use photon_api::emoji::QUICK_REACTIONS;
use photon_api::emoji::Suggested;
use photon_api::looks::Look;
use photon_api::looks::LookChoice;
use photon_api::settings::{Appearance, Edit, SettingsApi};
use photon_core::FakeCore;
use photon_core::settings::{MemoryStorage, SettingsService, SettingsStorage};
use support::{fake_client, fake_core};

fn started(storage: &Arc<dyn SettingsStorage>) -> FakeCore {
    let settings = SettingsService::new(Arc::clone(storage), Some(PathBuf::from("/data")), || {});
    fake_core(&fake_client()).with_settings(settings)
}

#[test]
fn a_text_size_is_used_at_once_and_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    assert_eq!(*core.appearance().snapshot(), Appearance::default());

    core.edit_setting("appearance", "text-size", Edit::Choose(5))
        .expect("it is taken");
    let large = Appearance {
        text_size: 150,
        ..Appearance::default()
    };
    assert_eq!(*core.appearance().snapshot(), large);
    assert_eq!(*started(&storage).appearance().snapshot(), large);
}

#[test]
fn compact_messages_are_used_at_once_and_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    core.edit_setting("appearance", "compact", Edit::Toggle(true))
        .expect("it is taken");
    assert!(core.appearance().snapshot().compact);
    assert!(started(&storage).appearance().snapshot().compact);
}

#[test]
fn an_accent_is_used_at_once_and_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    assert_eq!(core.appearance().snapshot().accent, Accent::Blue);
    core.edit_setting("appearance", "accent", Edit::Choose(3))
        .expect("it is taken");
    assert_eq!(core.appearance().snapshot().accent, Accent::Orange);
    assert_eq!(
        started(&storage).appearance().snapshot().accent,
        Accent::Orange
    );
}

#[test]
fn a_look_is_used_at_once_and_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    assert_eq!(core.appearance().snapshot().look, LookChoice::Always(Look::Dark));
    core.edit_setting("appearance", "look", Edit::Choose(1))
        .expect("it is taken");
    assert_eq!(core.appearance().snapshot().look, LookChoice::Always(Look::Light));
    assert_eq!(started(&storage).appearance().snapshot().look, LookChoice::Always(Look::Light));
}

#[test]
fn a_skin_tone_is_used_for_emoji_picked_and_typed_also_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    let typed = |core: &FakeCore| core.finish_emoji(":wave:", 6).map(|pick| pick.text);
    assert_eq!(typed(&core).as_deref(), Some("👋"));

    core.edit_setting("appearance", "skin-tone", Edit::Choose(3))
        .expect("it is taken");

    assert_eq!(typed(&core).as_deref(), Some("👋🏽"));
    let found = core.emoji("wave");
    assert!(found.results.iter().any(|cell| cell.glyph == "👋🏽"));
    let offered = core.suggest_emoji(&DraftId::Composer(RoomId::new("!a:x")), ":wave", 5).expect("a list");
    assert_eq!(offered.results.first().map(|found| &found.shows), Some(&Suggested::Glyph("👋🏽")));
    assert_eq!(typed(&started(&storage)).as_deref(), Some("👋🏽"));
}

#[test]
fn names_lose_their_colours_at_once_and_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    assert!(core.appearance().snapshot().name_colours);
    core.edit_setting("appearance", "name-colours", Edit::Toggle(false))
        .expect("it is taken");
    assert!(!core.appearance().snapshot().name_colours);
    assert!(!started(&storage).appearance().snapshot().name_colours);
}

#[test]
fn messages_have_a_size_of_their_own_also_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    core.edit_setting("appearance", "message-size", Edit::Choose(4))
        .expect("it is taken");
    let shown = *core.appearance().snapshot();
    assert_eq!((shown.message_size, shown.text_size), (125, 100));
    let again = *started(&storage).appearance().snapshot();
    assert_eq!(again.message_size, 125);
}

#[test]
fn own_messages_stand_out_once_asked_also_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    assert!(!core.appearance().snapshot().own_messages);
    core.edit_setting("appearance", "own-messages", Edit::Toggle(true))
        .expect("it is taken");
    assert!(core.appearance().snapshot().own_messages);
    assert!(started(&storage).appearance().snapshot().own_messages);
}

#[test]
fn enter_sends_until_it_is_turned_off_also_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    assert!(core.appearance().snapshot().enter_sends);
    core.edit_setting("appearance", "enter-sends", Edit::Toggle(false))
        .expect("it is taken");
    assert!(!core.appearance().snapshot().enter_sends);
    assert!(!started(&storage).appearance().snapshot().enter_sends);
}

#[test]
fn ones_own_reactions_come_first_in_the_tone_chosen_also_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    assert_eq!(core.quick_reactions(), QUICK_REACTIONS);
    core.edit_setting("appearance", "own-reactions", Edit::Text("🚀 :wave:".to_owned()))
        .expect("it is taken");
    core.edit_setting("appearance", "skin-tone", Edit::Choose(3))
        .expect("it is taken");
    let expected = ["🚀", "👋🏽", "👍🏽", "❤️", "😂", "😮"];
    assert_eq!(core.quick_reactions(), expected);
    assert_eq!(started(&storage).quick_reactions(), expected);

    core.edit_setting("appearance", "own-reactions", Edit::Text(String::new()))
        .expect("it is taken");
    assert_eq!(core.quick_reactions()[1..], QUICK_REACTIONS[1..]);
}
