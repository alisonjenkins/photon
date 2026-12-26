//! The composer (T081): a text field under the timeline.
//!
//! Enter sends and Shift+Enter starts a new line. A pasted picture waiting on the draft (see
//! [`crate::ui::paste`]) goes first, and the typed text follows once the server has it. The text is cleared only once the client
//! has accepted the message, so a failed send keeps what the user wrote; why it failed shows
//! as text under the field.
//!
//! There is one field, shared by every room and thread. What is typed and not yet sent stays
//! with the room or thread it was written in, as a draft the core owns: opening another one
//! points the field at that draft ([`DraftField`]), so a draft never goes to the wrong room.
//!
//! The field is a Bevy `EditableText` marked [`ComposerInput`]: an editor that draws the text
//! and takes the keys. Which keys reach it is the focus model's business ([`UiFocus`]); this
//! module only reads the keys while the composer has the focus.

use photon_api::strings::MessageId;
use photon_core::strings;
use std::collections::HashMap;

use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle, TextEdit};
use bevy::ui_widgets::TextInput;
use photon_client::{CustomEmoji, Mention, MentionTarget as ClientMentionTarget};
use photon_api::{DraftId, EventId};
use photon_core::links::room_link;
use photon_api::drafts::{DraftVm, DraftsApi, MentionTarget};
use photon_api::frontend::ComposerView;

use crate::client_bridge::{
    ClientHandle, EditMessageRequested, OutgoingState, RoomOpenState, SendFileRequested,
    SendMessageRequested, ThreadState,
};
use crate::ui::draft_sync::{DraftField, DraftSyncSet};
use crate::ui::edit::EditDraft;
use crate::ui::focus::{FocusSet, FocusStop, UiFocus};
use crate::ui::paste::AttachmentSending;
use crate::ui::reply::ReplyDraft;
use crate::ui::style::{FIELD_BACKGROUND, MUTED_TEXT, rounded};

/// The field's corners: softly rounded, as the redesign's cards are.
const FIELD_RADIUS: f32 = 12.0;

/// Marks the composer's `EditableText`.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct ComposerInput;

/// Marks the faint [`placeholder`] text laid over the empty field.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct ComposerPlaceholder;

/// The field's inner space, so the placeholder sits exactly where typed text starts.
const FIELD_PADDING_X: f32 = 14.0;
const FIELD_PADDING_Y: f32 = 13.0;

/// Ask for the composer's text to be sent: Enter in the field.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct SubmitComposer;

/// The message in flight: its text, so the field is cleared only if the user has not
/// changed it since, the room or thread it went to, and the event it replies to, so that
/// draft is dropped once it is sent.
#[derive(Resource, Debug, Default)]
struct SentText {
    text: Option<String>,
    to: Option<DraftId>,
    reply: Option<String>,
}

/// The composer as the contract sees it: it keeps the drafts the core last showed it. The
/// field's text is kept in step by [`crate::ui::draft_sync`].
#[derive(Debug, Default)]
pub struct ComposerPanel {
    shown: HashMap<DraftId, DraftVm>,
}

impl ComposerPanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The draft the core last showed for `id`.
    #[must_use]
    pub fn shown(&self, id: &DraftId) -> Option<&DraftVm> {
        self.shown.get(id)
    }
}

impl ComposerView for ComposerPanel {
    fn show_draft(&mut self, id: &DraftId, draft: &DraftVm) {
        self.shown.insert(id.clone(), draft.clone());
    }
}

/// The room or thread whose draft the field shows.
#[derive(Resource, Debug, Default)]
pub struct ComposerDrafts {
    shown: Option<DraftId>,
}

impl ComposerDrafts {
    /// The draft the field shows, while a room is shown.
    #[must_use]
    pub const fn shown(&self) -> Option<&DraftId> {
        self.shown.as_ref()
    }
}

/// The room shown now, open or still opening, and the thread open in it, if any.
fn shown_room_and_thread(
    open: &RoomOpenState,
    thread: &ThreadState,
) -> Option<(String, Option<String>)> {
    let room_id = match open {
        RoomOpenState::Idle => return None,
        RoomOpenState::Open(room) => &room.room_id,
        RoomOpenState::Opening { room_id }
        | RoomOpenState::Failed { room_id, .. }
        | RoomOpenState::Invited { room_id } => room_id,
    };
    let thread_root = thread
        .open
        .as_ref()
        .filter(|open| &open.room_id == room_id)
        .map(|open| open.root.clone());
    Some((room_id.clone(), thread_root))
}

