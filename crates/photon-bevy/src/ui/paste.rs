//! Pasting a picture into the composer, as Discord and Slack do.
//!
//! Ctrl+V (Cmd+V, or Shift+Insert) in the composer reads the clipboard through
//! [`ClipboardImages`]. When it holds a picture, such as a screenshot, the picture becomes the
//! [`PendingAttachment`]: a preview above the field, with its name and size. Enter sends it
//! through the same upload as the Attach button, then sends whatever was typed as its own
//! message. Escape, or the preview's close button, drops it, and so does opening another room.
//! A clipboard holding only text attaches nothing, and the field pastes the text as usual.
//!
//! Reading the clipboard is `photon_native::clipboard`'s, shared with every GUI.

use std::sync::Arc;

use bevy::prelude::*;
use elementium_platform::BoxFuture;

use crate::client_bridge::{BridgeSet, OutgoingState, RoomOpenState};
use crate::client_port::ClientPortError;
use crate::runtime::{AsyncBridge, Reply};
use crate::ui::attach::MAX_ATTACH_BYTES;
use crate::ui::composer::{ComposerInput, SubmitComposer, compose};
use crate::ui::edit::EditDraft;
use crate::ui::focus::{FocusSet, FocusStop, UiFocus};
use crate::ui::reply::ReplyDraft;
use crate::ui::media::texture_of;

pub use photon_native::clipboard::{PREVIEW_SIDE, PastedImage, attachment_label, from_file, from_rgba};

/// A pasted picture waiting above the composer for Enter.
#[derive(Debug, Clone)]
pub struct Attachment {
    /// The room it was pasted in; it goes nowhere else.
    pub room_id: String,
    pub image: PastedImage,
    /// Handed to the client and not yet accepted or refused.
    pub sending: bool,
}

/// The picture the composer's next send carries, if any.
#[derive(Resource, Debug, Default)]
pub struct PendingAttachment(pub Option<Attachment>);

/// A paste that found a picture, or why the picture cannot be attached.
#[derive(Message, Debug)]
pub struct ImagePasted(pub Result<PastedImage, ClientPortError>);

/// Ask to drop the pasted picture: the preview's close button.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct RemoveAttachment;

/// Reads a picture off the clipboard: `Ok(None)` when it holds none. Tests swap in a
/// stand-in.
type ReadClipboard =
    dyn Fn() -> BoxFuture<'static, Result<Option<PastedImage>, ClientPortError>> + Send + Sync;

/// Where pasted pictures come from: the system clipboard unless a test says otherwise.
#[derive(Resource, Clone)]
pub struct ClipboardImages(Arc<ReadClipboard>);

impl ClipboardImages {
    pub fn new(
        read: impl Fn() -> BoxFuture<'static, Result<Option<PastedImage>, ClientPortError>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self(Arc::new(read))
    }

    fn read(&self) -> BoxFuture<'static, Result<Option<PastedImage>, ClientPortError>> {
        (self.0)()
    }
}

impl Default for ClipboardImages {
    fn default() -> Self {
        Self::new(|| Box::pin(photon_native::clipboard::read_clipboard(MAX_ATTACH_BYTES)))
    }
}

/// The clipboard read under way, if any; a second Ctrl+V meanwhile is ignored.
#[derive(Resource, Debug, Default)]
struct Reading(Option<Reply<Result<Option<PastedImage>, ClientPortError>>>);

/// Reading pasted pictures and carrying them to the send. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct PastePlugin;

impl Plugin for PastePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ImagePasted>()
            .add_message::<RemoveAttachment>()
            .add_message::<SubmitComposer>()
            .init_resource::<PendingAttachment>()
            .init_resource::<ClipboardImages>()
            .init_resource::<Reading>()
            .add_systems(
                Update,
                (
                    paste_keys.run_if(resource_exists::<ButtonInput<KeyCode>>),
                    take_clipboard,
                    take_pasted,
                    escape_removes.run_if(resource_exists::<ButtonInput<KeyCode>>),
                    remove_requested,
                    drop_in_another_room,
                    follow_the_send,
                )
                    .chain()
                    .after(BridgeSet)
                    .before(FocusSet),
            );
    }
}

/// Ctrl+V, Cmd+V or Shift+Insert. Alt is left out: Ctrl+Alt+Shift+V verifies the device.
fn paste_chord(keys: &ButtonInput<KeyCode>) -> bool {
    let held = |left, right| keys.pressed(left) || keys.pressed(right);
    if held(KeyCode::AltLeft, KeyCode::AltRight) {
        return false;
    }
    let command = held(KeyCode::ControlLeft, KeyCode::ControlRight)
        || held(KeyCode::SuperLeft, KeyCode::SuperRight);
    (command && keys.just_pressed(KeyCode::KeyV))
        || (held(KeyCode::ShiftLeft, KeyCode::ShiftRight) && keys.just_pressed(KeyCode::Insert))
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "paste.keys", skip_all)]
fn paste_keys(
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    room: Res<RoomOpenState>,
    source: Res<ClipboardImages>,
    mut reading: ResMut<Reading>,
    bridge: Res<AsyncBridge>,
) {
    if focus.stop != FocusStop::Composer
        || reading.0.is_some()
        || !matches!(*room, RoomOpenState::Open(_))
        || !paste_chord(&keys)
    {
        return;
    }
    reading.0 = Some(bridge.request(source.read()));
}

