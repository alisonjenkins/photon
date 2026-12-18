//! Pictures in messages: each fetched once, decoded by the core off the main thread, kept
//! while shown.
//!
//! When the [`TimelineView`] shows a picture the [`MediaCache`] has not seen, the cache asks
//! the core for it and runs the core's load. The view reads [`MediaCache::get`]. Pictures no
//! longer shown are dropped, so the cache holds one timeline's worth.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use elementium_client::Media;
use photon_api::Observable;
use photon_api::media::{MediaApi, MediaKey, Picture, PictureSize, PictureState};

use crate::client_bridge::{BridgeSet, ClientHandle};
use crate::client_port::ClientPortError;
use crate::runtime::{AsyncBridge, Reply};
use crate::ui::timeline::{Attachment, TimelineView};

/// The longest side a decoded picture keeps. Encrypted pictures without a thumbnail come
/// whole, and a phone photo is 4000 px or more.
pub const MAX_SIDE: u32 = photon_core::media::THUMBNAIL_SIDE;

/// Where one picture is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaState {
    /// Being fetched or decoded.
    Loading,
    Ready(Handle<Image>),
    /// Could not be fetched or decoded; the log has why.
    Failed,
}

/// A picture the core was asked for: its state, and the load that moves it on.
pub(crate) struct Requested {
    state: Arc<Observable<PictureState>>,
    // Held, not read: the load runs on the runtime whether or not its reply is kept.
    _load: Option<Reply<()>>,
}

/// Every picture the timeline shows, by its `mxc://` URI.
#[derive(Resource, Default)]
pub struct MediaCache {
    entries: HashMap<String, MediaState>,
    requested: HashMap<String, Requested>,
}

impl MediaCache {
    /// Where the picture `key` is, or `None` when it has not been asked for.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&MediaState> {
        self.entries.get(key)
    }
}

pub use photon_core::picture::DecodeError;

/// Decode `bytes` into a texture no wider or taller than `max_side`, keeping its shape.
///
/// # Errors
/// [`DecodeError`] when the bytes are not PNG, JPEG, WebP or GIF, are damaged, or need more
/// than 64 MiB to decode.
pub fn decode_within(bytes: &[u8], max_side: u32) -> Result<Image, DecodeError> {
    photon_core::picture::decode_within(bytes, max_side).map(into_texture)
}

/// The bytes of a file, on their way from the client.
pub(crate) type Fetched = Reply<Result<Vec<u8>, ClientPortError>>;

/// Decode `bytes` into a texture no wider or taller than `max_side`, keeping its shape, using
/// at most `max_bytes` of memory to decode.
///
/// # Errors
/// As [`decode_within`], with `max_bytes` in place of 64 MiB.
pub fn decode_bounded(bytes: &[u8], max_side: u32, max_bytes: u64) -> Result<Image, DecodeError> {
    photon_core::picture::decode_bounded(bytes, max_side, max_bytes).map(into_texture)
}

fn into_texture(picture: image::DynamicImage) -> Image {
    Image::from_dynamic(picture, true, RENDER_ONLY)
}

// Render world only: once uploaded, the pixels live on the GPU alone. With the default every
// picture shown would keep a CPU-side copy for life. Only the size is read back, and that
// survives the upload.
const RENDER_ONLY: RenderAssetUsages = RenderAssetUsages::RENDER_WORLD;

/// The core's decoded `picture` as a texture.
#[must_use]
pub fn texture_of(picture: &Picture) -> Image {
    Image::new(
        Extent3d {
            width: picture.width,
            height: picture.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        picture.rgba.to_vec(),
        TextureFormat::Rgba8UnormSrgb,
        RENDER_ONLY,
    )
}

/// Ask the core for the picture `key` at `size` and start its load.
pub(crate) fn request(
    client: &ClientHandle,
    bridge: &AsyncBridge,
    key: &str,
    size: PictureSize,
) -> Requested {
    let request = client.core().picture(&MediaKey::new(key), size);
    Requested {
        state: request.state,
        _load: request.load.map(|load| bridge.request(load)),
    }
}

/// What a finished request became: `None` while it still loads.
pub(crate) fn settled(requested: &Requested, images: &mut Assets<Image>) -> Option<MediaState> {
    match &*requested.state.snapshot() {
        PictureState::Loading => None,
        PictureState::Ready(picture) => Some(MediaState::Ready(images.add(texture_of(picture)))),
        PictureState::Failed(_) => Some(MediaState::Failed),
    }
}

/// Fetching and decoding the timeline's pictures. Needs `Assets<Image>` to finish them.
#[derive(Debug, Default, Clone, Copy)]
pub struct MediaPlugin;

impl Plugin for MediaPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MediaCache>().add_systems(
            Update,
            (
                request_shown,
                finish_loading.run_if(resource_exists::<Assets<Image>>),
            )
                .chain()
                .after(BridgeSet),
        );
    }
}

fn shown_images(view: &TimelineView) -> impl Iterator<Item = &Media> {
    view.rows.iter().filter_map(|row| match &row.attachment {
        Some(Attachment::Image { media, .. }) => Some(media),
        _ => None,
    })
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn request_shown(
    view: Res<TimelineView>,
    mut cache: ResMut<MediaCache>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    if !view.is_changed() {
        return;
    }
    let shown: HashSet<&str> = shown_images(&view).map(Media::key).collect();
    cache.entries.retain(|key, _| shown.contains(key.as_str()));
    cache
        .requested
        .retain(|key, _| shown.contains(key.as_str()));
    for media in shown_images(&view) {
        if cache.entries.contains_key(media.key()) {
            continue;
        }
        let key = media.key().to_owned();
        cache.entries.insert(key.clone(), MediaState::Loading);
        let requested = request(&client, &bridge, &key, PictureSize::Thumbnail);
        cache.requested.insert(key, requested);
    }
}

/// Turn each picture the core has finished into a texture, or mark it failed.
fn finish_loading(mut cache: ResMut<MediaCache>, mut images: ResMut<Assets<Image>>) {
    let finished: Vec<(String, MediaState)> = {
        let held = &*cache;
        held.requested
            .iter()
            .filter(|(key, _)| held.entries.get(*key) == Some(&MediaState::Loading))
            .filter_map(|(key, requested)| {
                settled(requested, &mut images).map(|state| (key.clone(), state))
            })
            .collect()
    };
    for (key, state) in finished {
        cache.entries.insert(key, state);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail loudly")]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> Picture {
        let pixels = usize::try_from(width.saturating_mul(height).saturating_mul(4))
            .expect("fits in memory");
        Picture {
            width,
            height,
            rgba: vec![0; pixels].into(),
        }
    }

    #[test]
    fn a_picture_becomes_a_texture_of_its_size() {
        let image = texture_of(&picture(40, 30));
        assert_eq!(image.size(), UVec2::new(40, 30));
    }

    /// A decoded picture lives on the GPU only. Kept in the main world too, every picture
    /// the timeline has shown would hold a second, CPU-side copy of its pixels for life.
    #[test]
    fn a_decoded_picture_is_not_kept_on_the_cpu() {
        let image = texture_of(&picture(40, 30));
        assert_eq!(image.asset_usage, RenderAssetUsages::RENDER_WORLD);
    }
}
