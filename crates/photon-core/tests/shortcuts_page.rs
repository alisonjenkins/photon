//! The keyboard shortcuts settings page, built by the core with no Bevy: what each shortcut is
//! bound to, as the keymap the frontend matches keys with has it.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::settings::{Control, Row, SettingsApi};
use photon_core::FakeCore;
use photon_core::keymap::{
    Action, CONTEXT_KEYS, Key, KeyChord, Keymap, ModifierStyle, description,
};
use support::{fake_client, fake_core};

fn shortcut_rows(core: &FakeCore) -> Vec<Row> {
    let snapshot = core.settings().snapshot();
    let page = snapshot
        .pages
        .iter()
        .find(|page| page.info.id == "shortcuts")
        .expect("the core shows a shortcuts page");
    assert_eq!(
        (page.info.title, page.info.order),
        ("Keyboard shortcuts", 90)
    );
    page.rows.clone()
}

fn keys_for(core: &FakeCore, action: Action) -> Option<Control> {
    shortcut_rows(core)
        .into_iter()
        .find(|row| row.id == description(action))
        .map(|row| row.control)
}

#[test]
fn every_shortcut_has_a_row_with_the_keys_it_is_bound_to() {
    let core = fake_core(&fake_client());
    core.show_keymap(&Keymap::with_style(ModifierStyle::Pc));

    let rows = shortcut_rows(&core);
    let ids: std::collections::HashSet<_> = rows.iter().map(|row| row.id).collect();
    assert_eq!(ids.len(), rows.len(), "row ids are unique");
    assert_eq!(rows.len(), Action::ALL.len() + CONTEXT_KEYS.len());
    assert_eq!(
        keys_for(&core, Action::QuickSwitcher),
        Some(Control::Value("Ctrl+K".to_owned()))
    );
}

#[test]
fn a_rebound_shortcut_shows_its_new_keys() {
    let core = fake_core(&fake_client());
    let mut keymap = Keymap::with_style(ModifierStyle::Pc);
    keymap
        .rebind(Action::QuickSwitcher, Some(KeyChord::ctrl(Key::P)))
        .expect("Ctrl+P is free");

    core.show_keymap(&keymap);

    assert_eq!(
        keys_for(&core, Action::QuickSwitcher),
        Some(Control::Value("Ctrl+P".to_owned()))
    );
}
