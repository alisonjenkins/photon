//! Room, space and people pictures: each fetched once as a small square, decoded off the main
//! thread, and drawn into any avatar circle that names it.
//!
//! The [`AvatarCache`] follows the room list, the open timeline and the `@` mention list: it asks for every
//! [`wanted`] picture it has not seen and lets go of those no longer wanted. A view puts a [`picture_layer`] over
//! an avatar's initial; once the picture is ready the layer shows it, covering the initial. A
//! picture that cannot be fetched or read stays [`MediaState::Failed`], so the initial stays
//! and it is not asked for again while its room is listed.

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use elementium_client::{Media, MediaSize};
use photon_api::rooms::RoomRow;

use crate::client_bridge::{BridgeSet, ClientHandle};
use crate::frontend::ShownRooms;
use crate::runtime::AsyncBridge;
use crate::ui::media::{DecodeError, MediaState, decode_within};
use crate::ui::mentions::MentionPicker;
use crate::ui::timeline::TimelineView;

/// The side of the square kept for an avatar: twice the largest circle one is drawn in.
pub const AVATAR_SIDE: u32 = 96;

/// Every listed room's and shown sender's picture, by its `mxc://` URI.
#[derive(Resource, Default)]
pub struct AvatarCache {
    entries: HashMap<String, MediaState>,
    decoding: Vec<(String, Task<Result<Image, DecodeError>>)>,
}

impl AvatarCache {
    /// Where the picture `key` is, or `None` when it has not been asked for.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&MediaState> {
        self.entries.get(key)
    }

    /// How many pictures are held or on their way.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no picture is held or on its way.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The picture `key` when it is ready to draw.
    #[must_use]
    pub fn ready(&self, key: &str) -> Option<&Handle<Image>> {
        match self.entries.get(key) {
            Some(MediaState::Ready(handle)) => Some(handle),
            _ => None,
        }
    }
}

/// Marks a layer that shows the picture `0` (an `mxc://` URI, or empty for none) once it is
/// ready. Changing the key swaps the picture, or clears it until the new one is ready.
#[derive(Component, Debug, Clone, Default, PartialEq, Eq)]
pub struct AvatarImage(pub String);

/// A layer filling its avatar, over the initial, that shows `media` once it is ready. Put it
/// last among the avatar's children so it draws on top.
#[must_use]
pub fn picture_layer(media: Option<&Media>, radius: BorderRadius) -> impl Bundle {
    picture_of(media.map(Media::key), radius)
}

/// [`picture_layer`] for a picture known by its `mxc://` key.
#[must_use]
pub fn picture_of(key: Option<&str>, radius: BorderRadius) -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            top: px(0),
            bottom: px(0),
            border_radius: radius,
            ..default()
        },
        AvatarImage(key.unwrap_or_default().to_owned()),
    )
}

/// The avatar systems: what to fetch, finished decodes, and pictures into their layers. A view
/// that changes an [`AvatarImage`] runs before them, so the picture shows the same frame.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AvatarSystems;

/// Fetching and decoding room pictures. Needs `Assets<Image>` to finish them.
#[derive(Debug, Default, Clone, Copy)]
pub struct AvatarsPlugin;

impl Plugin for AvatarsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AvatarCache>().add_systems(
            Update,
            (
                request_listed,
                finish_decoding.run_if(resource_exists::<Assets<Image>>),
                show_ready,
            )
                .chain()
                .after(BridgeSet)
                .in_set(AvatarSystems),
        );
    }
}

