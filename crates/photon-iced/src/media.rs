//! The pictures the window shows (message pictures and the viewer's full-size one), and
//! saving a message's file.
//!
//! [`Pictures`] holds the core's request for each picture the window wants, and turns a
//! decoded picture into an iced image without copying its pixels: the handle shares the
//! core's `Arc<[u8]>`. A picture the window stops wanting is dropped, which lets the core
//! forget it and stop any fetch still in flight.

use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;

use bytes::Bytes;
use iced::Element;
use iced::Widget as _;
use iced::widget::image;
use iced::widget::image::Handle;
use photon_api::Observable;
use photon_api::media::{
    MediaApi, MediaFailed, MediaKey, Picture, PictureSize, PictureState, SavedFile,
};
use photon_api::session::BoxFuture;

use crate::playing::Frames;
use crate::playing::still_bytes;

/// Saving a message's file to the Downloads folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesMsg {
    /// Save the file `key` as `name`, and open it once saved when `open`.
    Save {
        key: MediaKey,
        name: Arc<str>,
        open: bool,
    },
    /// Put away the line that says how a save went.
    Dismiss,
    /// Open the file that was just saved.
    OpenSaved,
    /// Show the file that was just saved in its folder.
    ShowSaved,
    /// A save ended.
    Saved {
        result: Result<SavedFile, MediaFailed>,
        open: bool,
    },
}

/// What to want of the picture at the `mxc://` URI `avatar`, for a disc beside a name.
#[must_use]
pub fn avatar_key(avatar: Option<&Arc<str>>) -> Option<Wanted> {
    let key = MediaKey::new(Arc::clone(avatar?));
    Some((key, PictureSize::Avatar))
}

/// One picture as the window draws it.
#[derive(Debug, Clone)]
pub enum Shown {
    /// Being fetched or decoded.
    Loading,
    /// Ready: the image, and its size in pixels.
    Ready {
        handle: Handle,
        width: u32,
        height: u32,
    },
    /// Ready to play, and its size in pixels.
    Moving {
        frames: Frames,
        width: u32,
        height: u32,
    },
    /// Could not be fetched or decoded; the line says why.
    Failed(Arc<str>),
}

impl Shown {
    /// The memory its pixels take.
    fn bytes(&self) -> usize {
        match self {
            Self::Ready { width, height, .. } => still_bytes(*width, *height),
            Self::Moving {
                frames,
                width,
                height,
            } => frames.bytes(*width, *height),
            Self::Loading | Self::Failed(_) => 0,
        }
    }
}

/// The core's request for one picture, and what was last made of it.
#[derive(Debug)]
struct Held {
    state: Arc<Observable<PictureState>>,
    /// The state version `shown` was made from.
    version: u64,
    shown: Shown,
}

/// Names one picture the window wants.
pub type Wanted = (MediaKey, PictureSize);

/// The pictures the window holds.
#[derive(Debug, Default)]
pub struct Pictures {
    held: HashMap<Wanted, Held>,
    /// What was wanted last.
    wanted: Vec<Wanted>,
    /// How large each message picture was, by its key. It is kept when the picture is let go,
    /// so that its message stays as high.
    sizes: HashMap<MediaKey, (u32, u32)>,
}

impl Pictures {
    /// Hold exactly the pictures in `wanted`: ask the core for each new one, and drop each
    /// one no longer wanted. Hands back the work that loads the new ones.
    pub fn want<C: MediaApi>(
        &mut self,
        core: &C,
        wanted: impl IntoIterator<Item = Wanted>,
    ) -> Vec<BoxFuture<()>> {
        let wanted: Vec<Wanted> = wanted.into_iter().collect();
        // Most wakes of the core change none.
        if wanted == self.wanted {
            return Vec::new();
        }
        self.wanted.clone_from(&wanted);
        let still: HashSet<&Wanted> = wanted.iter().collect();
        self.held.retain(|id, _| still.contains(id));
        let mut loads = Vec::new();
        for id in wanted {
            if self.held.contains_key(&id) {
                continue;
            }
            let request = core.picture(&id.0, id.1);
            let version = request.state.version();
            let shown = shown(&request.state.snapshot());
            measure(&mut self.sizes, &id, &shown);
            loads.extend(request.load);
            self.held.insert(
                id,
                Held {
                    state: request.state,
                    version,
                    shown,
                },
            );
        }
        loads
    }

    /// Catch up with every picture the core has moved on since the last call.
    pub fn settle(&mut self) {
        for (id, held) in &mut self.held {
            let version = held.state.version();
            if version != held.version {
                held.shown = shown(&held.state.snapshot());
                measure(&mut self.sizes, id, &held.shown);
                held.version = version;
            }
        }
    }

