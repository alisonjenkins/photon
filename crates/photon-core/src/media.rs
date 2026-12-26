//! Pictures, avatars and saved files, served through [`photon_api::media::MediaApi`].
//!
//! A picture is fetched through the client port, decoded off the calling thread within the
//! limits below, and published as shared RGBA pixels. The core keeps each picture's state
//! only while a GUI holds it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use photon_client::{Media, MediaSize};
use photon_api::Observable;
use photon_api::media::Download;
use photon_api::media::{
    MediaApi, MediaFailed, MediaKey, Picture, PictureRequest, PictureSize, PictureState, SavedFile,
};
use photon_api::session::BoxFuture;
use tracing::Instrument as _;

use crate::client_port::MessagesPort;
use crate::download_name::{may_open, safe_name};
use crate::downloads::Downloads;
use crate::emoticon;
use crate::moving::MovingLimits;
use crate::moving::decode_moving;
use crate::picture::DecodeError;
use crate::picture::decode_bounded;
use crate::smaller_video::Shrinking;
use crate::save_to::{HandOver, SaveTo};
use crate::saved_file::{OpenFile, saving_line};
use crate::spoken::Voices;
use crate::videos::Videos;
use crate::video_recording::VideoRecorder;
use crate::voice_recording::VoiceRecorder;
use crate::voice_texts::VoiceTexts;
use crate::{Core, request_ui_wake};

/// The side of the square kept for an avatar: twice the largest circle one is drawn in.
pub const AVATAR_SIDE: u32 = 96;

/// What to ask the server for a picture in a message: about twice the largest box one is
/// drawn in.
const THUMBNAIL: MediaSize = MediaSize::Thumbnail {
    width: 960,
    height: 720,
};

/// The longest side a message picture keeps. Encrypted pictures without a thumbnail come
/// whole, and a phone photo is 4000 px or more.
pub const THUMBNAIL_SIDE: u32 = 1024;

/// The longest side the full-size picture keeps.
pub const FULL_SIDE: u32 = 4096;

/// The most memory decoding the full-size picture may take. Remote pictures are untrusted:
/// a small file can claim a huge size.
pub const FULL_DECODE_BYTES: u64 = 256 * 1024 * 1024;

type Held = HashMap<(MediaKey, PictureSize), Weak<Observable<PictureState>>>;

struct Files {
    dir: Option<PathBuf>,
    /// Takes files where there is no folder, in a page.
    browser: Option<Arc<HandOver>>,
    opener: Arc<OpenFile>,
    /// Shows a file in the file manager. Without it, its folder is opened.
    shower: Option<Arc<OpenFile>>,
}

/// What the media area keeps: the pictures a GUI holds and where files are saved.
pub struct MediaShared {
    downloads: Arc<Downloads>,
    pub(crate) films: Arc<VideoRecorder>,
    pub(crate) shrinking: Arc<Shrinking>,
    pub(crate) videos: Videos,
    pub(crate) voice: Arc<Voices>,
    pub(crate) recorder: Arc<VoiceRecorder>,
    pub(crate) texts: Arc<VoiceTexts>,
    held: Mutex<Held>,
    files: Mutex<Files>,
}

impl std::fmt::Debug for MediaShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaShared").finish_non_exhaustive()
    }
}

impl MediaShared {
    /// What pauses all that plays, and lets go of the camera, screen and microphone a message is
    /// recorded with. What was recorded waits to be sent. Told that a video is watched with
    /// others, it lets that go on, as the call does.
    pub(crate) fn rest(&self) -> impl Fn(bool) + Send + Sync + use<> {
        let (videos, voice) = (Arc::clone(&self.videos.hand), Arc::clone(&self.voice));
        let (recorder, films) = (Arc::clone(&self.recorder), Arc::clone(&self.films));
        move |watched| {
            if !watched {
                videos.pause();
            }
            voice.hand.pause();
            recorder.stop();
            films.stop();
        }
    }

