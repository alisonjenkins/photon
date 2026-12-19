//! The keymap behind the contract: the core owns the one keymap every frontend matches key
//! presses with, publishes it with the shortcuts card's lines, and is the one place it is
//! rebound.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

mod support;

use photon_api::keymap::{Action, ActionGroup, Conflict, Key, KeyChord, KeymapApi, ModifierStyle};
use photon_api::settings::{Control, SettingsApi};
use photon_core::keymap::{CONTEXT_KEYS, description, group_title};
use photon_core::request_ui_wake;
use photon_core::settings::SettingsService;
use support::{fake_client, fake_core};

#[test]
fn the_core_starts_with_every_default_chord_written_for_its_style() {
    let core = fake_core(&fake_client()).with_modifier_style(ModifierStyle::Mac);
    let vm = core.keymap().snapshot();
    assert_eq!(vm.style, ModifierStyle::Mac);
    assert_eq!(vm.bindings.len(), Action::ALL.len());
    assert_eq!(
        vm.chord(Action::QuickSwitcher),
        Some(KeyChord::ctrl(Key::K))
    );
    assert_eq!(vm.label(Action::QuickSwitcher), Some("\u{2318}K"));
}

#[test]
fn the_help_card_lists_every_shortcut_and_context_key_in_group_order() {
    let core = fake_core(&fake_client()).with_modifier_style(ModifierStyle::Pc);
    let vm = core.keymap().snapshot();
    let groups: Vec<_> = vm.help.iter().map(|section| section.group).collect();
    assert_eq!(groups, ActionGroup::ALL);
    for section in vm.help.iter() {
        assert_eq!(section.title, group_title(section.group));
    }
    let lines: usize = vm.help.iter().map(|section| section.rows.len()).sum();
    assert_eq!(lines, Action::ALL.len() + CONTEXT_KEYS.len());
    let navigation = &vm.help[0].rows;
    assert_eq!(navigation[0].keys, "Ctrl+K");
    assert_eq!(
        navigation[0].description,
        description(Action::QuickSwitcher)
    );
}

#[test]
fn a_rebind_publishes_the_new_chord_on_the_keymap_and_the_card() {
    let core = fake_core(&fake_client()).with_modifier_style(ModifierStyle::Pc);
    let before = core.keymap().version();

    core.rebind(Action::QuickSwitcher, Some(KeyChord::ctrl(Key::P)))
        .expect("Ctrl+P is free");

    assert_ne!(core.keymap().version(), before);
    let vm = core.keymap().snapshot();
    assert_eq!(
        vm.bound_to(KeyChord::ctrl(Key::P)),
        Some(Action::QuickSwitcher)
    );
    assert_eq!(vm.bound_to(KeyChord::ctrl(Key::K)), None);
    assert_eq!(vm.help[0].rows[0].keys, "Ctrl+P");
}

#[test]
fn unbinding_takes_the_shortcut_off_the_keymap_and_the_card() {
    let core = fake_core(&fake_client());
    core.rebind(Action::SignOut, None)
        .expect("unbinding is never refused");
    let vm = core.keymap().snapshot();
    assert_eq!(vm.chord(Action::SignOut), None);
    assert!(
        vm.help
            .iter()
            .flat_map(|section| section.rows.iter())
            .all(|row| row.description != description(Action::SignOut))
    );
}

#[test]
fn a_taken_chord_is_refused_and_nothing_changes() {
    let core = fake_core(&fake_client());
    let before = core.keymap().version();
    assert_eq!(
        core.rebind(Action::NextRoom, Some(KeyChord::ctrl(Key::K))),
        Err(Conflict {
            chord: KeyChord::ctrl(Key::K),
            taken_by: Action::QuickSwitcher,
        })
    );
    assert_eq!(core.keymap().version(), before);
    assert_eq!(
        core.keymap().snapshot().bound_to(KeyChord::ctrl(Key::K)),
        Some(Action::QuickSwitcher)
    );
}

#[test]
fn a_new_style_rewrites_the_labels_and_keeps_the_chords() {
    let core = fake_core(&fake_client()).with_modifier_style(ModifierStyle::Pc);
    core.rebind(Action::QuickSwitcher, Some(KeyChord::ctrl(Key::P)))
        .expect("Ctrl+P is free");
    let core = core.with_modifier_style(ModifierStyle::Mac);
    let vm = core.keymap().snapshot();
    assert_eq!(vm.label(Action::QuickSwitcher), Some("\u{2318}P"));
}

#[test]
fn the_shortcuts_page_moves_with_the_settings_service() {
    let core = fake_core(&fake_client())
        .with_modifier_style(ModifierStyle::Pc)
        .with_settings(SettingsService::in_memory(request_ui_wake));
    core.rebind(Action::OpenSettings, Some(KeyChord::ctrl(Key::P)))
        .expect("Ctrl+P is free");
    let snapshot = core.settings().snapshot();
    let page = snapshot
        .pages
        .iter()
        .find(|page| page.info.id == "shortcuts")
        .expect("the new service shows the shortcuts page");
    let row = page
        .rows
        .iter()
        .find(|row| row.id == description(Action::OpenSettings))
        .expect("a row for the settings shortcut");
    assert_eq!(row.control, Control::Value("Ctrl+P".to_owned()));
}
