//! Keeps a Bevy text field and the core's draft for it the same.
//!
//! The core owns the text ([`photon_api::drafts::DraftsApi`]); the `EditableText` is only the
//! editor: it draws the text and takes the keys. A [`DraftField`] names the draft its field
//! shows. Each frame what the user typed goes to the core, and a draft the core changed (or
//! another draft the field was pointed at) goes back into the field.

use bevy::prelude::*;
use bevy::text::{EditableText, TextEdit};
use photon_api::DraftId;
use photon_api::drafts::{DraftEdit, DraftsApi};

use crate::client_bridge::ClientHandle;
use crate::ui::create_room::CreateRoomField;
use crate::ui::focus::FocusSet;
use crate::ui::sign_in::SignInField;
use crate::ui::start_dm::StartDmField;

/// The draft an `EditableText` shows.
#[derive(Component, Debug, Default)]
pub struct DraftField {
    /// The draft the field should show; set by whoever knows which one that is.
    pub want: Option<DraftId>,
    /// The draft the field's text is kept in step with now.
    bound: Option<DraftId>,
    /// The text both sides had at the last sync.
    synced: String,
}

impl DraftField {
    #[must_use]
    pub fn new(want: DraftId) -> Self {
        Self {
            want: Some(want),
            ..Self::default()
        }
    }

    /// The draft the field's text is kept in step with now.
    #[must_use]
    pub const fn bound(&self) -> Option<&DraftId> {
        self.bound.as_ref()
    }
}

/// Put `text` in the field, caret at the end.
pub fn load_text(input: &mut EditableText, text: &str) {
    input.clear();
    if !text.is_empty() {
        input.editor_mut().set_text(text);
        input.queue_edit(TextEdit::TextEnd(false));
    }
}

fn replace_all<C: DraftsApi>(core: &C, id: &DraftId, text: &str) {
    // ReplaceAll fits any text, so it cannot be refused.
    let _ = core.edit_draft(id, DraftEdit::ReplaceAll(text.to_owned()));
}

/// Both halves of the sync, for one field.
fn sync_field<C: DraftsApi>(core: &C, field: &mut DraftField, input: &mut EditableText) {
    let typed = input.value().to_string();
    if let Some(id) = &field.bound
        && typed != field.synced
    {
        replace_all(core, id, &typed);
        field.synced.clone_from(&typed);
    }
    if field.want != field.bound {
        let Some(want) = field.want.clone() else {
            field.bound = None;
            return;
        };
        let kept = core.draft(&want).text.to_string();
        if field.bound.is_none() && !typed.is_empty() && kept.is_empty() {
            // The field had text before it was bound: that text becomes the draft.
            replace_all(core, &want, &typed);
            field.synced = typed;
        } else {
            load_text(input, &kept);
            field.synced = kept;
        }
        field.bound = Some(want);
        return;
    }
    if let Some(id) = &field.bound {
        let kept = core.draft(id).text;
        if *kept != *field.synced {
            load_text(input, &kept);
            field.synced = kept.to_string();
        }
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn sync_drafts(
    client: Option<Res<ClientHandle>>,
    mut fields: Query<(&mut DraftField, &mut EditableText)>,
) {
    let Some(client) = client else {
        return;
    };
    for (mut field, mut input) in &mut fields {
        sync_field(&**client.core(), &mut field, &mut input);
    }
}

/// Give the form fields their drafts. The composer gives its own field its draft.
fn bind_form_fields(
    mut commands: Commands,
    create_room: Query<(Entity, &CreateRoomField), Added<CreateRoomField>>,
    start_dm: Query<Entity, Added<StartDmField>>,
    sign_in: Query<(Entity, &SignInField), Added<SignInField>>,
) {
    for (entity, field) in &create_room {
        let id = match field {
            CreateRoomField::Name => DraftId::CreateRoomName,
            CreateRoomField::Topic => DraftId::CreateRoomTopic,
        };
        commands.entity(entity).insert(DraftField::new(id));
    }
    for entity in &start_dm {
        commands
            .entity(entity)
            .insert(DraftField::new(DraftId::StartDmUser));
    }
    for (entity, field) in &sign_in {
        // A password is never a draft: it goes straight from the field to the core's sign-in.
        let id = match field {
            SignInField::Homeserver => DraftId::SignInHomeserver,
            SignInField::Username => DraftId::SignInUsername,
            SignInField::Password => continue,
        };
        commands.entity(entity).insert(DraftField::new(id));
    }
}

/// Binds fields to drafts and keeps them in step.
#[derive(Debug, Default, Clone, Copy)]
pub struct DraftSyncPlugin;

/// Runs after every system that edits a field's text.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct DraftSyncSet;

impl Plugin for DraftSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (bind_form_fields, sync_drafts)
                .chain()
                .in_set(DraftSyncSet)
                .after(FocusSet),
        );
    }
}