/// Hand a finished clipboard read on as an [`ImagePasted`]. Runs before [`take_pasted`], which
/// reads it in the same frame.
fn take_clipboard(mut reading: ResMut<Reading>, mut pasted: MessageWriter<ImagePasted>) {
    let Some(reply) = reading.0.as_mut() else {
        return;
    };
    let result = match reply.try_take() {
        Ok(None) => return,
        Ok(Some(result)) => result,
        Err(_) => {
            tracing::warn!("clipboard read dropped before it finished");
            reading.0 = None;
            return;
        }
    };
    reading.0 = None;
    match result {
        Ok(Some(image)) => {
            pasted.write(ImagePasted(Ok(image)));
        }
        Ok(None) => tracing::debug!("no picture on the clipboard"),
        // Said under the field: the user pasted a picture and it will not go.
        Err(error @ ClientPortError::FileTooLarge { .. }) => {
            pasted.write(ImagePasted(Err(error)));
        }
        // Every text paste reads the clipboard too, so a clipboard that cannot be read
        // is logged, not shown.
        Err(error) => {
            tracing::warn!(%error, cause = ?std::error::Error::source(&error), "clipboard not read");
        }
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn take_pasted(
    mut pasted: MessageReader<ImagePasted>,
    room: Res<RoomOpenState>,
    mut pending: ResMut<PendingAttachment>,
    mut outgoing: ResMut<OutgoingState>,
) {
    for ImagePasted(result) in pasted.read() {
        let RoomOpenState::Open(room) = &*room else {
            continue;
        };
        // A picture being sent stays until the server answers.
        if pending
            .0
            .as_ref()
            .is_some_and(|attachment| attachment.sending)
        {
            continue;
        }
        match result {
            Ok(image) => {
                tracing::debug!(bytes = image.bytes.len(), "picture attached");
                outgoing.error = None;
                pending.0 = Some(Attachment {
                    room_id: room.room_id.clone(),
                    image: image.clone(),
                    sending: false,
                });
            }
            Err(error) => {
                tracing::warn!(%error, "picture not attached");
                outgoing.error = Some(clone_error(error));
            }
        }
    }
}

/// `ClientPortError` holds a boxed source and is not `Clone`; keep what the user is shown.
fn clone_error(error: &ClientPortError) -> ClientPortError {
    match error {
        ClientPortError::FileTooLarge {
            filename,
            limit_mib,
        } => ClientPortError::FileTooLarge {
            filename: filename.clone(),
            limit_mib: *limit_mib,
        },
        other => ClientPortError::Failed {
            operation: "Pasting a picture",
            source: Box::new(std::io::Error::other(other.to_string())),
        },
    }
}

/// Escape in the composer drops the picture and stays in the composer. A reply or an edit
/// being written goes first, so Escape undoes the latest thing on top of the field.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn escape_removes(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    reply: Option<Res<ReplyDraft>>,
    edit: Option<Res<EditDraft>>,
    mut pending: ResMut<PendingAttachment>,
) {
    let removable = pending
        .0
        .as_ref()
        .is_some_and(|attachment| !attachment.sending);
    let drafting =
        reply.is_some_and(|draft| draft.0.is_some()) || edit.is_some_and(|draft| draft.0.is_some());
    if removable
        && !drafting
        && focus.stop == FocusStop::Composer
        && keys.clear_just_pressed(KeyCode::Escape)
    {
        pending.0 = None;
    }
}

fn remove_requested(
    mut removes: MessageReader<RemoveAttachment>,
    mut pending: ResMut<PendingAttachment>,
) {
    if removes.read().count() > 0
        && pending
            .0
            .as_ref()
            .is_some_and(|attachment| !attachment.sending)
    {
        pending.0 = None;
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn drop_in_another_room(room: Res<RoomOpenState>, mut pending: ResMut<PendingAttachment>) {
    let Some(attachment) = &pending.0 else {
        return;
    };
    let same = matches!(&*room, RoomOpenState::Open(open) if open.room_id == attachment.room_id);
    if !same {
        pending.0 = None;
    }
}

/// Once the server takes the picture, drop it and send the typed text after it. A refusal
/// keeps both, to try again.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn follow_the_send(
    outgoing: Res<OutgoingState>,
    mut pending: ResMut<PendingAttachment>,
    mut seen: Local<u64>,
    inputs: Query<&bevy::text::EditableText, With<ComposerInput>>,
    mut submit: MessageWriter<SubmitComposer>,
) {
    let sending = pending
        .0
        .as_ref()
        .is_some_and(|attachment| attachment.sending);
    if outgoing.files_sent != *seen {
        *seen = outgoing.files_sent;
        if sending {
            pending.0 = None;
            let typed = inputs
                .iter()
                .next()
                .and_then(|input| compose(&input.value().to_string()));
            if typed.is_some() {
                submit.write(SubmitComposer);
            }
        }
        return;
    }
    if sending
        && !outgoing.in_flight
        && outgoing.error.is_some()
        && let Some(attachment) = pending.0.as_mut()
    {
        attachment.sending = false;
    }
}

/// Marks the preview card above the composer.
#[derive(Component, Debug, Default)]
pub struct AttachmentPreview;

/// Marks the preview's picture.
#[derive(Component, Debug, Default)]
pub struct AttachmentThumbnail;

/// Marks the preview's line of text.
#[derive(Component, Debug, Default)]
pub struct AttachmentText;

/// Marks the preview's close button.
#[derive(Component, Debug, Default)]
pub struct AttachmentClose;

/// The preview's largest box on screen, in logical pixels.
const PREVIEW_BOX: Vec2 = Vec2::new(200.0, 120.0);

/// The size to draw a preview of `size` pixels: as large as fits [`PREVIEW_BOX`], never
/// enlarged.
#[must_use]
#[allow(
    clippy::arithmetic_side_effects,
    reason = "floats: the box only shrinks a picture, and cannot overflow"
)]
pub fn preview_box(size: UVec2) -> Vec2 {
    let size = size.as_vec2().max(Vec2::ONE);
    let scale = (PREVIEW_BOX.x / size.x)
        .min(PREVIEW_BOX.y / size.y)
        .min(1.0);
    size * scale
}