    /// Stop the video or voice message in hand, and hold none.
    pub(crate) fn stop_playing(&self) {
        self.videos.hand.stop();
        self.voice.stop();
    }
}

impl Default for MediaShared {
    fn default() -> Self {
        Self {
            downloads: Arc::default(),
            films: Arc::default(),
            shrinking: Arc::default(),
            videos: Videos::default(),
            voice: Arc::default(),
            recorder: Arc::default(),
            texts: Arc::default(),
            held: Mutex::default(),
            files: Mutex::new(Files {
                dir: None,
                browser: None,
                opener: Arc::new(|_| {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "no way to open files here",
                    ))
                }),
                shower: None,
            }),
        }
    }
}

impl MediaShared {
    fn files(&self) -> MutexGuard<'_, Files> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The folder files are saved to, when there is one.
    pub(crate) fn downloads(&self) -> Option<PathBuf> {
        self.files().dir.clone()
    }

    /// Where a file is saved, when it can be.
    pub(crate) fn save_to(&self) -> Option<SaveTo> {
        let files = self.files();
        let browser = files.browser.clone().map(SaveTo::Browser);
        files.dir.clone().map(SaveTo::Folder).or(browser)
    }
}

/// How one picture size is fetched and decoded.
struct Limits {
    fetch: MediaSize,
    max_side: u32,
    max_bytes: u64,
}

const fn limits(size: PictureSize) -> Limits {
    match size {
        PictureSize::Avatar => Limits {
            fetch: MediaSize::Square { side: AVATAR_SIDE },
            max_side: AVATAR_SIDE,
            max_bytes: crate::picture::MAX_DECODE_BYTES,
        },
        PictureSize::Thumbnail => Limits {
            fetch: THUMBNAIL,
            max_side: THUMBNAIL_SIDE,
            max_bytes: crate::picture::MAX_DECODE_BYTES,
        },
        PictureSize::Emoticon => emoticon_limits(&emoticon::EMOJI),
        PictureSize::Sticker => emoticon_limits(&emoticon::STICKER),
        PictureSize::Full | PictureSize::Moving => Limits {
            fetch: MediaSize::Full,
            max_side: FULL_SIDE,
            max_bytes: FULL_DECODE_BYTES,
        },
    }
}

const fn emoticon_limits(limits: &emoticon::Limits) -> Limits {
    Limits {
        fetch: MediaSize::UpTo {
            bytes: limits.file_bytes,
        },
        max_side: limits.kept_side,
        max_bytes: limits.decode_bytes,
    }
}

/// How many decodes and file writes run at once.
///
/// A room list asks for every room's picture together: with no bound, 300 rooms started
/// about 200 blocking threads at once. Each thread can get its own malloc arena, and the
/// arenas keep their memory after the threads end (about 30 MB more resident memory on a
/// 4-core machine, more with more cores). Two at a time still decodes an avatar in well
/// under a frame each.
pub const OFF_THREAD_SLOTS: usize = 2;

#[cfg(not(target_arch = "wasm32"))]
static OFF_THREAD: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(OFF_THREAD_SLOTS);

/// Run `work` off the calling thread, at most [`OFF_THREAD_SLOTS`] at once, and wake the UI
/// once it is done. `None` when it panicked.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::unused_async,
        reason = "the page has no threads to move work to"
    )
)]
pub(crate) async fn off_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if tokio::runtime::Handle::try_current().is_ok() {
            // The semaphore is never closed, so this always gets a permit.
            let _slot = OFF_THREAD.acquire().await.ok();
            return tokio::task::spawn_blocking(work).await.ok();
        }
    }
    Some(work())
}

