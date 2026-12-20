//! The sign-out card: asks before signing out, and warns when this device holds the only copy
//! of the keys to its encrypted history.
//!
//! Ctrl+Alt+Shift+O opens or closes it. While it is open it holds the keyboard
//! ([`FocusStop::SignOut`]): Enter signs out and Escape keeps the session. In a call, the call is
//! left first so the others see this account go.
//!
//! The card itself is the core's ([`photon_api::session::SessionApi::sign_out_card`]): it
//! decides when the call must end first, when to stop waiting for it, and whether to warn.
//! The app mirrors it in [`SignOutCard`], and does what each step says.

mod view;

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use photon_api::session::{SessionApi, SignOutStage, SignOutStep, SignOutVm};

use crate::call::controls::{CallControlMsg, CallControlRequest};
use crate::client_bridge::{ClientHandle, SessionShown, SignOutRequested};
use crate::ui::focus::{FocusSet, FocusStop, GateStops, OpenPanels, UiFocus};
use crate::ui::keymap::{Keymap, Shortcut};

pub use view::SignOutViewPlugin;

/// Ask for the card to open. Ignored while signed out, while the passphrase prompt is up, or
/// while another dialog is open.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct OpenSignOutRequested;

/// Ask for the card to close and keep the session.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct CloseSignOut;

/// The user said yes: leave any call, then sign out.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct ConfirmSignOut;

/// The core's sign-out card as it was last published: `None` while it is closed.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SignOutCard(pub Option<SignOutVm>);

impl SignOutCard {
    /// Whether the card is open and the user can still change their mind.
    #[must_use]
    pub fn is_asking(&self) -> bool {
        self.0
            .is_some_and(|card| card.stage == SignOutStage::Asking)
    }

    /// Where the card stands, as the core published it, or asking while it is closed.
    #[must_use]
    pub fn stage(&self) -> SignOutStage {
        self.0.map_or(SignOutStage::Asking, |card| card.stage)
    }
}

/// The card's logic. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct SignOutPlugin;

impl Plugin for SignOutPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenSignOutRequested>()
            .add_message::<CloseSignOut>()
            .add_message::<ConfirmSignOut>()
            .add_message::<SignOutRequested>()
            .add_message::<CallControlMsg>()
            .init_resource::<Keymap>()
            .init_resource::<SignOutCard>()
            .add_systems(
                Update,
                (
                    (follow_core, shortcut_and_escape, close_card, open_card)
                        .chain()
                        .before(FocusSet),
                    (handle_keys, confirm, finish_leaving_call)
                        .chain()
                        .after(FocusSet),
                ),
            );
    }
}

/// Takes the core's card whenever it publishes a new one.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn follow_core(
    client: Option<Res<ClientHandle>>,
    mut card: ResMut<SignOutCard>,
    mut seen: Local<Option<u64>>,
) {
    let Some(client) = client else {
        return;
    };
    let published = client.core().sign_out_card();
    let version = published.version();
    if *seen != Some(version) {
        *seen = Some(version);
        let latest = SignOutCard(*published.snapshot());
        if *card != latest {
            *card = latest;
        }
    }
}

fn close(panels: &mut OpenPanels, focus: &mut UiFocus, input: &mut InputFocus) {
    panels.sign_out = false;
    if focus.stop == FocusStop::SignOut {
        focus.stop = FocusStop::RoomList;
        input.clear();
    }
}

/// Ctrl+Alt+Shift+O opens or closes the card; Escape closes it. Once the user has said yes the card
/// stays until the sign-out ends. Runs before the focus model so Escape's move lands on a
/// screen without the card.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn shortcut_and_escape(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    keymap: Res<Keymap>,
    panels: Res<OpenPanels>,
    card: Res<SignOutCard>,
    mut open: MessageWriter<OpenSignOutRequested>,
    mut cancel: MessageWriter<CloseSignOut>,
) {
    let Some(keys) = keys else {
        return;
    };
    let toggle = keymap.just_pressed(Shortcut::SignOut, &keys);
    if panels.sign_out {
        if card.is_asking() && (toggle || keys.just_pressed(KeyCode::Escape)) {
            cancel.write(CloseSignOut);
        }
    } else if toggle {
        open.write(OpenSignOutRequested);
    }
}

