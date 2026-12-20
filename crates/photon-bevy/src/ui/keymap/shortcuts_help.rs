//! The keyboard shortcuts card: Ctrl+/ opens it and closes it again, as do Escape and its
//! Close button.
//!
//! It lists the lines the core publishes with the [`Keymap`] ([`super::KeymapVm::help`]), so
//! a rebound chord shows as rebound, with the keys that only act in one place beside them.
//!
//! It reads keys in `PreUpdate`, straight after input, and swallows the Escape that closes
//! it, so the panel behind does not also close.

mod view;

use bevy::prelude::*;

use super::{Keymap, Shortcut};

pub use view::ShortcutsHelpViewPlugin;

/// Whether the card is showing.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutsHelpOpen(pub bool);

/// Ask for the card to open, or close when it is open.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct ToggleShortcutsHelp;

/// Where the card reads keys, so the keymap can be brought up to date before it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShortcutsHelpSet;

/// The card's logic. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct ShortcutsHelpPlugin;

impl Plugin for ShortcutsHelpPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShortcutsHelpOpen>()
            .add_message::<ToggleShortcutsHelp>()
            .add_systems(
                PreUpdate,
                (keys.run_if(resource_exists::<ButtonInput<KeyCode>>), toggle)
                    .chain()
                    .in_set(ShortcutsHelpSet)
                    .after(bevy::input::InputSystems),
            );
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    keymap: Res<Keymap>,
    open: Res<ShortcutsHelpOpen>,
    mut toggles: MessageWriter<ToggleShortcutsHelp>,
) {
    if keymap.just_pressed(Shortcut::ShortcutsHelp, &keys)
        || (open.0 && keys.clear_just_pressed(KeyCode::Escape))
    {
        toggles.write(ToggleShortcutsHelp);
    }
}

fn toggle(mut toggles: MessageReader<ToggleShortcutsHelp>, mut open: ResMut<ShortcutsHelpOpen>) {
    // Two asks in a frame would cancel out; one press is one toggle.
    if toggles.read().count() > 0 {
        open.0 = !open.0;
        tracing::debug!(open = open.0, "shortcuts help");
    }
}
