//! The recovery and key backup panel (T083): set up a backup and see its recovery key once,
//! restore from a recovery key or passphrase, and be told plainly when older messages cannot
//! be read.
//!
//! [`view_model`] turns the bridge's [`RecoveryFlow`] into text lines and a short list of
//! actions, with no Bevy in it. The user types in the panel's text field ([`RecoveryInput`]),
//! moves through the actions with Up and Down and picks one with Enter, while the focus model
//! ([`UiFocus`]) is on [`FocusStop::Recovery`] or the field has Bevy's [`InputFocus`]. A click on
//! an action's button picks it too; both arrive as [`RecoveryActionPicked`]. Ctrl+Alt+Shift+R opens or closes the panel. It
//! also opens by itself, once per sign-in, when this device lacks its keys: without them a new
//! session reads no history, and newer clients send it no new keys until it is verified.
//!
//! Secrets: what the user types becomes a [`RecoveryKey`] and the field is cleared in the same
//! frame, whether or not the attempt later succeeds. The new key never enters the view model;
//! the view reads it from the flow only while it is on screen, and Bevy's text buffers are not
//! wiped when they are replaced, which is a known limit.

mod view;

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use elementium_client::{BackupStatus, OlderHistory, RecoveryKey, RecoveryStatus};
use photon_api::encryption::{EncryptionFailure, EncryptionVm};
use photon_api::frontend::EncryptionView;
use photon_api::strings::MessageId;
use photon_core::strings;

use crate::client_bridge::{
    AuthState, EncryptionMirrorSet, RecoveryBusy, RecoveryFlow, RefreshEncryptionRequested,
    RestoreRecoveryRequested, SetupRecoveryRequested,
};
use crate::ui::focus::{FocusSet, FocusStop, OpenPanels, UiFocus};
use crate::ui::keymap::{Keymap, Shortcut};

pub use view::RecoveryViewPlugin;

/// The Bevy GUI's encryption area behind the contract.
///
/// It keeps the snapshot the core last handed over. The verification and recovery panels still
/// draw from the flows in [`crate::client_bridge`], which mirror the same snapshot.
#[derive(Debug, Default)]
pub struct EncryptionPanel {
    shown: EncryptionVm,
}

impl EncryptionPanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The snapshot the core last handed over.
    #[must_use]
    pub const fn shown(&self) -> &EncryptionVm {
        &self.shown
    }
}

impl EncryptionView for EncryptionPanel {
    fn show_encryption(&mut self, encryption: &EncryptionVm) {
        self.shown = encryption.clone();
    }
}

/// Marks the panel's text field, where the user types a recovery key or passphrase.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct RecoveryInput;

/// Something the user can do in the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAction {
    /// Turn on key backup. Anything typed in the field becomes its passphrase.
    SetUp,
    /// Restore from the key or passphrase typed in the field.
    Restore,
    /// The new key is written down: stop showing it.
    Done,
    Close,
}

impl RecoveryAction {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SetUp => strings::text(MessageId::SetUpBackup),
            Self::Restore => strings::text(MessageId::RestoreFromKey),
            Self::Done => strings::text(MessageId::KeyWrittenDown),
            Self::Close => strings::text(MessageId::Close),
        }
    }
}

/// What the panel shows. The new recovery key is not in it; the view reads that from
/// [`RecoveryFlow`] while [`RecoveryView::shows_key`] holds.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RecoveryView {
    /// One plain sentence saying where things stand, shown large.
    pub headline: &'static str,
    pub lines: Vec<String>,
    /// The last attempt's failure, shown apart from the status lines.
    pub error: Option<String>,
    pub actions: Vec<RecoveryAction>,
    pub shows_key: bool,
    pub shows_input: bool,
}

/// The action the user has highlighted, as an index into [`RecoveryView::actions`].
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct RecoverySelection(pub usize);

/// Ask for the panel to open, as Ctrl+Shift+K does when it is closed. The settings screen's
/// account page sends it.
#[derive(Message, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OpenRecoveryRequested;

/// The user picked an action, with Enter or a click on its button.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryActionPicked(pub RecoveryAction);

const fn headline(flow: &RecoveryFlow) -> &'static str {
    if flow.new_key.is_some() {
        return strings::text(MessageId::SaveNewKeyHeadline);
    }
    match flow.busy {
        Some(RecoveryBusy::SettingUp) => return strings::text(MessageId::SettingUpHeadline),
        Some(RecoveryBusy::Restoring) => return strings::text(MessageId::RestoringHeadline),
        None => {}
    }
    let Some(status) = &flow.status else {
        return strings::text(MessageId::CheckingHeadline);
    };
    match status.recovery {
        RecoveryStatus::Unknown => strings::text(MessageId::RecoveryKeyHeadline),
        RecoveryStatus::Disabled => strings::text(MessageId::ProtectHistoryHeadline),
        RecoveryStatus::Incomplete => strings::text(MessageId::UnlockHistoryHeadline),
        RecoveryStatus::Enabled => strings::text(MessageId::BackedUpHeadline),
    }
}

