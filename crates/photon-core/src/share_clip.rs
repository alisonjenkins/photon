//! Saving the last moments of the own screen share as a video file (spec 021 B83).
//!
//! While the user shares, what goes out is also kept for as long as the Calls page says, in
//! memory alone. It is written to a file only when they ask, and let go of when the share ends.
//! Nobody's voice is in it: only the picture and the sound that the user shares.

pub mod h264;
pub mod moments;
pub mod mp4;
mod weave;
mod webm;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_api::Observable;
use photon_api::calls::CallVm;
use photon_api::share::SharedVideo;
use photon_api::share_clip::{ClipFailed, ClipState, ClipVm};
use photon_api::sounds::SoundId;
use photon_platform::call_media::TrackKind;
use photon_platform::codec::VideoCodec;
use web_time::Instant;

use crate::events::Events;
use crate::request_ui_wake;
use moments::{Clip, Moments, Packing};

/// How long what came of the last clip is shown.
const SHOWN: Duration = Duration::from_secs(6);

/// The moments kept of the running share, and what came of the last clip.
pub struct Clips {
    vm: Observable<ClipVm>,
    /// Whether what goes out is kept, read for every picture and packet.
    keeping: AtomicBool,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Where files go, once the frontend offers clips.
    folder: Option<PathBuf>,
    /// How much the user wants kept.
    keep: Duration,
    /// This user shares a screen, a window or a camera that Photon encodes.
    sharing: bool,
    /// The size of the pictures that go out now.
    size: Option<(u32, u32)>,
    moments: Moments,
    last: ClipState,
    /// Counts the clips, so that the end of an old one does not hide a new one's.
    run: u64,
}

impl std::fmt::Debug for Clips {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Clips")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl Default for Clips {
    fn default() -> Self {
        Self {
            vm: Observable::new(ClipVm::default(), request_ui_wake),
            keeping: AtomicBool::new(false),
            state: Mutex::default(),
        }
    }
}

impl Clips {
    pub const fn vm(&self) -> &Observable<ClipVm> {
        &self.vm
    }

    /// Offer clips, which go to `folder`.
    pub fn use_folder(&self, folder: PathBuf) {
        self.change(|state| state.folder = Some(folder));
    }

    /// Whether this platform can save clips.
    pub fn is_offered(&self) -> bool {
        self.lock().folder.is_some()
    }

    /// Keep this much of a share; nothing at zero.
    pub fn set_keep(&self, keep: Duration) {
        self.change(|state| state.keep = keep);
    }

    /// The call changed. What is kept of a share goes with it.
    pub fn call(&self, call: &CallVm) {
        let encoded_here = |video: &SharedVideo| match video {
            SharedVideo::Monitor { .. } | SharedVideo::Window { .. } | SharedVideo::Camera { .. } => {
                true
            }
            SharedVideo::Stream { .. } | SharedVideo::SoundOnly => false,
        };
        let sharing = call
            .local_share
            .as_ref()
            .is_some_and(|share| encoded_here(&share.video));
        if self.lock().sharing != sharing {
            self.change(|state| state.sharing = sharing);
        }
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.lock();
        change(&mut state);
        let keeps = state.folder.is_some() && state.sharing && !state.keep.is_zero();
        self.keeping.store(keeps, Ordering::Relaxed);
        if !keeps {
            state.moments.clear();
        }
        let vm = ClipVm {
            keeps: keeps.then_some(state.keep),
            last: state.last.clone(),
        };
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
        drop(state);
    }

    /// The pictures of the share that go out from here are of this size.
    pub fn size(&self, width: u32, height: u32) {
        self.lock().size = Some((width, height));
    }

    /// `data` goes out on `track`.
    pub fn sent(&self, track: TrackKind, codec: VideoCodec, data: &[u8]) {
        if !self.keeping.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        let mut state = self.lock();
        match (track, state.size) {
            (TrackKind::Screen, Some(size)) => {
                let keep = state.keep;
                state.moments.picture(now, codec, size, data, keep);
            }
            (TrackKind::ScreenAudio, _) => state.moments.sound(now, data),
            _ => {}
        }
        drop(state);
    }

