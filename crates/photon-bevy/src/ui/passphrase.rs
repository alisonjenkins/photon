//! The passphrase prompt that opens the browser's secret store.
//!
//! The browser keeps the signed-in session sealed under a passphrase, so before anything else
//! the app asks for it: a new one (typed twice) on the first run, the saved one on later runs.
//! A wrong passphrase shows an error and asks again; "Forget saved sign-in" deletes the store
//! and starts over with a new passphrase.
//!
//! [`Gate`] holds the state, [`view_model`] turns it into text, and [`PassphrasePlugin`] runs
//! it against a [`VaultPort`] on the async bridge. Where no [`VaultHandle`] exists (every
//! native build) nothing here does anything and [`vault_open`] is true from the first frame.
//! While the gate is shut, the sign-in form's systems do not run, the focus model only offers
//! this prompt's fields, and the saved-session restore waits.
//!
//! Secrets: [`submit_passphrase`] moves both texts into [`Gate::submit`], which wraps them in
//! zeroing types at once, and clears the fields in the same frame. Bevy's text buffers are
//! not wiped when they are replaced, which is a known limit shared with the sign-in form.

pub use photon_core::passphrase as gate;
mod view;

use std::sync::Arc;

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;

use crate::client_bridge::SessionControl;
use crate::runtime::{AsyncBridge, Reply};
use crate::ui::focus::{FocusSet, FocusStop, GateStops, OpenPanels, UiFocus};
use gate::{Gate, Mode, Stage, VaultError, VaultPort};

pub use gate::{PromptFields, PromptView, view_model};

pub use view::PassphraseViewPlugin;

/// Which field an `EditableText` is.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassphraseField {
    Passphrase,
    Confirm,
}

/// The store behind the prompt. Present only where the store needs one.
#[derive(Resource, Clone)]
pub struct VaultHandle(pub Arc<dyn VaultPort>);

/// The prompt's state. Present exactly when [`VaultHandle`] was at start-up.
#[derive(Resource, Debug, Default)]
pub struct PassphraseGate(pub Gate);

/// The store's answer still to come. The gate runs one request at a time, so there is at most
/// one.
#[derive(Resource, Debug, Default)]
struct VaultAnswer(Option<Asked>);

#[derive(Debug)]
enum Asked {
    Exists(Reply<Result<bool, VaultError>>),
    Open(Reply<Result<(), VaultError>>),
    Forget(Reply<Result<(), VaultError>>),
}

/// Ask for the form to be submitted: the button, or Enter in a field.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct SubmitPassphrase;

/// Ask to delete the saved sign-in and start with a new passphrase.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct ForgetSavedSession;

/// Ask to look for the store again after the browser's storage could not be reached.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct RetryVault;

/// Which of the prompt's fields the focus model offers at `stage`.
#[must_use]
pub const fn gate_stops(stage: Stage) -> GateStops {
    match stage {
        Stage::Open => GateStops::Open,
        Stage::Checking | Stage::Working(_) => GateStops::Closed,
        Stage::Unavailable => GateStops::Retry,
        Stage::Ask(Mode::Unlock) => GateStops::Passphrase,
        Stage::Ask(Mode::Create) => GateStops::PassphraseAndConfirm,
    }
}

/// True when the store is open, or when this build has no prompt. The sign-in form's systems
/// run only then.
#[must_use]
#[allow(clippy::needless_pass_by_value)]
pub fn vault_open(gate: Option<Res<PassphraseGate>>) -> bool {
    gate.is_none_or(|gate| gate.0.allows_sign_in())
}

/// The prompt's logic: start-up probe, submit, forget and retry. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct PassphrasePlugin;