fn status_lines(status: &elementium_client::EncryptionStatus) -> Vec<String> {
    let recovery = match status.recovery {
        RecoveryStatus::Unknown => strings::text(MessageId::RecoveryChecking),
        RecoveryStatus::Disabled => strings::text(MessageId::RecoveryNotSetUp),
        RecoveryStatus::Incomplete => strings::text(MessageId::RecoveryIncomplete),
        RecoveryStatus::Enabled => strings::text(MessageId::RecoveryEnabled),
    }
    .to_owned();
    let backup = match &status.backup {
        BackupStatus::Disabled => strings::text(MessageId::BackupOff).to_owned(),
        BackupStatus::Enabled { version: Some(v) } => format!("Key backup: on (version {v})."),
        BackupStatus::Enabled { version: None } => strings::text(MessageId::BackupOn).to_owned(),
        BackupStatus::Restoring { .. } => strings::text(MessageId::BackupDownloading).to_owned(),
    };
    let history = match status.older_history {
        OlderHistory::Unknown => strings::text(MessageId::OlderChecking),
        OlderHistory::Available => strings::text(MessageId::OlderReadable),
        OlderHistory::NeedsKey => strings::text(MessageId::OlderNeedKey),
        OlderHistory::Unavailable => strings::text(MessageId::OlderUnavailable),
    }
    .to_owned();
    vec![recovery, backup, history]
}

/// What to show for `flow`.
#[must_use]
pub fn view_model(flow: &RecoveryFlow) -> RecoveryView {
    let mut lines = flow.status.as_ref().map_or_else(
        || vec![strings::text(MessageId::CheckingStatus).to_owned()],
        status_lines,
    );
    match flow.busy {
        Some(RecoveryBusy::SettingUp) => {
            lines.push(strings::text(MessageId::SettingUpBackup).to_owned());
        }
        Some(RecoveryBusy::Restoring) => {
            lines.push(strings::text(MessageId::RestoringKeys).to_owned());
        }
        None => {}
    }
    if flow.restored > 0 {
        lines.push(strings::text(MessageId::KeysRestored).to_owned());
    }
    let error = flow.error.as_ref().map(ToString::to_string);
    let headline = headline(flow);
    if flow.new_key.is_some() {
        lines.push(strings::text(MessageId::NewKeyBelow).to_owned());
        return RecoveryView {
            headline,
            lines,
            error,
            actions: vec![RecoveryAction::Done],
            shows_key: true,
            shows_input: false,
        };
    }
    let mut actions = if flow.busy.is_some() {
        Vec::new()
    } else {
        match flow.status.as_ref().map(|status| status.recovery) {
            Some(RecoveryStatus::Disabled) => vec![RecoveryAction::SetUp],
            Some(RecoveryStatus::Incomplete) => vec![RecoveryAction::Restore],
            Some(RecoveryStatus::Unknown) => vec![RecoveryAction::Restore, RecoveryAction::SetUp],
            Some(RecoveryStatus::Enabled) | None => Vec::new(),
        }
    };
    let shows_input = !actions.is_empty();
    actions.push(RecoveryAction::Close);
    RecoveryView {
        headline,
        lines,
        error,
        actions,
        shows_key: false,
        shows_input,
    }
}

/// The panel's logic: keys and messages. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct RecoveryPlugin;

impl Plugin for RecoveryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RecoverySelection>()
            .init_resource::<Keymap>()
            .add_message::<RecoveryActionPicked>()
            .add_message::<OpenRecoveryRequested>()
            .add_systems(
                Update,
                (
                    (
                        prompt_when_keys_missing.after(EncryptionMirrorSet),
                        open_panel,
                    )
                        .before(FocusSet),
                    (reset_selection, handle_keys, perform_picked)
                        .chain()
                        .after(FocusSet),
                ),
            );
    }
}

fn clear_inputs(inputs: &mut Query<&mut EditableText, With<RecoveryInput>>) {
    for mut input in inputs.iter_mut() {
        input.clear();
    }
}

/// Whether `flow` says this device lacks the keys its recovery holds.
#[must_use]
pub fn keys_missing(flow: &RecoveryFlow) -> bool {
    flow.status
        .as_ref()
        .is_some_and(|status| status.recovery == RecoveryStatus::Incomplete)
}

