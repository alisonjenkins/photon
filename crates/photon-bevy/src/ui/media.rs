//! Pictures in messages: each fetched once, decoded off the main thread, kept while shown.
//!
//! When the [`TimelineView`] shows a picture the [`MediaCache`] has not seen, the cache asks
//! the client for its bytes and decodes them on the async compute pool. The view reads
//! [`MediaCache::get`]. Pictures no longer shown are dropped, so the cache holds one
//! timeline's worth.

use std::collections::{HashMap, HashSet};

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use elementium_client::{Media, MediaSize};

use crate::client_bridge::{BridgeSet, ClientHandle};
use crate::client_port::ClientPortError;
use crate::runtime::{AsyncBridge, Reply};
use crate::ui::timeline::{Attachment, TimelineView};

/// What to ask the server for: about twice the largest box a picture is drawn in.
pub const THUMBNAIL: MediaSize = MediaSize::Thumbnail {
    width: 960,
    height: 720,
};

/// The longest side a decoded picture keeps. Encrypted pictures without a thumbnail come
/// whole, and a phone photo is 4000 px or more.
pub const MAX_SIDE: u32 = 1024;

/// Where one picture is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaState {
    /// Being fetched or decoded.
    Loading,
    Ready(Handle<Image>),
    /// Could not be fetched or decoded; the log has why.
    Failed,
}

/// Every picture the timeline shows, by its `mxc://` URI.
#[derive(Resource, Default)]
pub struct MediaCache {
    entries: HashMap<String, MediaState>,
    fetching: Vec<(String, Fetched)>,
    decoding: Vec<(String, Task<Result<Image, DecodeError>>)>,
}

impl MediaCache {
    /// Where the picture `key` is, or `None` when it has not been asked for.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&MediaState> {
        self.entries.get(key)
    }
}

pub use photon_core::picture::DecodeError;

/// The bytes of a picture, on their way from the client.
pub(crate) type Fetched = Reply<Result<Vec<u8>, ClientPortError>>;

/// Decode `bytes` into a texture no wider or taller than [`MAX_SIDE`], keeping its shape.
///
/// # Errors
/// [`DecodeError`] when the bytes are not PNG, JPEG, WebP or GIF, are damaged, or need more
/// than 64 MiB to decode.
pub fn decode(bytes: &[u8]) -> Result<Image, DecodeError> {
    decode_within(bytes, MAX_SIDE)
}

/// Decode `bytes` into a texture no wider or taller than `max_side`, keeping its shape.
///
/// # Errors
/// As [`decode`].
pub fn decode_within(bytes: &[u8], max_side: u32) -> Result<Image, DecodeError> {
    photon_core::picture::decode_within(bytes, max_side).map(into_texture)
}

/// Decode `bytes` into a texture no wider or taller than `max_side`, keeping its shape, using
/// at most `max_bytes` of memory to decode.
///
/// # Errors
/// As [`decode`], with `max_bytes` in place of 64 MiB.
pub fn decode_bounded(bytes: &[u8], max_side: u32, max_bytes: u64) -> Result<Image, DecodeError> {
    photon_core::picture::decode_bounded(bytes, max_side, max_bytes).map(into_texture)
}

fn into_texture(picture: image::DynamicImage) -> Image {
    Image::from_dynamic(
        picture,
        true,
        // Render world only: once uploaded, the pixels live on the GPU alone. With the
        // default every picture shown would keep a CPU-side copy for life. Only the size
        // is read back, and that survives the upload.
        RenderAssetUsages::RENDER_WORLD,
    )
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
                take_fetched,
                finish_decoding.run_if(resource_exists::<Assets<Image>>),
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
        .fetching
        .retain(|(key, _)| shown.contains(key.as_str()));
    cache
        .decoding
        .retain(|(key, _)| shown.contains(key.as_str()));
    for media in shown_images(&view) {
        if cache.entries.contains_key(media.key()) {
            continue;
        }
        let key = media.key().to_owned();
        cache.entries.insert(key.clone(), MediaState::Loading);
        let fetch = client.port().fetch_media(media.clone(), THUMBNAIL);
        cache.fetching.push((key, bridge.request(fetch)));
    }
}

/// Start decoding each fetched picture off the UI thread, or mark it failed.
fn take_fetched(mut cache: ResMut<MediaCache>) {
    if cache.fetching.is_empty() {
        return;
    }
    let mut fetched = Vec::new();
    cache
        .bypass_change_detection()
        .fetching
        .retain_mut(|(key, reply)| match reply.try_take() {
            Ok(None) => true,
            Ok(Some(result)) => {
                fetched.push((key.clone(), result));
                false
            }
            Err(_) => {
                tracing::warn!(%key, "picture fetch dropped before it finished");
                false
            }
        });
    for (key, result) in fetched {
        if cache.entries.get(&key) != Some(&MediaState::Loading) {
            continue;
        }
        match result {
            Ok(bytes) => {
                let task = AsyncComputeTaskPool::get().spawn(decode_off_thread(bytes));
                cache.decoding.push((key, task));
            }
            Err(error) => {
                tracing::warn!(%key, %error, cause = ?std::error::Error::source(&error), "picture not fetched");
                cache.entries.insert(key, MediaState::Failed);
            }
        }
    }
}

/// What the decode task runs: decode, then wake the UI, which may be idle, so that the
/// picture replaces its placeholder now and not with the next unrelated frame.
// Async so that the task pool can run it as is.
#[allow(clippy::unused_async)]
async fn decode_off_thread(bytes: Vec<u8>) -> Result<Image, DecodeError> {
    let decoded = decode(&bytes);
    elementium_platform::ui_wake::request();
    decoded
}

fn finish_decoding(mut cache: ResMut<MediaCache>, mut images: ResMut<Assets<Image>>) {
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
                tracing::warn!(%key, %error, "picture not decoded");
                MediaState::Failed
            }
        };
        cache.entries.insert(key, state);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail loudly")]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([40, 120, 220, 255]))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode test png");
        bytes
    }

    #[test]
    fn a_small_picture_keeps_its_size() {
        let image = decode(&png(40, 30)).expect("decodes");
        assert_eq!(image.size(), UVec2::new(40, 30));
    }

    #[test]
    fn a_large_picture_shrinks_to_the_longest_side_keeping_its_shape() {
        let image = decode(&png(2048, 1024)).expect("decodes");
        assert_eq!(image.size(), UVec2::new(MAX_SIDE, MAX_SIDE / 2));
    }

    /// A decoded picture lives on the GPU only. Kept in the main world too, every picture
    /// the timeline has shown would hold a second, CPU-side copy of its pixels for life.
    #[test]
    fn a_decoded_picture_is_not_kept_on_the_cpu() {
        let image = decode(&png(40, 30)).expect("decodes");
        assert_eq!(image.asset_usage, RenderAssetUsages::RENDER_WORLD);
    }

    #[test]
    fn a_finished_decode_wakes_the_idle_ui() {
        use elementium_platform::ui_wake;
        // The hook is process-wide; a no-op one makes `wakes` count the requests that reach it.
        ui_wake::install(|| {});
        let before = ui_wake::wakes();
        ui_wake::frame_started();

        let image = bevy::tasks::block_on(decode_off_thread(png(40, 30))).expect("decodes");

        assert_eq!(image.size(), UVec2::new(40, 30));
        assert!(
            ui_wake::wakes() > before,
            "the placeholder stays until a frame is drawn"
        );
    }
}