impl Plugin for PassphrasePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SubmitPassphrase>()
            .add_message::<ForgetSavedSession>()
            .add_message::<RetryVault>()
            .add_systems(Startup, begin_gate)
            .add_systems(
                First,
                take_vault_answer.run_if(resource_exists::<PassphraseGate>),
            )
            .add_systems(
                Update,
                sync_gate_stops
                    .before(FocusSet)
                    .run_if(resource_exists::<PassphraseGate>),
            )
            .add_systems(
                Update,
                (
                    enter_submits.run_if(resource_exists::<ButtonInput<KeyCode>>),
                    submit_passphrase,
                    forget_saved_session,
                    retry_vault,
                    keep_keys_off_the_form,
                    restore_when_open,
                )
                    .chain()
                    .after(FocusSet)
                    .run_if(resource_exists::<PassphraseGate>),
            );
    }
}

/// Ask the store whether it exists; the answer moves the gate on.
fn probe(vault: &VaultHandle, bridge: &AsyncBridge) -> VaultAnswer {
    VaultAnswer(Some(Asked::Exists(bridge.request(vault.0.exists()))))
}

/// Hand the store's answer to the gate once it has come. Runs at the start of the frame, so
/// the prompt shows the new stage in the frame the answer wakes.
fn take_vault_answer(mut answer: ResMut<VaultAnswer>, mut gate: ResMut<PassphraseGate>) {
    let Some(asked) = answer.0.as_mut() else {
        return;
    };
    // A request dropped unanswered means the executor stopped, so the app is closing.
    match asked {
        Asked::Exists(reply) => match reply.try_take() {
            Ok(None) => return,
            Ok(Some(result)) => {
                gate.0.probed(result);
                tracing::info!(stage = ?gate.0.stage(), "passphrase.probed");
            }
            Err(_) => {}
        },
        Asked::Open(reply) => match reply.try_take() {
            Ok(None) => return,
            Ok(Some(result)) => {
                gate.0.opened(result);
                tracing::info!(stage = ?gate.0.stage(), "passphrase.opened");
            }
            Err(_) => {}
        },
        Asked::Forget(reply) => match reply.try_take() {
            Ok(None) => return,
            Ok(Some(result)) => {
                gate.0.forgot(result);
                tracing::info!(stage = ?gate.0.stage(), "passphrase.forgot");
            }
            Err(_) => {}
        },
    }
    answer.0 = None;
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn begin_gate(
    mut commands: Commands,
    vault: Option<Res<VaultHandle>>,
    bridge: Option<Res<AsyncBridge>>,
) {
    let (Some(vault), Some(bridge)) = (vault, bridge) else {
        return;
    };
    commands.insert_resource(PassphraseGate::default());
    commands.insert_resource(probe(&vault, &bridge));
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn sync_gate_stops(gate: Res<PassphraseGate>, mut panels: ResMut<OpenPanels>) {
    let wanted = gate_stops(gate.0.stage());
    if panels.gate != wanted {
        panels.gate = wanted;
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn enter_submits(
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    gate: Res<PassphraseGate>,
    mut submit: MessageWriter<SubmitPassphrase>,
    mut forget: MessageWriter<ForgetSavedSession>,
    mut retry: MessageWriter<RetryVault>,
) {
    // Enter or Space presses the focused button, and only that one.
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::Space]) {
        match focus.stop {
            FocusStop::PassphraseSubmit => {
                submit.write(SubmitPassphrase);
                return;
            }
            FocusStop::PassphraseForget => {
                forget.write(ForgetSavedSession);
                return;
            }
            FocusStop::PassphraseRetry => {
                retry.write(RetryVault);
                return;
            }
            _ => {}
        }
    }
    if !keys.just_pressed(KeyCode::Enter) {
        return;
    }
    if matches!(
        focus.stop,
        FocusStop::Passphrase | FocusStop::PassphraseConfirm
    ) {
        submit.write(SubmitPassphrase);
    } else if gate.0.stage() == Stage::Unavailable {
        retry.write(RetryVault);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "passphrase.submit", skip_all)]
fn submit_passphrase(
    mut submits: MessageReader<SubmitPassphrase>,
    mut fields: Query<(&PassphraseField, &mut EditableText)>,
    mut gate: ResMut<PassphraseGate>,
    mut answer: ResMut<VaultAnswer>,
    vault: Res<VaultHandle>,
    bridge: Res<AsyncBridge>,
) {
    if submits.read().count() == 0 {
        return;
    }
    let mut passphrase = String::new();
    let mut confirm = String::new();
    for (field, input) in &fields {
        match field {
            PassphraseField::Passphrase => passphrase = input.value().to_string(),
            PassphraseField::Confirm => confirm = input.value().to_string(),
        }
    }
    let Some(attempt) = gate.0.submit(passphrase, confirm) else {
        return;
    };
    // Handed over: the fields no longer hold it.
    for (_, mut input) in &mut fields {
        input.clear();
    }
    let future = attempt.run(vault.0.as_ref());
    answer.0 = Some(Asked::Open(bridge.request(future)));
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "passphrase.forget", skip_all)]
fn forget_saved_session(
    mut requests: MessageReader<ForgetSavedSession>,
    mut fields: Query<&mut EditableText, With<PassphraseField>>,
    mut gate: ResMut<PassphraseGate>,
    mut answer: ResMut<VaultAnswer>,
    vault: Res<VaultHandle>,
    bridge: Res<AsyncBridge>,
) {
    if requests.read().count() == 0 || !gate.0.forget() {
        return;
    }
    for mut input in &mut fields {
        input.clear();
    }
    answer.0 = Some(Asked::Forget(bridge.request(vault.0.forget())));
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn retry_vault(
    mut requests: MessageReader<RetryVault>,
    mut gate: ResMut<PassphraseGate>,
    mut answer: ResMut<VaultAnswer>,
    vault: Res<VaultHandle>,
    bridge: Res<AsyncBridge>,
) {
    if requests.read().count() > 0 && gate.0.retry() {
        *answer = probe(&vault, &bridge);
    }
}

/// While the gate is shut nothing may take typing: the sign-in field that auto-focused at
/// start-up would otherwise receive the passphrase.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn keep_keys_off_the_form(
    gate: Res<PassphraseGate>,
    mut input: ResMut<InputFocus>,
    fields: Query<Entity, With<PassphraseField>>,
) {
    if !matches!(
        gate_stops(gate.0.stage()),
        GateStops::Closed | GateStops::Retry
    ) {
        return;
    }
    let on_prompt = input.get().is_some_and(|entity| fields.contains(entity));
    if input.get().is_some() && !on_prompt {
        input.clear();
    }
}

/// The saved session is restored once the store is open, not at start-up.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn restore_when_open(mut gate: ResMut<PassphraseGate>, mut control: SessionControl) {
    if gate.0.take_restore() {
        control.restore_at_start();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gate::VaultError;

    fn asking(mode: Mode) -> Gate {
        let mut gate = Gate::new();
        gate.probed(Ok(mode == Mode::Unlock));
        gate
    }

    #[test]
    fn nothing_is_focusable_while_the_store_works() {
        let mut gate = asking(Mode::Unlock);
        let _ = gate.submit("x".into(), String::new());
        assert_eq!(gate_stops(gate.stage()), GateStops::Closed);
    }

    #[test]
    fn a_wrong_passphrase_leaves_the_passphrase_field_focusable() {
        let mut gate = asking(Mode::Unlock);
        let _ = gate.submit("x".into(), String::new());
        gate.opened(Err(VaultError::WrongPassphrase));
        assert_eq!(gate_stops(gate.stage()), GateStops::Passphrase);
    }

    #[test]
    fn the_focus_model_offers_the_fields_the_prompt_shows() {
        assert_eq!(gate_stops(Stage::Open), GateStops::Open);
        assert_eq!(
            gate_stops(Stage::Ask(Mode::Create)),
            GateStops::PassphraseAndConfirm
        );
    }
}