fn decode(
    bytes: &[u8],
    size: PictureSize,
    limits: &Limits,
) -> Result<PictureState, MediaFailed> {
    let failed = |error: DecodeError| MediaFailed::Decode {
        cause: error.to_string().into(),
    };
    match size {
        PictureSize::Emoticon => return emoticon::decode(bytes, &emoticon::EMOJI).map_err(failed),
        PictureSize::Sticker => return emoticon::decode(bytes, &emoticon::STICKER).map_err(failed),
        _ => {}
    }
    if size == PictureSize::Moving {
        let moving = decode_moving(bytes, MovingLimits::default()).map_err(failed)?;
        if let Some(moving) = moving {
            return Ok(PictureState::Moving(moving));
        }
    }
    let decoded = decode_bounded(bytes, limits.max_side, limits.max_bytes).map_err(failed)?;
    let rgba = decoded.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(PictureState::Ready(Picture {
        width,
        height,
        rgba: rgba.into_raw().into(),
    }))
}

impl<P> Core<P> {
    /// Where saved files go, and what opens them. `None` for a platform with no folder.
    /// The frontend calls this when it knows its platform's folder.
    pub fn use_downloads(&self, dir: Option<PathBuf>, opener: Arc<OpenFile>) {
        let mut files = self.media.files();
        files.dir = dir;
        files.opener = opener;
    }

    /// What takes the files saved in a page, which has no folder.
    pub fn use_hand_over(&self, browser: Arc<HandOver>) {
        self.media.files().browser = Some(browser);
    }

    /// What shows a saved file in the desktop's file manager. Without it, the opener opens the
    /// file's folder.
    pub fn use_file_shower(&self, shower: Arc<OpenFile>) {
        self.media.files().shower = Some(shower);
    }

    /// The media behind `key`: one in the open room, a thread on show or the list of files,
    /// with its thumbnail and decryption, or else plain media, which is what avatars are.
    pub(crate) fn media_of(&self, key: &MediaKey) -> Media {
        self.timeline
            .media_for(key.as_str())
            .or_else(|| self.thread.media_for(key.as_str()))
            .or_else(|| self.kept_thread.media_for(key.as_str()))
            .or_else(|| self.kept_room.media_for(key.as_str()))
            .or_else(|| self.room_files.media_for(key.as_str()))
            .or_else(|| self.calls.together().media_for(key.as_str()))
            .unwrap_or_else(|| Media::plain(key.as_str()))
    }
}

impl<P: MessagesPort> MediaApi for Core<P> {
    fn picture(&self, key: &MediaKey, size: PictureSize) -> PictureRequest {
        let mut held = self
            .media
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        held.retain(|_, state| state.strong_count() > 0);
        let id = (key.clone(), size);
        if let Some(state) = held.get(&id).and_then(Weak::upgrade) {
            return PictureRequest { state, load: None };
        }
        let state = Arc::new(Observable::new(PictureState::Loading, request_ui_wake));
        held.insert(id, Arc::downgrade(&state));
        drop(held);

        let limits = limits(size);
        let fetch = self.port.fetch_media(self.media_of(key), limits.fetch);
        let weak = Arc::downgrade(&state);
        let key = key.clone();
        let load = async move {
            let fetched = fetch.await;
            // Nobody holds the picture any more: skip the decode.
            if weak.strong_count() == 0 {
                return;
            }
            let outcome = match fetched {
                Ok(bytes) => off_thread(move || decode(&bytes, size, &limits))
                    .await
                    .unwrap_or(Err(MediaFailed::DecodeStopped)),
                Err(error) => Err(MediaFailed::Fetch {
                    key: key.as_str().into(),
                    cause: error.to_string().into(),
                }),
            };
            let next = match outcome {
                Ok(ready) => ready,
                Err(failed) => {
                    tracing::warn!(%key, error = %failed, "picture not loaded");
                    PictureState::Failed(failed)
                }
            };
            if let Some(state) = weak.upgrade() {
                state.publish(next);
            }
        }
        .instrument(tracing::info_span!("media.picture", ?size));
        PictureRequest {
            state,
            load: Some(Box::pin(load)),
        }
    }

