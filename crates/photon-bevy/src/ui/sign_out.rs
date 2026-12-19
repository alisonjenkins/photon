//! The sign-out card: asks before signing out, and warns when this device holds the only copy
//! of the keys to its encrypted history.
//!
//! Ctrl+Alt+Shift+O opens or closes it. While it is open it holds the keyboard
//! ([`FocusStop::SignOut`]): Enter signs out and Escape keeps the session. In a call, the call is
//! left first so the others see this account go.

mod view;

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use photon_api::session::SessionState;
use photon_core::sign_out::{SignOutFlow, SignOutStep};

use crate::call::controls::{CallControlMsg, CallControlRequest};
use crate::client_bridge::{SessionShown, SignOutRequested};
use crate::frontend::{BevyFrontend, ShownCall};
use crate::ui::focus::{FocusSet, FocusStop, GateStops, OpenPanels, UiFocus};
use crate::ui::keymap::{Keymap, Shortcut};

pub use photon_core::sign_out::{LEAVE_CALL_TIMEOUT, loses_history};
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

/// Where the card stands: the core's sign-out flow, held for the systems and the view.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SignOutCard(pub SignOutFlow);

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
            .init_resource::<BevyFrontend>()
            .add_systems(
                Update,
                (
                    (shortcut_and_escape, close_card, open_card)
                        .chain()
                        .before(FocusSet),
                    (handle_keys, confirm, finish_leaving_call)
                        .chain()
                        .after(FocusSet),
                ),
            );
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
        if card.0.is_asking() && (toggle || keys.just_pressed(KeyCode::Escape)) {
            cancel.write(CloseSignOut);
        }
    } else if toggle {
        open.write(OpenSignOutRequested);
    }
}

/// A close request while asking, or the session ending under the card, closes it.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn close_card(
    mut closes: MessageReader<CloseSignOut>,
    shown: Res<SessionShown>,
    card: Res<SignOutCard>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
) {
    let asked = closes.read().count() > 0 && card.0.is_asking();
    let ended = shown.is_signed_out() || matches!(shown.vm().state, SessionState::SigningIn);
    if panels.sign_out && (asked || ended) {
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
) {
    if requests.read().count() == 0 || panels.sign_out {
        return;
    }
    if !shown.is_signed_in()
        || panels.gate != GateStops::Open
        || panels.create_room
        || panels.start_dm
        || panels.room_switcher
        || panels.device_picker
        || panels.delete_confirm
        || panels.image_viewer
        || panels.profile
        || panels.profile_editor
        || panels.emoji_picker
    {
        return;
    }
    panels.sign_out = true;
    *card = SignOutCard::default();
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
    call: ShownCall,
    time: Res<Time>,
    mut card: ResMut<SignOutCard>,
    mut leaves: MessageWriter<CallControlMsg>,
    mut sign_outs: MessageWriter<SignOutRequested>,
) {
    if confirms.read().count() == 0 || !panels.sign_out {
        return;
    }
    let step = card.0.confirm(time.elapsed(), call.vm());
    act(step, &mut leaves, &mut sign_outs, None);
}

/// Sign out once the call has ended, or once it has had [`LEAVE_CALL_TIMEOUT`] to.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn finish_leaving_call(
    call: ShownCall,
    time: Res<Time>,
    mut card: ResMut<SignOutCard>,
    mut leaves: MessageWriter<CallControlMsg>,
    mut sign_outs: MessageWriter<SignOutRequested>,
    next: Option<ResMut<crate::redraw::NextFrame>>,
) {
    let step = card.0.poll(time.elapsed(), call.vm());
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