/// A close request while asking keeps the session; the panel closes once the core's card has,
/// which it also does when the session ends under it.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn close_card(
    mut closes: MessageReader<CloseSignOut>,
    client: Option<Res<ClientHandle>>,
    mut card: ResMut<SignOutCard>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
) {
    if closes.read().count() > 0
        && card.is_asking()
        && let Some(client) = client
    {
        client.core().keep_session();
        card.0 = *client.core().sign_out_card().snapshot();
    }
    if panels.sign_out && card.0.is_none() {
        close(&mut panels, &mut focus, &mut input);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn open_card(
    mut requests: MessageReader<OpenSignOutRequested>,
    shown: Res<SessionShown>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    mut card: ResMut<SignOutCard>,
    client: Option<Res<ClientHandle>>,
) {
    if requests.read().count() == 0 || panels.sign_out {
        return;
    }
    let Some(client) = client else {
        return;
    };
    if !shown.is_signed_in()
        || panels.gate != GateStops::Open
        || panels.create_room
        || panels.start_dm
        || panels.room_switcher
        || panels.device_picker
        || panels.delete_confirm
        || panels.image_viewer
        || panels.profile
        || panels.members
        || panels.profile_editor
        || panels.emoji_picker
    {
        return;
    }
    client.core().ask_sign_out();
    card.0 = *client.core().sign_out_card().snapshot();
    if card.0.is_none() {
        return;
    }
    panels.sign_out = true;
    focus.stop = FocusStop::SignOut;
    input.clear();
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn handle_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    panels: Res<OpenPanels>,
    focus: Res<UiFocus>,
    mut confirms: MessageWriter<ConfirmSignOut>,
) {
    let Some(keys) = keys else {
        return;
    };
    if panels.sign_out && focus.stop == FocusStop::SignOut && keys.just_pressed(KeyCode::Enter) {
        confirms.write(ConfirmSignOut);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn confirm(
    mut confirms: MessageReader<ConfirmSignOut>,
    panels: Res<OpenPanels>,
    client: Option<Res<ClientHandle>>,
    time: Res<Time>,
    mut card: ResMut<SignOutCard>,
    mut leaves: MessageWriter<CallControlMsg>,
    mut sign_outs: MessageWriter<SignOutRequested>,
) {
    if confirms.read().count() == 0 || !panels.sign_out {
        return;
    }
    let Some(client) = client else {
        return;
    };
    let step = client.core().confirm_sign_out(time.elapsed());
    card.0 = *client.core().sign_out_card().snapshot();
    act(step, &mut leaves, &mut sign_outs, None);
}

/// Sign out once the call has ended, or once the core stops waiting for it. Asks the core only
/// while it is leaving the call, on the frame a new call state wakes, or at the deadline its
/// last [`SignOutStep::Wait`] gave ([`crate::redraw::NextFrame::within`]): no standing tick.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn finish_leaving_call(
    client: Option<Res<ClientHandle>>,
    time: Res<Time>,
    mut card: ResMut<SignOutCard>,
    mut leaves: MessageWriter<CallControlMsg>,
    mut sign_outs: MessageWriter<SignOutRequested>,
    next: Option<ResMut<crate::redraw::NextFrame>>,
) {
    let (Some(client), SignOutStage::LeavingCall) = (client, card.stage()) else {
        return;
    };
    let step = client.core().poll_sign_out(time.elapsed());
    let latest = *client.core().sign_out_card().snapshot();
    if card.0 != latest {
        card.0 = latest;
    }
    act(step, &mut leaves, &mut sign_outs, next);
}

/// Do what the core's flow says.
fn act(
    step: SignOutStep,
    leaves: &mut MessageWriter<CallControlMsg>,
    sign_outs: &mut MessageWriter<SignOutRequested>,
    next: Option<ResMut<crate::redraw::NextFrame>>,
) {
    match step {
        SignOutStep::Idle => {}
        SignOutStep::LeaveCall => {
            leaves.write(CallControlMsg::from(CallControlRequest::Leave));
        }
        // Sign out on time even if the call never answers.
        SignOutStep::Wait(remaining) => {
            if let Some(mut next) = next {
                next.within(remaining);
            }
        }
        SignOutStep::SignOut => {
            sign_outs.write(SignOutRequested);
        }
    }
}