/// The message to send for what the user typed: surrounding blank space removed, `None` when
/// nothing is left.
#[must_use]
pub fn compose(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// The people picked from the mention list whose names are still in the message, placed in
/// the trimmed body as the core's [`DraftsApi::outgoing`] places them. None when the draft does
/// not hold `text`, the field's text, as its spans would not line up.
fn sent_mentions(client: &ClientHandle, draft: &DraftId, text: &str) -> Vec<Mention> {
    let core = client.core();
    if *core.draft(draft).text != *text {
        tracing::warn!("composer draft out of step at send; message sent without mentions");
        return Vec::new();
    }
    core.outgoing(draft)
        .and_then(|out| out.message)
        .map(|message| message.mentions)
        .unwrap_or_default()
        .into_iter()
        .map(|span| Mention {
            target: match span.target {
                MentionTarget::User(user) => ClientMentionTarget::User(user.as_str().to_owned()),
                MentionTarget::Room => ClientMentionTarget::Room,
                MentionTarget::Group(members) => {
                    ClientMentionTarget::Group(members.iter().map(ToString::to_string).collect())
                }
                MentionTarget::Emoji(emoji) => ClientMentionTarget::Emoji(CustomEmoji {
                    address: emoji.picture.as_str().to_owned(),
                    name: emoji.name.to_string(),
                    says: emoji.says.to_string(),
                }),
                MentionTarget::OtherRoom(room) => {
                    ClientMentionTarget::RoomLink(room_link(room.as_str(), &[]))
                }
            },
            start: span.start,
            end: span.end,
        })
        .collect()
}

/// The line under the field: that a send is in progress, or why the last one failed.
#[must_use]
pub fn composer_notice(outgoing: &OutgoingState) -> String {
    if outgoing.in_flight || outgoing.texts_pending > 0 {
        strings::text(MessageId::Sending).to_owned()
    } else {
        outgoing
            .error
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default()
    }
}

/// The faint text in an empty field: whom a message goes to. Empty once anything is typed,
/// or with no room title to name.
#[must_use]
pub fn placeholder(title: &str, typed: &str) -> String {
    if typed.is_empty() && !title.is_empty() {
        format!("Message {title}")
    } else {
        String::new()
    }
}

/// The faint text in an empty field while a thread is open. Empty once anything is typed.
#[must_use]
pub fn thread_placeholder(typed: &str) -> String {
    if typed.is_empty() {
        strings::text(MessageId::ReplyInThread).to_owned()
    } else {
        String::new()
    }
}

/// The field for the view to spawn: a rounded frost pill on the glass card.
#[must_use]
pub fn input_bundle(font: TextFont) -> impl Bundle {
    (
        rounded(
            Node {
                width: percent(100),
                padding: UiRect::axes(px(FIELD_PADDING_X), px(FIELD_PADDING_Y)),
                ..default()
            },
            FIELD_RADIUS,
        ),
        BackgroundColor(FIELD_BACKGROUND),
        // Lifts the field off the card.
        BoxShadow::new(Color::BLACK.with_alpha(0.35), px(0), px(4), px(0), px(14)),
        children![
            (
                Node {
                    width: percent(100),
                    ..default()
                },
                TextInput,
                bevy::input_focus::tab_navigation::TabIndex(0),
                EditableText::new(""),
                TextLayout::no_wrap(),
                font.clone(),
                TextColor(Color::WHITE),
                TextCursorStyle::default(),
                ComposerInput,
            ),
            (
                Node {
                    position_type: PositionType::Absolute,
                    left: px(FIELD_PADDING_X),
                    top: px(FIELD_PADDING_Y),
                    ..default()
                },
                Text::new(""),
                font,
                TextLayout::no_wrap(),
                TextColor(MUTED_TEXT),
                Pickable::IGNORE,
                ComposerPlaceholder,
            ),
        ],
    )
}

/// The composer's logic: key handling, sending and clearing. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct ComposerPlugin;

impl Plugin for ComposerPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SubmitComposer>()
            .init_resource::<SentText>()
            .init_resource::<ComposerDrafts>()
            .add_systems(
                Update,
                (
                    point_at_draft.before(DraftSyncSet),
                    (
                        enter_submits.run_if(resource_exists::<ButtonInput<KeyCode>>),
                        submit_composer,
                        clear_when_sent,
                    )
                        .chain()
                        .after(DraftSyncSet),
                )
                    .after(FocusSet),
            );
    }
}