    /// The memory `wanted` takes here.
    #[must_use]
    pub fn bytes(&self, wanted: &Wanted) -> usize {
        self.held.get(wanted).map_or(0, |held| held.shown.bytes())
    }

    /// The picture `key` at `size`, or `None` when the window does not hold it.
    #[must_use]
    pub fn get(&self, key: &MediaKey, size: PictureSize) -> Option<&Shown> {
        self.held
            .get(&(key.clone(), size))
            .map(|held| &held.shown)
    }

    /// How large the message picture `key` is, or was before it was let go. `None` when it has
    /// not come yet.
    #[must_use]
    pub fn size_of(&self, key: &MediaKey) -> Option<(u32, u32)> {
        self.sizes.get(key).copied()
    }
}

/// Note in `sizes` how large `shown`, the picture `id`, is.
fn measure(sizes: &mut HashMap<MediaKey, (u32, u32)>, id: &Wanted, shown: &Shown) {
    if let ((key, PictureSize::Thumbnail), Shown::Ready { width, height, .. }) = (id, shown) {
        sizes.insert(key.clone(), (*width, *height));
    }
}

/// `picture` as a round disc `size` across once it has loaded, else `fallback` (the initial
/// on its colour), so a picture and an initial take the same room.
#[must_use]
pub fn round_picture<'a, M: 'a>(
    picture: Option<&Shown>,
    size: f32,
    fallback: Element<'a, M>,
) -> Element<'a, M> {
    match picture {
        Some(Shown::Ready { handle, .. }) => image(handle.clone())
            .width(size)
            .height(size)
            .content_fit(iced::ContentFit::Cover)
            .border_radius(disc_radius(size))
            .boxed(),
        _ => fallback,
    }
}

/// The corner radius that makes a square `size` across a disc.
#[must_use]
pub fn disc_radius(size: f32) -> f32 {
    size / 2.0
}

/// An iced image of `picture` that shares the core's pixels: no copy.
#[must_use]
pub fn handle_of(picture: &Picture) -> Handle {
    handle_from(picture.width, picture.height, &picture.rgba)
}

/// An iced image of `rgba` that shares its pixels: no copy.
#[must_use]
pub fn handle_from(width: u32, height: u32, rgba: &Arc<[u8]>) -> Handle {
    Handle::from_rgba(width, height, Bytes::from_owner(Arc::clone(rgba)))
}

/// The window's view of a picture's state.
fn shown(state: &PictureState) -> Shown {
    match state {
        PictureState::Loading => Shown::Loading,
        PictureState::Ready(picture) => Shown::Ready {
            handle: handle_of(picture),
            width: picture.width,
            height: picture.height,
        },
        PictureState::Moving(picture) => Shown::Moving {
            frames: Frames::new(picture),
            width: picture.width,
            height: picture.height,
        },
        PictureState::Failed(failed) => Shown::Failed(failed.to_string().into()),
    }
}

#[cfg(test)]
impl Pictures {
    /// Hold a picture as loaded at `key` and `size`, as a test's window would after a load.
    pub(crate) fn hold_ready(&mut self, key: &str, size: PictureSize) {
        self.hold(key, size, 1, 1);
    }

    /// Hold a message picture of `width` by `height` as loaded at `key`.
    pub(crate) fn hold_sized(&mut self, key: &str, width: u32, height: u32) {
        self.hold(key, PictureSize::Thumbnail, width, height);
    }

    /// Let go of every picture, as when none is wanted.
    pub(crate) fn drop_all(&mut self) {
        self.held.clear();
    }

    fn hold(&mut self, key: &str, size: PictureSize, width: u32, height: u32) {
        let pixels = usize::try_from(width.saturating_mul(height)).unwrap_or_default();
        let picture = Picture {
            width,
            height,
            rgba: vec![255; pixels.saturating_mul(4)].into(),
        };
        let state = Arc::new(Observable::new(PictureState::Ready(picture), || {}));
        let shown = shown(&state.snapshot());
        let id = (MediaKey::new(Arc::from(key)), size);
        measure(&mut self.sizes, &id, &shown);
        self.held.insert(
            id,
            Held {
                version: state.version(),
                state,
                shown,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::disc_radius;

    #[test]
    fn a_disc_is_rounded_by_half_its_size() {
        assert!((disc_radius(24.0) - 12.0).abs() < f32::EPSILON);
        assert!((disc_radius(72.0) - 36.0).abs() < f32::EPSILON);
    }
}