    fn downloads(&self) -> Arc<Observable<Vec<Download>>> {
        self.media.downloads.list()
    }

    fn saving_line(&self, requested: &str) -> String {
        saving_line(&safe_name(requested))
    }

    fn save_file(
        &self,
        key: &MediaKey,
        name: &str,
    ) -> Result<BoxFuture<Result<SavedFile, MediaFailed>>, MediaFailed> {
        let to = self.media.save_to().ok_or(MediaFailed::NoDownloads)?;
        let name: Arc<str> = safe_name(name).into();
        let listed = Downloads::start(&self.media.downloads, Arc::clone(&name));
        let fetch = self
            .port
            .fetch_media_watched(self.media_of(key), listed.watch());
        let work = async move {
            // Off the list however this ends, dropped halfway too.
            let _listed = listed;
            let bytes = fetch.await.map_err(|error| {
                tracing::warn!(%error, "file not fetched");
                request_ui_wake();
                MediaFailed::Download {
                    name: Arc::clone(&name),
                    cause: error.to_string().into(),
                }
            })?;
            let asked = name.to_string();
            let written = off_thread(move || to.save(&asked, &bytes)).await;
            request_ui_wake();
            match written {
                Some(Ok(saved)) => Ok(saved),
                Some(Err(error)) => {
                    tracing::warn!(%error, "file not saved");
                    Err(MediaFailed::Write {
                        name,
                        cause: error.to_string().into(),
                    })
                }
                None => Err(MediaFailed::Write {
                    name,
                    cause: "the writer stopped early".into(),
                }),
            }
        }
        .instrument(tracing::info_span!("media.save_file"));
        Ok(Box::pin(work))
    }

    #[tracing::instrument(name = "media.open_saved", skip_all)]
    fn open_saved(&self, file: &SavedFile) -> Result<(), MediaFailed> {
        if !may_open(file.name()) {
            return Err(MediaFailed::WontOpen {
                saved: file.name().into(),
            });
        }
        let opener = Arc::clone(&self.media.files().opener);
        opener(file.path()).map_err(|error| {
            tracing::warn!(%error, "saved file not opened");
            MediaFailed::NotOpened {
                saved: file.name().into(),
                cause: error.to_string().into(),
            }
        })
    }

    #[tracing::instrument(name = "media.show_saved", skip_all)]
    fn show_saved(&self, file: &SavedFile) -> Result<(), MediaFailed> {
        let (shower, opener) = {
            let files = self.media.files();
            (files.shower.clone(), Arc::clone(&files.opener))
        };
        let shown = match (shower, file.path().parent()) {
            (Some(shower), _) => shower(file.path()),
            (None, Some(folder)) => opener(folder),
            (None, None) => Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
        };
        shown.map_err(|error| {
            tracing::warn!(%error, "saved file not shown in its folder");
            MediaFailed::NotShown {
                saved: file.name().into(),
                cause: error.to_string().into(),
            }
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::{OFF_THREAD_SLOTS, off_thread};

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn many_pictures_at_once_decode_a_few_at_a_time() {
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let jobs: Vec<_> = (0..24)
            .map(|job| {
                let running = Arc::clone(&running);
                let most = Arc::clone(&most);
                tokio::spawn(off_thread(move || {
                    let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(5));
                    running.fetch_sub(1, Ordering::SeqCst);
                    job
                }))
            })
            .collect();
        let mut done = Vec::new();
        for job in jobs {
            done.push(job.await.ok().flatten());
        }

        assert_eq!(
            done,
            (0..24).map(Some).collect::<Vec<_>>(),
            "every job ran once"
        );
        let most = most.load(Ordering::SeqCst);
        assert!(
            (1..=OFF_THREAD_SLOTS).contains(&most),
            "{most} ran at once; at most {OFF_THREAD_SLOTS} may"
        );
    }
}
