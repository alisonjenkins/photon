//! Replying to one message in the room.
//!
//! A message's Reply button asks for a [`ReplyRequested`]. The core keeps the reply with the
//! room's draft and words its "Replying to ..." pill; [`ReplyDraft`] mirrors the reply of the
//! draft the composer shows, which the composer sends with its next message. The pill's close
//! button, or Escape in the composer, drops the reply. Each room keeps its own: moving to
//! another room, or into a thread, shows that draft's reply, if it has one.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;

use photon_api::EventId;
use photon_api::drafts::{DraftsApi, ReplyVm};

use crate::client_bridge::{BridgeSet, ClientHandle, RoomOpenState, ThreadState};
use crate::ui::composer::ComposerInput;
use crate::ui::focus::{FocusSet, FocusStop, UiFocus};

/// Ask to start a reply to a message of the open room.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct ReplyRequested {
    pub event_id: String,
}

/// Ask to drop the reply being written.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct CancelReply;

/// The message the composer's next send answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub room_id: String,
    pub event_id: String,
    /// What the pill says, such as "Replying to Alice: lunch?".
    pub label: String,
}

/// The reply of the draft the composer shows, as the core keeps it.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct ReplyDraft(pub Option<Reply>);

/// Starting, cancelling and dropping replies. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct ReplyPlugin;

impl Plugin for ReplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ReplyRequested>()
            .add_message::<CancelReply>()
            .init_resource::<ReplyDraft>()
            .add_systems(
                Update,
                (
                    escape_cancels.run_if(resource_exists::<ButtonInput<KeyCode>>),
                    (start_reply, cancel_reply, mirror_reply).chain(),
                )
                    .chain()
                    .after(BridgeSet)
                    .before(FocusSet),
            );
    }
}

/// Escape in the composer drops the draft and stays in the composer. Without a draft it
/// goes on to the focus model, which moves to the room list.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn escape_cancels(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    draft: Res<ReplyDraft>,
    mut cancel: MessageWriter<CancelReply>,
) {
    if draft.0.is_some()
        && focus.stop == FocusStop::Composer
        && keys.clear_just_pressed(KeyCode::Escape)
    {
        cancel.write(CancelReply);
    }
}

/// The room whose composer draft can answer a message: the open room, outside a thread.
fn replying_room<'a>(open: &'a RoomOpenState, thread: &ThreadState) -> Option<&'a str> {
    match open {
        RoomOpenState::Open(room) if thread.open.is_none() => Some(&room.room_id),
        _ => None,
    }
}

/// The room whose draft the composer shows, open or still opening, when no thread is open:
/// its reply shows with the draft's text, before the room has finished opening.
fn shown_room<'a>(open: &'a RoomOpenState, thread: &ThreadState) -> Option<&'a str> {
    match open {
        RoomOpenState::Opening { room_id } if thread.open.is_none() => Some(room_id),
        _ => replying_room(open, thread),
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "reply.start", skip_all)]
fn start_reply(
    mut requests: MessageReader<ReplyRequested>,
    client: Option<Res<ClientHandle>>,
    open: Res<RoomOpenState>,
    thread: Res<ThreadState>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    composers: Query<Entity, With<ComposerInput>>,
) {
    let Some(request) = requests.read().last() else {
        return;
    };
    let (Some(client), Some(room)) = (client, replying_room(&open, &thread)) else {
        return;
    };
    let core = client.core();
    let draft = core.composer_draft_id(room, None);
    // The core says when the message is not shown.
    if core
        .reply_to(&draft, &EventId::new(request.event_id.as_str()))
        .is_none()
    {
        return;
    }
    focus.stop = FocusStop::Composer;
    if let Some(composer) = composers.iter().next() {
        input.set(composer, FocusCause::Navigated);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn cancel_reply(
    mut cancels: MessageReader<CancelReply>,
    client: Option<Res<ClientHandle>>,
    open: Res<RoomOpenState>,
    thread: Res<ThreadState>,
) {
    if cancels.read().count() == 0 {
        return;
    }
    if let (Some(client), Some(room)) = (client, replying_room(&open, &thread)) {
        let core = client.core();
        core.cancel_reply(&core.composer_draft_id(room, None));
    }
}

/// Keep [`ReplyDraft`] the core's reply of the draft the composer shows.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_reply(
    client: Option<Res<ClientHandle>>,
    open: Res<RoomOpenState>,
    thread: Res<ThreadState>,
    mut draft: ResMut<ReplyDraft>,
) {
    let shown = client.zip(shown_room(&open, &thread)).and_then(|(client, room)| {
        let core = client.core();
        let reply = core.reply(&core.composer_draft_id(room, None))?;
        Some(mirrored(room, &reply))
    });
    if draft.0 != shown {
        draft.0 = shown;
    }
}

fn mirrored(room: &str, reply: &ReplyVm) -> Reply {
    Reply {
        room_id: room.to_owned(),
        event_id: reply.event.as_str().to_owned(),
        label: reply.label.to_string(),
    }
}