    /// Save what is kept now to a file, and say so to the ear, as a game may cover the window.
    pub(crate) async fn save(self: Arc<Self>, events: Arc<Events>) {
        let Some(run) = self.save_now(&events).await else {
            return;
        };
        crate::runtime::sleep(SHOWN).await;
        self.change(|state| {
            if state.run == run {
                state.last = ClipState::Idle;
            }
        });
    }

    /// Save what is kept now, and give the number of the clip; `None` where there is none to
    /// save.
    async fn save_now(&self, events: &Events) -> Option<u64> {
        let (run, folder, clip) = self.take()?;
        let last = match clip {
            None => ClipState::Failed(ClipFailed::NothingYet),
            Some(clip) => {
                let name = file_name(&jiff::ZonedDateTime::now(), &clip.packing);
                let written = crate::media::off_thread(move || write(&folder, &name, &clip)).await;
                match written {
                    Some(Ok(file)) => {
                        tracing::info!("a clip of the share is saved");
                        events.play(SoundId::ClipSaved);
                        ClipState::Saved { file: file.into() }
                    }
                    failed => {
                        let cause = failed.and_then(Result::err);
                        tracing::warn!(?cause, "the clip was not written");
                        ClipState::Failed(ClipFailed::Write)
                    }
                }
            }
        };
        self.change(|state| state.last = last);
        Some(run)
    }

