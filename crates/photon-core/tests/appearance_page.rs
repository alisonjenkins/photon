//! The appearance page's choices reach the GUI at once, and are there at the next start.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use photon_api::emoji::EmojiApi;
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
fn the_reactions_offered_follow_the_choice_and_the_picker() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = started(&storage);
    let first = |core: &FakeCore| core.quick_reactions().snapshot().first().cloned();
    assert_eq!(first(&core).as_deref(), Some("👍"));

    core.edit_setting("appearance", "quick-reactions", Edit::Choose(1))
        .expect("it is taken");
    core.emoji_used("🚀");
    assert_eq!(first(&core).as_deref(), Some("🚀"));

    core.edit_setting("appearance", "quick-reactions", Edit::Choose(2))
        .expect("it is taken");
    core.edit_setting(
        "appearance",
        "own-quick-reactions",
        Edit::Text("👀 🙏".to_owned()),
    )
    .expect("it is taken");
    assert_eq!(core.quick_reactions().snapshot().len(), 2);
    assert_eq!(first(&core).as_deref(), Some("👀"));
    assert_eq!(first(&started(&storage)).as_deref(), Some("👀"));
}