/// Open the panel the first time a sign-in finds this device missing its keys.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn prompt_when_keys_missing(
    auth: Res<AuthState>,
    flow: Res<RecoveryFlow>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    entities: Query<Entity, With<RecoveryInput>>,
    mut prompted: Local<bool>,
) {
    if !matches!(*auth, AuthState::SignedIn(_)) {
        *prompted = false;
        return;
    }
    if *prompted || !keys_missing(&flow) {
        return;
    }
    *prompted = true;
    tracing::info!("recovery.prompt: this device lacks its keys; opening the recovery panel");
    if panels.recovery {
        return;
    }
    panels.recovery = true;
    focus.stop = FocusStop::Recovery;
    match entities.iter().next() {
        Some(entity) => input.set(entity, FocusCause::Navigated),
        None => input.clear(),
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn open_panel(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    keymap: Res<Keymap>,
    auth: Res<AuthState>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    entities: Query<Entity, With<RecoveryInput>>,
    mut inputs: Query<&mut EditableText, With<RecoveryInput>>,
    mut refresh: MessageWriter<RefreshEncryptionRequested>,
    mut requests: MessageReader<OpenRecoveryRequested>,
) {
    let asked = requests.read().count() > 0;
    if !matches!(*auth, AuthState::SignedIn(_)) {
        return;
    }
    let toggled = keys.is_some_and(|keys| keymap.just_pressed(Shortcut::Recovery, &keys));
    if !(toggled || (asked && !panels.recovery)) {
        return;
    }
    if panels.recovery {
        panels.recovery = false;
        clear_inputs(&mut inputs);
        if focus.stop == FocusStop::Recovery {
            focus.stop = FocusStop::RoomList;
            input.clear();
        }
    } else {
        panels.recovery = true;
        focus.stop = FocusStop::Recovery;
        match entities.iter().next() {
            Some(entity) => input.set(entity, FocusCause::Navigated),
            None => input.clear(),
        }
        refresh.write(RefreshEncryptionRequested);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn reset_selection(
    flow: Res<RecoveryFlow>,
    mut selection: ResMut<RecoverySelection>,
    mut last: Local<Vec<RecoveryAction>>,
) {
    let actions = view_model(&flow).actions;
    if actions != *last {
        selection.0 = 0;
        *last = actions;
    }
}

/// What is typed, taken out of the field as a secret, or `None` when it is blank. The field
/// is cleared either way.
fn take_typed(inputs: &mut Query<&mut EditableText, With<RecoveryInput>>) -> Option<RecoveryKey> {
    let mut taken = None;
    for mut input in inputs.iter_mut() {
        let text = input.value().to_string();
        input.clear();
        if !text.trim().is_empty() && taken.is_none() {
            taken = Some(RecoveryKey::new(text));
        }
    }
    taken
}

/// Whether keys are meant for the panel: the focus model is on it, or Bevy's focus is on its
/// field, which is where the typing goes even when a click moved the model elsewhere.
fn panel_has_keys(
    panels: &OpenPanels,
    stop: FocusStop,
    input: &InputFocus,
    fields: &Query<Entity, With<RecoveryInput>>,
) -> bool {
    panels.recovery
        && (stop == FocusStop::Recovery
            || input.get().is_some_and(|entity| fields.contains(entity)))
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn handle_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    flow: Res<RecoveryFlow>,
    panels: Res<OpenPanels>,
    focus: Res<UiFocus>,
    input: Res<InputFocus>,
    fields: Query<Entity, With<RecoveryInput>>,
    mut selection: ResMut<RecoverySelection>,
    mut picked: MessageWriter<RecoveryActionPicked>,
) {
    let Some(keys) = keys else {
        return;
    };
    if !panel_has_keys(&panels, focus.stop, &input, &fields) {
        return;
    }
    let actions = view_model(&flow).actions;
    let count = actions.len();
    if count == 0 {
        return;
    }
    let mut index = selection.0.min(count.saturating_sub(1));
    if keys.just_pressed(KeyCode::ArrowDown) {
        index = index.saturating_add(1).checked_rem(count).unwrap_or(0);
    } else if keys.just_pressed(KeyCode::ArrowUp) {
        index = index
            .checked_sub(1)
            .unwrap_or_else(|| count.saturating_sub(1));
    }
    selection.set_if_neq(RecoverySelection(index));
    if !keys.just_pressed(KeyCode::Enter) {
        return;
    }
    if let Some(action) = actions.get(index).copied() {
        picked.write(RecoveryActionPicked(action));
    }
}

/// Does what was picked, from the keyboard or a click. An action the panel does not offer now
/// (a click that raced a change of state) is ignored.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn perform_picked(
    mut picked: MessageReader<RecoveryActionPicked>,
    mut flow: ResMut<RecoveryFlow>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    mut inputs: Query<&mut EditableText, With<RecoveryInput>>,
    mut setup: MessageWriter<SetupRecoveryRequested>,
    mut restore: MessageWriter<RestoreRecoveryRequested>,
) {
    for RecoveryActionPicked(action) in picked.read().copied() {
        if !panels.recovery || !view_model(&flow).actions.contains(&action) {
            continue;
        }
        match action {
            RecoveryAction::SetUp => {
                setup.write(SetupRecoveryRequested {
                    passphrase: take_typed(&mut inputs),
                });
            }
            RecoveryAction::Restore => match take_typed(&mut inputs) {
                Some(key) => {
                    restore.write(RestoreRecoveryRequested(key));
                }
                None => flow.error = Some(EncryptionFailure::EmptyRecoveryKey),
            },
            RecoveryAction::Done => flow.new_key = None,
            RecoveryAction::Close => {
                clear_inputs(&mut inputs);
                panels.recovery = false;
                focus.stop = FocusStop::RoomList;
                input.clear();
            }
        }
    }
}