    /// The clip to write, where and as which; `None` while one is written or nothing is kept.
    fn take(&self) -> Option<(u64, PathBuf, Option<Clip>)> {
        if !self.keeping.load(Ordering::Relaxed) {
            return None;
        }
        let state = self.lock();
        if state.last == ClipState::Saving {
            return None;
        }
        let folder = state.folder.clone()?;
        let clip = state.moments.clip(Instant::now());
        let run = state.run.wrapping_add(1);
        drop(state);
        self.change(|state| {
            state.run = run;
            state.last = ClipState::Saving;
        });
        Some((run, folder, clip))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `clip` as a video file, and how the name of such a file ends.
#[must_use]
pub fn video_file(clip: &Clip) -> (&'static str, Vec<u8>) {
    let bytes = match &clip.packing {
        Packing::H264(parameters) => mp4::write(clip, parameters),
        Packing::Vp8 => webm::write(clip),
    };
    (ending(&clip.packing), bytes)
}

const fn ending(packing: &Packing) -> &'static str {
    match packing {
        Packing::H264(_) => "mp4",
        Packing::Vp8 => "webm",
    }
}

/// Writes `clip` to a file in `folder` that only the user may read, and gives its name.
fn write(folder: &Path, name: &str, clip: &Clip) -> std::io::Result<String> {
    let (_, bytes) = video_file(clip);
    let path = crate::saved_file::write_private(folder, name, &bytes)?;
    let name = path.file_name().unwrap_or_default();
    Ok(name.to_string_lossy().into_owned())
}

/// What the clip saved at `now` is called.
fn file_name(now: &jiff::ZonedDateTime, packing: &Packing) -> String {
    let kind = ending(packing);
    format!("Clip {}.{kind}", now.strftime("%Y-%m-%d %H.%M.%S"))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use photon_api::share::{ShareFlow, ShareVm, SharedAudio};
    use photon_api::share_cut::ShareCut;
    use photon_platform::video_player::{Piece as Read, PictureCodec, SoundCodec, VideoClip};

    use super::h264::Parameters;
    use super::moments::Piece;
    use super::*;

    const KEY: &[u8] = &[
        0, 0, 0, 1, 0x67, 66, 0xc0, 30, 5, 0, 0, 0, 1, 0x68, 1, 2, 0, 0, 1, 0x65, 9, 8, 7,
    ];

    /// A second and a half: five pictures, of which the first and the fourth are key pictures,
    /// and sound that begins late.
    fn clip(packing: Packing, key: &[u8], delta: &[u8]) -> Clip {
        let piece = |ms: u64, key: bool, data: &[u8]| Piece {
            at: Duration::from_millis(ms),
            key,
            data: data.into(),
        };
        Clip {
            packing,
            size: (640, 360),
            colours: moments::OF_A_CALL,
            pictures: vec![
                piece(0, true, key),
                piece(300, false, delta),
                piece(600, false, delta),
                piece(900, true, key),
                piece(1_200, false, delta),
            ],
            sound: vec![piece(500, true, &[1, 2, 3]), piece(520, true, &[4, 5])],
            sound_codec: SoundCodec::Opus,
            length: Duration::from_millis(1_500),
        }
    }

    /// When each of `pieces` comes, whether it is a key picture, and what it holds.
    fn held(read: &VideoClip, pieces: &[Read]) -> Vec<(u128, bool, Vec<u8>)> {
        pieces
            .iter()
            .map(|piece| {
                let bytes = read.file[piece.start..piece.start + piece.len].to_vec();
                (piece.at.as_millis(), piece.key, bytes)
            })
            .collect()
    }

    #[test]
    fn an_h264_clip_reads_back_as_the_same_mp4() {
        let parameters = Parameters::of(KEY).unwrap();
        let clip = clip(Packing::H264(parameters.clone()), KEY, &[0, 0, 1, 0x41, 6]);
        let read = crate::mp4::read(mp4::write(&clip, &parameters)).unwrap();
        let PictureCodec::H264 { parameters, length_bytes } = &read.codec else {
            panic!("not H.264: {:?}", read.codec);
        };
        assert_eq!(*length_bytes, 4);
        assert_eq!(&**parameters, &KEY[..16]);
        let key = vec![0, 0, 0, 4, 0x65, 9, 8, 7];
        let delta = vec![0, 0, 0, 2, 0x41, 6];
        assert_eq!(
            held(&read, &read.pictures),
            [
                (0, true, key.clone()),
                (300, false, delta.clone()),
                (600, false, delta.clone()),
                (900, true, key),
                (1_200, false, delta),
            ]
        );
        let sound = read.sound.as_ref().unwrap();
        assert_eq!(sound.codec, SoundCodec::Opus);
        assert_eq!(
            held(&read, &sound.packets),
            [(500, true, vec![1, 2, 3]), (520, true, vec![4, 5])]
        );
    }

    /// A player told of the full range shows the pictures too pale.
    #[test]
    fn a_clip_says_its_pictures_have_the_range_of_television() {
        let parameters = Parameters::of(KEY).unwrap();
        let has = |file: &[u8], part: &[u8]| file.windows(part.len()).any(|at| at == part);
        let packing = Packing::H264(parameters.clone());
        let file = mp4::write(&clip(packing, KEY, &[0, 0, 1, 0x41, 6]), &parameters);
        assert!(has(&file, b"colrnclx\0\x01\0\x0d\0\x06\0"));
        let file = webm::write(&clip(Packing::Vp8, &[0, 1], &[1, 1]));
        // The element of the range, its length and its number, both in eight bytes.
        assert!(has(&file, b"\x55\xb9\x01\0\0\0\0\0\0\x08\0\0\0\0\0\0\0\x01"));
    }

    #[test]
    fn a_vp8_clip_reads_back_as_the_same_webm() {
        let clip = clip(Packing::Vp8, &[0, 1], &[1, 1]);
        let read = crate::webm::read(webm::write(&clip)).unwrap();
        assert_eq!(read.codec, PictureCodec::Vp8);
        let pictures = held(&read, &read.pictures);
        let keys: Vec<(u128, bool)> = pictures.iter().map(|(at, key, _)| (*at, *key)).collect();
        assert_eq!(keys, [(0, true), (300, false), (600, false), (900, true), (1_200, false)]);
        let sound = read.sound.as_ref().unwrap();
        assert_eq!(sound.codec, SoundCodec::Opus);
        assert_eq!(
            held(&read, &sound.packets),
            [(500, true, vec![1, 2, 3]), (520, true, vec![4, 5])]
        );
    }

    /// A call in which this user shares `video`, or nothing.
    fn sharing(video: Option<SharedVideo>) -> CallVm {
        CallVm {
            local_share: video.map(|video| ShareVm {
                video,
                audio: SharedAudio::None,
                follow_active_tab: false,
                transcoded: false,
                audio_can_change: false,
                cut: ShareCut::default(),
                flow: ShareFlow::Running,
            }),
            ..CallVm::default()
        }
    }

    fn monitor() -> SharedVideo {
        SharedVideo::Monitor { name: "DP-1".into() }
    }

    async fn save(clips: &Clips) -> ClipState {
        clips.save_now(&Events::default()).await;
        clips.vm().snapshot().last.clone()
    }

    #[tokio::test]
    async fn a_share_is_kept_while_it_runs_and_saved_when_asked() {
        let folder = tempfile::tempdir().unwrap();
        let clips = Clips::default();
        clips.set_keep(Duration::from_secs(30));
        clips.call(&sharing(Some(monitor())));
        assert_eq!(clips.vm().snapshot().keeps, None, "no frontend offers it");
        clips.use_folder(folder.path().to_owned());
        assert_eq!(clips.vm().snapshot().keeps, Some(Duration::from_secs(30)));
        assert_eq!(save(&clips).await, ClipState::Failed(ClipFailed::NothingYet));

        clips.size(640, 360);
        clips.sent(TrackKind::Camera, VideoCodec::Vp8, &[0, 7]);
        clips.sent(TrackKind::Screen, VideoCodec::Vp8, &[0, 1]);
        clips.sent(TrackKind::ScreenAudio, VideoCodec::Vp8, &[2]);
        let ClipState::Saved { file } = save(&clips).await else {
            panic!("not saved: {:?}", clips.vm());
        };
        let bytes = std::fs::read(folder.path().join(&*file)).unwrap();
        let read = crate::webm::read(bytes).unwrap();
        assert_eq!(held(&read, &read.pictures), [(0, true, vec![0, 1])]);

        clips.call(&sharing(None));
        assert_eq!(clips.vm().snapshot().keeps, None);
        assert!(clips.lock().moments.is_empty(), "it is kept after the share");
        clips.sent(TrackKind::Screen, VideoCodec::Vp8, &[0, 1]);
        assert!(clips.lock().moments.is_empty(), "it is kept without a share");
    }

    #[test]
    fn nothing_is_kept_when_turned_off_or_when_another_app_encodes() {
        let clips = Clips::default();
        clips.use_folder(PathBuf::from("/nowhere"));
        clips.set_keep(Duration::from_secs(30));
        clips.call(&sharing(Some(SharedVideo::Stream { name: "OBS".into() })));
        assert_eq!(clips.vm().snapshot().keeps, None);
        clips.call(&sharing(Some(monitor())));
        assert!(clips.vm().snapshot().keeps.is_some());
        clips.set_keep(Duration::ZERO);
        assert_eq!(clips.vm().snapshot().keeps, None);
    }

    #[tokio::test]
    async fn a_clip_that_cannot_be_written_says_so() {
        let clips = Clips::default();
        clips.use_folder(PathBuf::from("/dev/null/clips"));
        clips.set_keep(Duration::from_secs(30));
        clips.call(&sharing(Some(monitor())));
        clips.size(640, 360);
        clips.sent(TrackKind::Screen, VideoCodec::Vp8, &[0, 1]);
        assert_eq!(save(&clips).await, ClipState::Failed(ClipFailed::Write));
    }

    #[test]
    fn a_clip_is_named_for_when_it_was_saved() {
        let now: jiff::ZonedDateTime = "2026-12-25T14:05:09[UTC]".parse().unwrap();
        assert_eq!(file_name(&now, &Packing::Vp8), "Clip 2026-12-25 14.05.09.webm");
    }
}
