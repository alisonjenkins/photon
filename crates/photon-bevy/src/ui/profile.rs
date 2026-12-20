//! A person's profile card.
//!
//! Clicking a sender's name in the timeline asks for a [`ProfileClicked`]. Unless another
//! dialog holds the keyboard, that asks the core for the card ([`OpenProfileRequested`]). The
//! core's card reaches the [`ProfilePanel`], and while the panel shows one the card holds the
//! keyboard ([`FocusStop::Profile`]). Escape, the card's Close button or a press outside it
//! ask the core to close it ([`CloseProfileRequested`]).

mod pictures;
mod presence;
mod view;

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use photon_api::UserId;
use photon_api::frontend::ProfileView;
use photon_api::profiles::ProfileCardVm;

use crate::client_bridge::{BridgeSet, CloseProfileRequested, OpenProfileRequested, SessionShown};
use crate::frontend::BevyFrontend;
use crate::ui::focus::{FocusSet, FocusStop, GateStops, OpenPanels, UiFocus};

pub use pictures::{CardAvatar, CardBanner, CardPictures, CardPicturesPlugin};
pub use presence::{PresenceButton, PresencePicker};
pub use view::{CLOSE_LABEL, EDIT_LABEL, Line, LineStyle, ProfileViewPlugin, lines};

/// The profile card as the core last showed it.
#[derive(Debug, Default)]
pub struct ProfilePanel {
    card: Option<ProfileCardVm>,
    /// Bumped on every show, so the view redraws only when something changed.
    generation: u64,
}

impl ProfilePanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The open card, if any.
    #[must_use]
    pub const fn card(&self) -> Option<&ProfileCardVm> {
        self.card.as_ref()
    }

    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

impl ProfileView for ProfilePanel {
    fn show_profile(&mut self, card: Option<&ProfileCardVm>) {
        self.card = card.cloned();
        self.generation = self.generation.wrapping_add(1);
    }
}

/// The user clicked a sender's name: open that person's card.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct ProfileClicked {
    pub user_id: UserId,
}

/// The card's logic. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProfilePlugin;

impl Plugin for ProfilePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CardPicturesPlugin)
            .add_message::<ProfileClicked>()
            .add_systems(
                Update,
                (escape_closes, follow_card, ask_to_open)
                    .chain()
                    .after(BridgeSet)
                    .before(FocusSet),
            );
    }
}

/// A dialog other than the card holds the keyboard, so a click on a name leaves it be.
const fn another_dialog_open(panels: &OpenPanels) -> bool {
    !matches!(panels.gate, GateStops::Open)
        || panels.create_room
        || panels.start_dm
        || panels.room_switcher
        || panels.device_picker
        || panels.sign_out
        || panels.delete_confirm
        || panels.emoji_picker
        || panels.image_viewer
        || panels.settings
        || panels.profile_editor
}

/// Escape closes the card. It takes the key so the focus model does not also act on it.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn escape_closes(
    keys: Option<ResMut<ButtonInput<KeyCode>>>,
    panels: Res<OpenPanels>,
    mut closes: MessageWriter<CloseProfileRequested>,
) {
    let Some(mut keys) = keys else {
        return;
    };
    // The editor in front of the card takes Escape for itself.
    if panels.profile && !panels.profile_editor && keys.clear_just_pressed(KeyCode::Escape) {
        closes.write(CloseProfileRequested);
    }
}

/// Open the card's stop while the core shows a card, and hand the keyboard back to the
/// timeline once it closes. Signing out closes the card.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "profile.follow", skip_all)]
fn follow_card(
    gui: Res<BevyFrontend>,
    session: Res<SessionShown>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    mut closes: MessageWriter<CloseProfileRequested>,
) {
    let open = gui.shown_profile().is_some();
    if open && !session.is_signed_in() {
        tracing::debug!("signed out with a profile card open: closing it");
        closes.write(CloseProfileRequested);
    }
    if panels.profile == open {
        return;
    }
    panels.profile = open;
    if open {
        focus.stop = FocusStop::Profile;
        input.clear();
    } else if focus.stop == FocusStop::Profile {
        // A card opened from the member list hands the keyboard back to the list.
        focus.stop = if panels.members {
            FocusStop::Members
        } else {
            FocusStop::Timeline
        };
        input.clear();
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "profile.click", skip_all)]
fn ask_to_open(
    mut clicks: MessageReader<ProfileClicked>,
    panels: Res<OpenPanels>,
    mut opens: MessageWriter<OpenProfileRequested>,
) {
    let Some(click) = clicks.read().last() else {
        return;
    };
    if another_dialog_open(&panels) {
        tracing::debug!("a dialog is open: the name click does not open a profile");
        return;
    }
    opens.write(OpenProfileRequested {
        user_id: click.user_id.clone(),
    });
}