/// The pictures to hold: every listed room's, every person's in a listed room's call, and
/// every shown message sender's, each once.
#[must_use]
pub fn wanted(rooms: &[RoomRow], view: &TimelineView) -> Vec<Media> {
    // Room and call pictures are plain room-state media, so the row's mxc URI is enough.
    let listed = rooms
        .iter()
        .filter_map(|room| room.avatar.as_deref())
        .chain(
            rooms
                .iter()
                .flat_map(|room| room.call.iter())
                .filter_map(|person| person.avatar.as_deref()),
        )
        .map(Media::plain);
    let shown = view.rows.iter().filter_map(|row| row.avatar.clone());
    let mut seen = HashSet::new();
    listed
        .chain(shown)
        .filter(|media| seen.insert(media.key().to_owned()))
        .collect()
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn request_listed(
    mut rooms: ShownRooms,
    view: Option<Res<TimelineView>>,
    mentions: Option<Res<MentionPicker>>,
    mut cache: ResMut<AvatarCache>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    let rooms_changed = rooms.changed();
    let view_changed = view.as_ref().is_some_and(DetectChanges::is_changed);
    let mentions_changed = mentions.as_ref().is_some_and(DetectChanges::is_changed);
    if !rooms_changed && !view_changed && !mentions_changed {
        return;
    }
    let empty = TimelineView::default();
    let mut listed = wanted(rooms.rows(), view.as_deref().unwrap_or(&empty));
    // The people the open mention list shows.
    let mentioned = mentions
        .as_deref()
        .map(MentionPicker::shown_avatars)
        .unwrap_or_default();
    for media in mentioned {
        if listed.iter().all(|held| held.key() != media.key()) {
            listed.push(media);
        }
    }
    let keys: HashSet<&str> = listed.iter().map(Media::key).collect();
    if cache.entries.keys().any(|key| !keys.contains(key.as_str())) {
        cache.entries.retain(|key, _| keys.contains(key.as_str()));
        cache
            .decoding
            .retain(|(key, _)| keys.contains(key.as_str()));
    }
    for media in listed {
        if cache.entries.contains_key(media.key()) {
            continue;
        }
        let key = media.key().to_owned();
        cache.entries.insert(key.clone(), MediaState::Loading);
        let fetch = client
            .port()
            .fetch_media(media.clone(), MediaSize::Square { side: AVATAR_SIDE });
        bridge.spawn(fetch, move |result, world: &mut World| {
            let mut cache = world.resource_mut::<AvatarCache>();
            if cache.entries.get(&key) != Some(&MediaState::Loading) {
                return;
            }
            match result {
                Ok(bytes) => {
                    let task = AsyncComputeTaskPool::get().spawn(async move {
                        let decoded = decode_within(&bytes, AVATAR_SIDE);
                        // The UI may be idle; draw a frame so the picture shows now.
                        elementium_platform::ui_wake::request();
                        decoded
                    });
                    cache.decoding.push((key, task));
                }
                Err(error) => {
                    tracing::warn!(%key, %error, "avatar not fetched");
                    cache.entries.insert(key, MediaState::Failed);
                }
            }
        });
    }
}

fn finish_decoding(mut cache: ResMut<AvatarCache>, mut images: ResMut<Assets<Image>>) {
    if cache.decoding.is_empty() {
        return;
    }
    let mut finished = Vec::new();
    cache
        .bypass_change_detection()
        .decoding
        .retain_mut(|(key, task)| {
            check_ready(task).is_none_or(|result| {
                finished.push((key.clone(), result));
                false
            })
        });
    for (key, result) in finished {
        let state = match result {
            Ok(image) => MediaState::Ready(images.add(image)),
            Err(error) => {
                tracing::warn!(%key, %error, "avatar not decoded");
                MediaState::Failed
            }
        };
        cache.entries.insert(key, state);
    }
}

/// Shows each layer's picture once it is ready, and clears a layer whose key changed.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show_ready(
    mut commands: Commands,
    cache: Res<AvatarCache>,
    changed: Query<(), Changed<AvatarImage>>,
    layers: Query<(Entity, &AvatarImage, Option<&ImageNode>)>,
) {
    if !cache.is_changed() && changed.is_empty() {
        return;
    }
    for (layer, AvatarImage(key), shown) in &layers {
        match (cache.ready(key), shown) {
            (Some(handle), Some(shown)) if shown.image == *handle => {}
            (Some(handle), _) => {
                commands
                    .entity(layer)
                    .insert(ImageNode::new(handle.clone()));
            }
            (None, Some(_)) => {
                commands.entity(layer).remove::<ImageNode>();
            }
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use photon_api::UserId;
    use photon_api::rooms::CallPerson;

    use super::*;
    use crate::ui::room_list::test_row;
    use crate::ui::timeline::TimelineRow;

    fn room(id: &str, avatar: Option<&str>) -> RoomRow {
        RoomRow {
            avatar: avatar.map(Into::into),
            ..test_row(id, id)
        }
    }

    fn said_by(avatar: Option<&str>) -> TimelineRow {
        TimelineRow {
            avatar: avatar.map(Media::plain),
            ..TimelineRow::default()
        }
    }

    #[test]
    fn listed_rooms_their_callers_and_shown_senders_are_wanted_once_each() {
        let rooms = [
            room("!a:x", Some("mxc://x/room")),
            room("!b:x", None),
            room("!c:x", Some("mxc://x/alice")),
            RoomRow {
                call: [CallPerson {
                    user: UserId::new("@carol:x"),
                    name: "carol".into(),
                    avatar: Some("mxc://x/carol".into()),
                }]
                .into(),
                ..room("!d:x", Some("mxc://x/room"))
            },
        ];
        let view = TimelineView {
            rows: vec![
                said_by(Some("mxc://x/alice")),
                said_by(None),
                said_by(Some("mxc://x/bob")),
                said_by(Some("mxc://x/bob")),
            ],
            ..TimelineView::default()
        };
        let wanted = wanted(&rooms, &view);
        let keys: Vec<&str> = wanted.iter().map(Media::key).collect();
        assert_eq!(
            keys,
            [
                "mxc://x/room",
                "mxc://x/alice",
                "mxc://x/carol",
                "mxc://x/bob"
            ]
        );
    }
}