/// Another room or thread is shown: point the field at its draft. The sync puts that draft's
/// text in the field and keeps what was typed in the one left.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn point_at_draft(
    client: Option<Res<ClientHandle>>,
    open: Res<RoomOpenState>,
    thread: Res<ThreadState>,
    mut drafts: ResMut<ComposerDrafts>,
    mut commands: Commands,
    mut fields: Query<(Entity, Option<&mut DraftField>), With<ComposerInput>>,
) {
    let Some(client) = client else {
        return;
    };
    // With no room shown the field is not shown either: it keeps its text for the next one.
    let Some((room, thread_root)) = shown_room_and_thread(&open, &thread) else {
        return;
    };
    let shown = client
        .core()
        .composer_draft_id(&room, thread_root.as_deref());
    for (entity, field) in &mut fields {
        match field {
            Some(mut field) if field.want.as_ref() != Some(&shown) => {
                field.want = Some(shown.clone());
            }
            Some(_) => {}
            None => {
                commands
                    .entity(entity)
                    .insert(DraftField::new(shown.clone()));
            }
        }
    }
    if drafts.shown.as_ref() != Some(&shown) {
        drafts.shown = Some(shown);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn enter_submits(
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    mut inputs: Query<&mut EditableText, With<ComposerInput>>,
    mut submit: MessageWriter<SubmitComposer>,
) {
    if focus.stop != FocusStop::Composer || !keys.just_pressed(KeyCode::Enter) {
        return;
    }
    if keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight) {
        for mut input in &mut inputs {
            input.queue_edit(TextEdit::Insert("\n".into()));
        }
    } else {
        submit.write(SubmitComposer);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
#[tracing::instrument(name = "composer.submit", skip_all)]
fn submit_composer(
    mut submits: MessageReader<SubmitComposer>,
    mut inputs: Query<&mut EditableText, With<ComposerInput>>,
    open: Res<RoomOpenState>,
    thread: Res<ThreadState>,
    mut outgoing: ResMut<OutgoingState>,
    draft: Res<ReplyDraft>,
    mut editing: ResMut<EditDraft>,
    client: Option<Res<ClientHandle>>,
    drafts: Res<ComposerDrafts>,
    attachment: Option<ResMut<AttachmentSending>>,
    mut sent: ResMut<SentText>,
    mut requests: MessageWriter<SendMessageRequested>,
    mut edits: MessageWriter<EditMessageRequested>,
    mut files: MessageWriter<SendFileRequested>,
) {
    if submits.read().count() == 0 || outgoing.in_flight {
        return;
    }
    let RoomOpenState::Open(room) = &*open else {
        return;
    };
    let Some(mut input) = inputs.iter_mut().next() else {
        return;
    };
    let text = input.value().to_string();
    let body = compose(&text);
    if let Some(body) = &body
        && let Some(edit) = editing.0.take_if(|edit| edit.room_id == room.room_id)
    {
        input.clear();
        edits.write(EditMessageRequested {
            room_id: edit.room_id,
            event_id: edit.event_id,
            body: body.clone(),
        });
        return;
    }
    // The picture first; `paste` submits the text again once the server has it.
    if let Some(mut sending) = attachment
        && let (Some(client), Some(shown)) = (&client, drafts.shown())
        && let Some(file) = client.core().outgoing(shown).and_then(|out| out.file)
    {
        if sending.0.as_ref() != Some(shown) {
            sending.0 = Some(shown.clone());
            outgoing.error = None;
            files.write(SendFileRequested {
                room_id: room.room_id.clone(),
                thread_root: file.thread_root.map(|root| root.as_str().to_owned()),
                filename: file.filename,
                bytes: file.bytes,
            });
        }
        return;
    }
    let Some(body) = body else {
        return;
    };
    let thread_root = thread
        .open
        .as_ref()
        .filter(|open| open.room_id == room.room_id)
        .map(|open| open.root.clone());
    let in_reply_to = draft
        .0
        .as_ref()
        .filter(|reply| thread_root.is_none() && reply.room_id == room.room_id)
        .map(|reply| reply.event_id.clone());
    let to = client.as_ref().map(|client| {
        client
            .core()
            .composer_draft_id(&room.room_id, thread_root.as_deref())
    });
    let mentions = match (&client, &to) {
        (Some(client), Some(to)) => sent_mentions(client, to, &text),
        _ => Vec::new(),
    };
    *sent = SentText {
        text: Some(text),
        to,
        reply: in_reply_to.clone(),
    };
    requests.write(SendMessageRequested {
        room_id: room.room_id.clone(),
        body,
        thread_root,
        in_reply_to,
        mentions,
    });
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn clear_when_sent(
    client: Option<Res<ClientHandle>>,
    outgoing: Res<OutgoingState>,
    mut sent: ResMut<SentText>,
    drafts: Res<ComposerDrafts>,
    mut draft: ResMut<ReplyDraft>,
    mut seen: Local<u64>,
    mut inputs: Query<&mut EditableText, With<ComposerInput>>,
) {
    if outgoing.sent == *seen {
        return;
    }
    *seen = outgoing.sent;
    let replied = sent.reply.take();
    let to = sent.to.take();
    if let Some(replied) = &replied {
        if let (Some(client), Some(to)) = (&client, &to) {
            client.core().reply_sent(to, &EventId::new(replied.as_str()));
        }
        // The core has let it go too; the mirror need not wait a frame.
        if draft.0.as_ref().map(|reply| &reply.event_id) == Some(replied) {
            draft.0 = None;
        }
    }
    let Some(text) = sent.text.take() else {
        return;
    };
    if to != drafts.shown {
        // Sent from a room or thread left since: its kept draft is the sent text, unless
        // the user typed on before leaving.
        if let Some(to) = to
            && let Some(client) = client
            && *client.core().draft(&to).text == *text
        {
            client.core().clear_draft(&to);
        }
        return;
    }
    for mut input in &mut inputs {
        // Typed on since the send started: that text is new, keep it.
        if input.value().to_string() == text {
            input.clear();
        }
    }
}
