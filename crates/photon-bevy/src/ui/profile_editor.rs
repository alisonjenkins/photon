//! The profile editor: one's own name, status, about text and time zone (spec 018 US3).
//!
//! "Edit profile" on one's own card asks for it ([`OpenProfileEditorRequested`]). It opens in
//! front of the card with each field filled from the card, and holds the keyboard
//! ([`FocusStop::ProfileField`]): Tab walks the fields and the buttons, Enter in a field or on
//! "Save" saves, and Escape or "Cancel" closes it. Save sends only the fields that changed
//! ([`ProfileDraft::edits_from`]) and the editor closes once they are saved; a refused save
//! keeps the editor and its text, with the reason. The card closing closes the editor too.

mod view;

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use photon_api::profiles::{ProfileDraft, ProfileDraftField};

use crate::client_bridge::{BridgeSet, ProfileSaved, SaveProfileRequested};
use crate::frontend::BevyFrontend;
use crate::ui::draft_sync::load_text;
use crate::ui::focus::{FocusSet, FocusStop, OpenPanels, UiFocus};

pub use view::ProfileEditorViewPlugin;

/// Marks one of the editor's text fields.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileEditorField(pub ProfileDraftField);

/// Ask for the editor over one's own open card. Ignored for anyone else's card.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct OpenProfileEditorRequested;

/// Save what the fields hold: the button, or Enter.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct SubmitProfileEditor;

/// Close the editor without saving.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct CancelProfileEditor;

/// What the editor started from, and how its save is going.
#[derive(Resource, Debug, Default)]
pub struct ProfileEditor {
    /// The draft the fields were filled with; `None` while the editor is shut.
    shown: Option<ProfileDraft>,
    saving: bool,
    failure: Option<String>,
}

impl ProfileEditor {
    /// The line under the buttons: progress, then why the save was refused.
    #[must_use]
    pub fn status_line(&self) -> String {
        if self.saving {
            "Saving…".to_owned()
        } else {
            self.failure.clone().unwrap_or_default()
        }
    }
}

/// The editor's logic. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProfileEditorPlugin;

impl Plugin for ProfileEditorPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenProfileEditorRequested>()
            .add_message::<SubmitProfileEditor>()
            .add_message::<CancelProfileEditor>()
            .init_resource::<ProfileEditor>()
            .add_systems(
                Update,
                (
                    (escape_cancels, open_editor)
                        .chain()
                        .after(BridgeSet)
                        .before(FocusSet),
                    (handle_keys, submit, cancel, follow_save, close_with_card)
                        .chain()
                        .after(FocusSet),
                ),
            );
    }
}

fn close(
    editor: &mut ProfileEditor,
    panels: &mut OpenPanels,
    focus: &mut UiFocus,
    input: &mut InputFocus,
) {
    *editor = ProfileEditor::default();
    panels.profile_editor = false;
    if matches!(
        focus.stop,
        FocusStop::ProfileField(_) | FocusStop::ProfileSave | FocusStop::ProfileCancel
    ) {
        focus.stop = FocusStop::Profile;
        input.clear();
    }
}

/// Escape closes the editor and leaves the card. It takes the key so neither the card nor the
/// focus model also acts on it.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn escape_cancels(
    keys: Option<ResMut<ButtonInput<KeyCode>>>,
    panels: Res<OpenPanels>,
    mut cancels: MessageWriter<CancelProfileEditor>,
) {
    let Some(mut keys) = keys else {
        return;
    };
    if panels.profile_editor && keys.clear_just_pressed(KeyCode::Escape) {
        cancels.write(CancelProfileEditor);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "profile_editor.open", skip_all)]