/// The card for the timeline view to spawn above the composer: hidden until a picture is
/// pasted.
#[must_use]
pub fn attachment_preview(font: TextFont) -> impl Bundle {
    use crate::ui::style::{MUTED_TEXT, SECONDARY_BUTTON, radius, rounded};
    (
        rounded(
            Node {
                display: Display::None,
                align_self: AlignSelf::FlexStart,
                align_items: AlignItems::Center,
                column_gap: px(12),
                padding: UiRect::all(px(8)),
                max_width: percent(100),
                ..default()
            },
            radius::CARD,
        ),
        BackgroundColor(SECONDARY_BUTTON),
        AttachmentPreview,
        children![
            (
                Node::default(),
                ImageNode::default(),
                Pickable::IGNORE,
                AttachmentThumbnail,
            ),
            (
                Node {
                    min_width: px(0),
                    overflow: Overflow::clip_x(),
                    ..default()
                },
                Pickable::IGNORE,
                children![(
                    Text::new(""),
                    font.clone(),
                    TextColor(MUTED_TEXT),
                    TextLayout::no_wrap(),
                    Pickable::IGNORE,
                    AttachmentText,
                )],
            ),
            (
                Node {
                    padding: UiRect::horizontal(px(6)),
                    ..default()
                },
                children![(Text::new("\u{2715}"), font, Pickable::IGNORE)],
                AttachmentClose,
            ),
        ],
    )
}

/// Draws the preview card. Needs `Assets<Image>`.
#[derive(Debug, Default, Clone, Copy)]
pub struct PasteViewPlugin;

impl Plugin for PasteViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (show_preview, remove_from_the_preview));
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show_preview(
    pending: Res<PendingAttachment>,
    mut images: ResMut<Assets<Image>>,
    mut card: Query<&mut Node, (With<AttachmentPreview>, Without<AttachmentThumbnail>)>,
    mut thumbnail: Query<(&mut Node, &mut ImageNode), With<AttachmentThumbnail>>,
    mut text: Query<&mut Text, With<AttachmentText>>,
) {
    if !pending.is_changed() {
        return;
    }
    let attachment = pending.0.as_ref();
    for mut node in &mut card {
        node.display = if attachment.is_some() {
            Display::Flex
        } else {
            Display::None
        };
    }
    let preview = attachment.and_then(|attachment| attachment.image.preview.clone());
    for (mut node, mut image) in &mut thumbnail {
        // The old handle drops here, which frees the previous preview's texture.
        if let Some(preview) = &preview {
            let size = preview_box(UVec2::new(preview.width, preview.height));
            node.display = Display::Flex;
            node.width = px(size.x);
            node.height = px(size.y);
            image.image = images.add(texture_of(preview));
        } else {
            node.display = Display::None;
            image.image = Handle::default();
        }
    }
    let label = attachment.map_or_else(String::new, |attachment| {
        attachment_label(&attachment.image)
    });
    for mut text in &mut text {
        text.0.clone_from(&label);
    }
}

/// The button is spawned inside `children!`, where it cannot be given an observer.
fn remove_from_the_preview(mut commands: Commands, added: Query<Entity, Added<AttachmentClose>>) {
    for button in &added {
        commands.entity(button).observe(
            |_: On<bevy::picking::events::PointerClick>,
             mut removes: MessageWriter<RemoveAttachment>| {
                removes.write(RemoveAttachment);
            },
        );
    }
}
