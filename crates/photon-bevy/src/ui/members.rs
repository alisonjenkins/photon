//! The open room's member list (spec 018 US2).
//!
//! The header's Members button asks to show or close the list ([`ToggleMembersRequested`]).
//! The core's list reaches the [`MembersPanel`], and while the panel shows one the list holds
//! the keyboard ([`FocusStop::Members`]). A press on a member opens their profile card in front
//! of the list, and closing the card hands the keyboard back to the list. Escape, the Close
//! button or a press outside the list close it ([`CloseMembersRequested`]), as do signing out
//! and opening another room.

mod view;

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use photon_api::frontend::MembersView;
use photon_api::members::MembersVm;
use photon_api::timeline::TimelineApi;

use crate::client_bridge::{BridgeSet, ClientHandle, CloseMembersRequested, SessionShown};
use crate::frontend::BevyFrontend;
use crate::ui::focus::{FocusSet, FocusStop, OpenPanels, UiFocus};

pub use crate::client_bridge::ToggleMembersRequested;
pub use view::{CLOSE_LABEL, Entry, MembersViewPlugin, TOGGLE_LABEL, entries};

/// The member list as the core last showed it.
#[derive(Debug, Default)]
pub struct MembersPanel {
    list: Option<MembersVm>,
    /// Bumped on every show, so the view redraws only when something changed.
    generation: u64,
}

impl MembersPanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The open list, if any.
    #[must_use]
    pub const fn list(&self) -> Option<&MembersVm> {
        self.list.as_ref()
    }

    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

impl MembersView for MembersPanel {
    fn show_members(&mut self, members: Option<&MembersVm>) {
        self.list = members.cloned();
        self.generation = self.generation.wrapping_add(1);
    }
}

/// The member list's logic. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct MembersPlugin;

impl Plugin for MembersPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (escape_closes, follow_list)
                .chain()
                .after(BridgeSet)
                .before(FocusSet),
        );
    }
}

/// Escape closes the list, unless a profile card in front of it takes the key first. It takes
/// the key so the focus model does not also act on it.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn escape_closes(
    keys: Option<ResMut<ButtonInput<KeyCode>>>,
    panels: Res<OpenPanels>,
    mut closes: MessageWriter<CloseMembersRequested>,
) {
    let Some(mut keys) = keys else {
        return;
    };
    if panels.members && !panels.profile && keys.clear_just_pressed(KeyCode::Escape) {
        closes.write(CloseMembersRequested);
    }
}

/// Open the list's stop while the core shows a list, and hand the keyboard back to the
/// timeline once it closes. Signing out, or opening another room, closes the list.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "members.follow", skip_all)]
fn follow_list(
    gui: Res<BevyFrontend>,
    client: Res<ClientHandle>,
    session: Res<SessionShown>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    mut closes: MessageWriter<CloseMembersRequested>,
) {
    let list = gui.shown_members();
    let open = list.is_some();
    if let Some(list) = list {
        let core = client.core();
        let timeline = core.timeline().snapshot();
        if !session.is_signed_in() || timeline.room.as_ref() != Some(&list.room) {
            tracing::debug!("signed out or left the room with the member list open: closing it");
            closes.write(CloseMembersRequested);
        }
    }
    if panels.members == open {
        return;
    }
    panels.members = open;
    if open {
        if focus.stop != FocusStop::Profile {
            focus.stop = FocusStop::Members;
        }
        input.clear();
    } else if focus.stop == FocusStop::Members {
        focus.stop = FocusStop::Timeline;
        input.clear();
    }
}