fn open_editor(
    mut requests: MessageReader<OpenProfileEditorRequested>,
    gui: Res<BevyFrontend>,
    mut editor: ResMut<ProfileEditor>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    mut fields: Query<(Entity, &ProfileEditorField, &mut EditableText)>,
) {
    if requests.read().count() == 0 || panels.profile_editor {
        return;
    }
    let Some(card) = gui.shown_profile().filter(|card| card.is_me) else {
        tracing::debug!("the editor opens only over one's own card");
        return;
    };
    let shown = ProfileDraft::of(card);
    let mut first = None;
    for (entity, field, mut text) in &mut fields {
        load_text(&mut text, shown.field(field.0));
        if field.0 == ProfileDraftField::Name {
            first = Some(entity);
        }
    }
    *editor = ProfileEditor {
        shown: Some(shown),
        ..ProfileEditor::default()
    };
    panels.profile_editor = true;
    focus.stop = FocusStop::ProfileField(ProfileDraftField::Name);
    match first {
        Some(entity) => input.set(entity, FocusCause::Navigated),
        None => input.clear(),
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn handle_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    focus: Res<UiFocus>,
    mut submit: MessageWriter<SubmitProfileEditor>,
    mut cancel: MessageWriter<CancelProfileEditor>,
) {
    let Some(keys) = keys else {
        return;
    };
    let enter = keys.just_pressed(KeyCode::Enter);
    let press = enter || keys.just_pressed(KeyCode::Space);
    match focus.stop {
        FocusStop::ProfileField(_) if enter => {
            submit.write(SubmitProfileEditor);
        }
        FocusStop::ProfileSave if press => {
            submit.write(SubmitProfileEditor);
        }
        FocusStop::ProfileCancel if press => {
            cancel.write(CancelProfileEditor);
        }
        _ => {}
    }
}

/// What the fields hold now.
fn typed(fields: &Query<(Entity, &ProfileEditorField, &mut EditableText)>) -> ProfileDraft {
    let mut draft = ProfileDraft::default();
    for (_, field, text) in fields {
        *draft.field_mut(field.0) = text.value().to_string();
    }
    draft
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
#[tracing::instrument(name = "profile_editor.submit", skip_all)]
fn submit(
    mut submits: MessageReader<SubmitProfileEditor>,
    mut editor: ResMut<ProfileEditor>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    fields: Query<(Entity, &ProfileEditorField, &mut EditableText)>,
    mut saves: MessageWriter<SaveProfileRequested>,
) {
    if submits.read().count() == 0 || !panels.profile_editor || editor.saving {
        return;
    }
    let Some(shown) = editor.shown.as_ref() else {
        return;
    };
    let edits = typed(&fields).edits_from(shown);
    if edits.is_empty() {
        tracing::debug!("nothing changed: the editor closes");
        close(&mut editor, &mut panels, &mut focus, &mut input);
        return;
    }
    editor.saving = true;
    editor.failure = None;
    saves.write(SaveProfileRequested { edits });
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn cancel(
    mut cancels: MessageReader<CancelProfileEditor>,
    mut editor: ResMut<ProfileEditor>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
) {
    if cancels.read().count() == 0 || !panels.profile_editor {
        return;
    }
    close(&mut editor, &mut panels, &mut focus, &mut input);
}

/// A save that ended closes the editor, or shows why it was refused.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn follow_save(
    mut saved: MessageReader<ProfileSaved>,
    mut editor: ResMut<ProfileEditor>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
) {
    let Some(ProfileSaved(result)) = saved.read().last() else {
        return;
    };
    if !panels.profile_editor {
        return;
    }
    match result {
        Ok(()) => close(&mut editor, &mut panels, &mut focus, &mut input),
        Err(failure) => {
            tracing::debug!(%failure, "profile save refused");
            editor.saving = false;
            editor.failure = Some(failure.to_string());
        }
    }
}

/// The card closing (signing out, Close) takes the editor with it.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn close_with_card(
    gui: Res<BevyFrontend>,
    mut editor: ResMut<ProfileEditor>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
) {
    if panels.profile_editor && gui.shown_profile().is_none_or(|card| !card.is_me) {
        close(&mut editor, &mut panels, &mut focus, &mut input);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_line_shows_progress_then_the_refusal() {
        let mut editor = ProfileEditor::default();
        assert_eq!(editor.status_line(), "");
        editor.failure = Some("That is not a time zone".to_owned());
        assert_eq!(editor.status_line(), "That is not a time zone");
        editor.saving = true;
        assert_eq!(editor.status_line(), "Saving…");
    }
}
