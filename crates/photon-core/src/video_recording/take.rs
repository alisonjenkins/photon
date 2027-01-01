//! One recording: the camera or the screen, the microphone, and the thread that encodes what they give.

use std::sync::Arc;
use std::sync::Weak;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;
use std::time::Duration;
use std::time::Instant;

use futures_channel::oneshot;
use photon_api::DraftId;
use photon_api::drafts::DraftAttachment;
use photon_api::strings::MessageId;
use photon_api::video_recording::FilmSource;
use photon_api::video_recording::FilmingState;
use photon_api::video_recording::LONGEST;
use photon_platform::call_encode::AudioTuning;
use photon_platform::call_encode::CallAudioEncoder;
use photon_platform::call_encode::CallEncoders;
use photon_platform::call_encode::CallVideoConfig;
use photon_platform::call_encode::CallVideoEncoder;
use photon_platform::capture::AudioFrameSink;
use photon_platform::capture::CaptureHandle;
use photon_platform::capture::VideoFrameSink;
use photon_platform::codec::VideoCodec;
use photon_platform::screen::CaptureStartError;
use photon_platform::screen::PickError;
use photon_platform::screen::PickRequest;
use photon_platform::ScreenCaptureBackend;
use photon_types::AudioFrame;
use photon_types::I420Frame;
use photon_types::VideoPicture;
use photon_types::audio_mix::downmix_to_mono;
use photon_types::audio_mix::downmix_to_stereo;

use super::VideoRecorder;
use crate::call::controls::camera_error_message;
use crate::call::controls::error_chain;
use crate::call::controls::microphone_error_message;
use crate::call::media_pipeline::fit;
use crate::camera_effect::CameraEffectControl;
use crate::camera_effect::CameraEffectRunner;
use crate::device_check::CallStart;
use crate::device_check::CheckDevices;
use crate::device_check::camera_picture;
use crate::share_clip::moments::Moments;
use crate::share_clip::video_file;

/// Opus's own rate.
const RATE: u32 = 48_000;
/// The samples of both channels in one packet of 20 ms.
const PACKET: usize = 1_920;
/// The largest picture that is kept, and how much a second of it takes. A larger one is made
/// smaller. A screen is kept larger, as it has text to read.
const CAMERA: ((u32, u32), u32) = ((1_280, 720), 2_000);
const SCREEN: ((u32, u32), u32) = ((1_920, 1_080), 3_500);
const FRAMERATE: u32 = 30;
/// The least time between two pictures. A little under a thirtieth of a second, as a camera is
/// not that even.
const APART: Duration = Duration::from_millis(28);
/// How often a player can jump into the video.
const KEY_EVERY: Duration = Duration::from_secs(3);
/// The most pictures that wait for the encoder. More are left out.
const MOST_WAITING: usize = 3;
/// After this long without a picture the last one is taken again: a screen on which nothing
/// moves gives none.
const STILL: Duration = Duration::from_millis(500);

enum Given {
    Picture(Instant, VideoPicture),
    Sound(Instant, AudioFrame),
    End,
}

/// The open devices, to be dropped once they are not wanted.
pub struct Devices {
    _pictures: CaptureHandle,
    _microphone: Option<CaptureHandle>,
}

/// A recording under way.
pub struct Take {
    given: Sender<Given>,
    devices: Option<Devices>,
    result: oneshot::Receiver<Option<DraftAttachment>>,
}

impl Take {
    /// Take nothing more in. Gives the devices back, for the caller to drop.
    pub fn end(&mut self) -> Option<Devices> {
        let _ = self.given.send(Given::End);
        self.devices.take()
    }

    /// What was recorded, once it is encoded to its end; `None` when that is nothing.
    pub async fn recorded(mut self) -> Option<DraftAttachment> {
        drop(self.end());
        self.result.await.ok().flatten()
    }
}

/// Whether a screen can be recorded.
pub fn films_screen(recorder: &VideoRecorder) -> bool {
    recorder.screen().is_some()
}

/// Record for `draft` with the `chosen` devices, or the system's where one is away.
pub async fn record(
    recorder: Arc<VideoRecorder>,
    devices: CheckDevices,
    effects: Arc<CameraEffectControl>,
    chosen: CallStart,
    draft: DraftId,
    source: FilmSource,
) {
    let turn = recorder.begin(&draft, source);
    let fail = |why| recorder.show(turn, |shown| shown.state = FilmingState::Failed(why));
    let (given, taken) = channel();
    let (done, result) = oneshot::channel();
    let waiting = Arc::new(AtomicUsize::new(0));
    let film = Film {
        effect: (source == FilmSource::Camera).then(|| CameraEffectRunner::new(effects)),
        largest: match source {
            FilmSource::Camera => CAMERA,
            FilmSource::Screen => SCREEN,
        },
        ..Film::new(Arc::clone(&devices.encoders), Arc::clone(&waiting))
    };
    let told = Arc::downgrade(&recorder);
    let thread = std::thread::Builder::new()
        .name("video-recording".to_owned())
        .spawn(move || {
            let film = film.take_all(&taken, &told, turn);
            // Nobody waits for one that was discarded.
            let _ = done.send(film.finish());
        });
    if let Err(error) = thread {
        tracing::error!(%error, "no thread to record a video");
        return fail(MessageId::CameraDidNotStart);
    }
    let microphone = open_microphone(&devices, chosen.microphone, given.clone()).await;
    let sink = pictures_into(given.clone(), waiting);
    let opened = match source {
        FilmSource::Camera => open_camera(&devices, chosen.camera, sink)
            .await
            .map_err(FilmingState::Failed)
            .map_err(Some),
        FilmSource::Screen => open_screen(recorder.screen(), sink).await,
    };
    let pictures = match opened {
        Ok(pictures) => pictures,
        Err(why) => {
            let _ = given.send(Given::End);
            // Without a reason the user thought better of it.
            recorder.change(|held| {
                if held.turn == turn {
                    match (why, &mut held.shown) {
                        (Some(why), Some(shown)) => shown.state = why,
                        (_, shown) => *shown = None,
                    }
                }
            });
            return;
        }
    };
    let (microphone, no_sound) = match microphone {
        Ok(microphone) => (Some(microphone), None),
        Err(why) => (None, Some(why)),
    };
    let mut take = Some(Take {
        given,
        devices: Some(Devices {
            _pictures: pictures,
            _microphone: microphone,
        }),
        result,
    });
    recorder.change(|held| {
        if held.turn == turn
            && let Some(shown) = &mut held.shown
        {
            shown.state = FilmingState::Recording;
            shown.no_sound = no_sound;
            held.take = take.take();
        }
    });
    // Given up while the devices opened: they go here, outside the lock.
    if let Some(mut unwanted) = take {
        drop(unwanted.end());
    }
}

async fn open_microphone(
    devices: &CheckDevices,
    chosen: Option<String>,
    given: Sender<Given>,
) -> Result<CaptureHandle, MessageId> {
    let there = devices.audio.list_inputs().await.unwrap_or_default();
    let chosen = chosen.filter(|id| there.iter().any(|device| device.id == *id));
    let sink: AudioFrameSink = Arc::new(move |frame| {
        // After the end nothing listens, and the microphone is about to go.
        let _ = given.send(Given::Sound(Instant::now(), frame));
    });
    devices.audio.start_capture(chosen, sink).await.map_err(|error| {
        tracing::warn!(error = %error_chain(&error), "a video without sound: no microphone");
        microphone_error_message(&error)
    })
}

/// Hands pictures on, unless too many wait.
fn pictures_into(given: Sender<Given>, waiting: Arc<AtomicUsize>) -> VideoFrameSink {
    Arc::new(move |picture| {
        if waiting.load(Ordering::Relaxed) >= MOST_WAITING {
            return;
        }
        waiting.fetch_add(1, Ordering::Relaxed);
        let _ = given.send(Given::Picture(Instant::now(), picture));
    })
}

/// Has the user pick a screen, and captures it. The error is `None` when they pick none.
async fn open_screen(
    screen: Option<&Arc<dyn ScreenCaptureBackend>>,
    sink: VideoFrameSink,
) -> Result<CaptureHandle, Option<FilmingState>> {
    let screen = screen.ok_or(Some(FilmingState::NoScreen))?;
    let can = screen.capabilities();
    let request = PickRequest {
        monitors: can.monitors,
        windows: can.windows,
    };
    let picked = match screen.pick(request).await {
        Ok(picked) => picked,
        Err(PickError::Cancelled) => return Err(None),
        Err(error) => {
            tracing::warn!(error = %error_chain(&error), "no screen was picked for a video");
            return Err(Some(FilmingState::NoScreen));
        }
    };
    screen.start(picked, sink).await.map_err(|error| {
        if matches!(error, CaptureStartError::Cancelled) {
            return None;
        }
        tracing::warn!(error = %error_chain(&error), "the screen was not captured for a video");
        Some(FilmingState::NoScreen)
    })
}

async fn open_camera(
    devices: &CheckDevices,
    chosen: Option<String>,
    sink: VideoFrameSink,
) -> Result<CaptureHandle, MessageId> {
    let there = devices.camera.list().await.unwrap_or_default();
    let chosen = chosen.filter(|id| there.iter().any(|device| device.id == *id));
    devices.camera.start(chosen, sink).await.map_err(|error| {
        tracing::warn!(error = %error_chain(&error), "the camera did not open for a video");
        camera_error_message(&error)
    })
}

/// The encoder of the pictures.
struct Pictures {
    encoder: Box<dyn CallVideoEncoder>,
    codec: VideoCodec,
    size: (u32, u32),
    /// The last picture, at the video's size.
    shown: I420Frame,
    first: Instant,
    /// When the last picture was taken in, and the last that a player can jump to.
    last: Instant,
    last_key: Instant,
}

/// What was recorded so far, encoded as it comes.
struct Film {
    encoders: Arc<dyn CallEncoders>,
    /// What is put behind the user; none for a screen.
    effect: Option<CameraEffectRunner>,
    largest: ((u32, u32), u32),
    waiting: Arc<AtomicUsize>,
    pictures: Option<Pictures>,
    opus: Option<Box<dyn CallAudioEncoder>>,
    /// Sound short of a packet.
    sound: Vec<f32>,
    moments: Moments,
}

impl Film {
    fn new(encoders: Arc<dyn CallEncoders>, waiting: Arc<AtomicUsize>) -> Self {
        let opus = encoders.opus_encoder(RATE, 2, AudioTuning::Voice);
        let opus = opus
            .inspect_err(|error| tracing::warn!(%error, "no encoder for the sound of a video"))
            .ok();
        Self {
            encoders,
            effect: None,
            largest: CAMERA,
            waiting,
            pictures: None,
            opus,
            sound: Vec::new(),
            moments: Moments::default(),
        }
    }

    /// Encode what is `given` until its end, telling `recorder` how long it is.
    fn take_all(mut self, given: &Receiver<Given>, recorder: &Weak<VideoRecorder>, turn: u64) -> Self {
        let mut told = 0;
        loop {
            let picture = match given.recv_timeout(STILL) {
                Ok(Given::Picture(at, picture)) => {
                    let picture = self.see(at, picture);
                    self.waiting.fetch_sub(1, Ordering::Relaxed);
                    picture
                }
                Ok(Given::Sound(at, sound)) => {
                    self.hear(at, &sound);
                    self.stay(at);
                    None
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.stay(Instant::now());
                    None
                }
                Ok(Given::End) => {
                    self.stay(Instant::now());
                    return self;
                }
                Err(RecvTimeoutError::Disconnected) => return self,
            };
            let Some(recorder) = recorder.upgrade() else {
                return self;
            };
            if let Some(picture) = picture {
                recorder.slot.put(VideoPicture::I420(picture));
            }
            let length = self.length();
            if length.as_secs() > told {
                told = length.as_secs();
                recorder.show(turn, |shown| shown.length = Duration::from_secs(told));
            }
            if length >= LONGEST {
                tracing::info!("a video reached the longest it can be");
                recorder.stop();
                return self;
            }
        }
    }

    fn length(&self) -> Duration {
        self.pictures.as_ref().map_or(Duration::ZERO, |pictures| {
            pictures.last.saturating_duration_since(pictures.first)
        })
    }

    /// Encode `picture`, and give it back as it is seen by others; `None` when it is left out.
    fn see(&mut self, at: Instant, picture: VideoPicture) -> Option<I420Frame> {
        let too_soon = |pictures: &Pictures| at.saturating_duration_since(pictures.last) < APART;
        if self.pictures.as_ref().is_some_and(too_soon) {
            return None;
        }
        let picture = match &mut self.effect {
            Some(effect) => camera_picture(&*self.encoders, effect, picture)?,
            None => picture,
        };
        let picture = match picture {
            VideoPicture::I420(pixels) => pixels,
            VideoPicture::Rgba(rgba) => {
                self.encoders.rgba_to_i420(rgba.width, rgba.height, &rgba.data)
            }
            VideoPicture::Mjpeg(jpeg) => self.encoders.decode_mjpeg(&jpeg)?,
        };
        let size = match &self.pictures {
            Some(pictures) => pictures.size,
            None => fit(self.largest.0, picture.width(), picture.height()),
        };
        // A window may change its size; the video cannot.
        let picture = within(&*self.encoders, picture, size)?;
        if let Some(pictures) = &mut self.pictures {
            pictures.shown.clone_from(&picture);
        } else {
            self.pictures = Some(open_encoder(&*self.encoders, &picture, self.largest.1, at)?);
        }
        self.encode(at);
        Some(picture)
    }

    /// Nothing new came by `at`: once that is for long, the last picture is taken again.
    fn stay(&mut self, at: Instant) {
        let still = |pictures: &Pictures| at.saturating_duration_since(pictures.last) >= STILL;
        if self.pictures.as_ref().is_some_and(still) {
            self.encode(at);
        }
    }

    /// Encode the last picture as the one at `at`.
    fn encode(&mut self, at: Instant) {
        let Some(pictures) = &mut self.pictures else {
            return;
        };
        pictures.last = at;
        if at.saturating_duration_since(pictures.last_key) >= KEY_EVERY {
            pictures.last_key = at;
            pictures.encoder.request_keyframe();
        }
        match pictures.encoder.encode(&pictures.shown) {
            Ok(packets) => {
                for packet in packets {
                    let data = packet.data.as_bytes();
                    self.moments.picture(at, pictures.codec, pictures.size, data, Duration::MAX);
                }
            }
            Err(error) => tracing::warn!(%error, "a picture of the video was not encoded"),
        }
    }

    /// Encode `sound`. What comes before the first picture is left out.
    fn hear(&mut self, at: Instant, sound: &AudioFrame) {
        let Some(opus) = self.opus.as_mut().filter(|_| self.pictures.is_some()) else {
            return;
        };
        let stereo = downmix_to_stereo(&sound.data, sound.channels).unwrap_or_else(|| {
            let mono = downmix_to_mono(&sound.data, sound.channels);
            mono.into_iter().flat_map(|sample| [sample, sample]).collect()
        });
        if sound.sample_rate == RATE {
            self.sound.extend(stereo);
        } else {
            let resampled = self.encoders.resample(&stereo, 2, sound.sample_rate, RATE);
            self.sound.extend(resampled);
        }
        while self.sound.len() >= PACKET {
            let rest = self.sound.split_off(PACKET);
            let data = std::mem::replace(&mut self.sound, rest);
            let packet = opus.encode(&AudioFrame {
                sample_rate: RATE,
                channels: 2,
                data,
                timestamp_us: 0,
            });
            match packet {
                Ok(packet) => self.moments.sound(at, packet.as_bytes()),
                Err(error) => tracing::warn!(%error, "sound of the video was not encoded"),
            }
        }
    }

    /// The file; `None` when no picture came.
    fn finish(self) -> Option<DraftAttachment> {
        // The last picture stays as long as the ones before it.
        let end = self.pictures.as_ref()?.last.checked_add(Duration::from_millis(33))?;
        let (ending, bytes) = video_file(&self.moments.clip(end)?);
        Some(DraftAttachment {
            filename: format!("Video message.{ending}").into(),
            bytes: bytes.into(),
            preview: None,
        })
    }
}

/// `picture` as large as it fits in `size`, in the middle of black where it does not fill that.
fn within(
    encoders: &dyn CallEncoders,
    picture: I420Frame,
    size: (u32, u32),
) -> Option<I420Frame> {
    let (width, height) = fit(size, picture.width(), picture.height());
    let picture = if (width, height) == (picture.width(), picture.height()) {
        picture
    } else {
        encoders.scale_i420(&picture, width, height)?
    };
    if (width, height) == size {
        return Some(picture);
    }
    let margin = |full: u32, part: u32| full.saturating_sub(part).div_euclid(4);
    let (left, top) = (margin(size.0, width), margin(size.1, height));
    let half = |of: u32| of.div_euclid(2);
    let whole = Place {
        from: (width, height),
        at: (left.saturating_mul(2), top.saturating_mul(2)),
        size,
    };
    let halved = Place {
        from: (half(width), half(height)),
        at: (left, top),
        size: (half(size.0), half(size.1)),
    };
    let y = whole.plane(picture.y(), picture.y_stride(), 16)?;
    let u = halved.plane(picture.u(), picture.uv_stride(), 128)?;
    let v = halved.plane(picture.v(), picture.uv_stride(), 128)?;
    I420Frame::from_planes(size.0, size.1, &y, &u, &v, 0)
}

/// Where a plane of the size `from` lies in one of the size `size`.
struct Place {
    from: (u32, u32),
    at: (u32, u32),
    size: (u32, u32),
}

impl Place {
    /// `plane`, whose rows are `stride` apart, in the middle of `black`.
    fn plane(&self, plane: &[u8], stride: usize, black: u8) -> Option<Vec<u8>> {
        let whole = |of: u32| usize::try_from(of).ok();
        let (across, down) = (whole(self.size.0)?, whole(self.size.1)?);
        let (width, height) = (whole(self.from.0)?, whole(self.from.1)?);
        let (left, top) = (whole(self.at.0)?, whole(self.at.1)?);
        let mut out = vec![black; across.checked_mul(down)?];
        let rows = out.chunks_exact_mut(across).skip(top).take(height);
        for (into, row) in rows.zip(plane.chunks(stride)) {
            let into = into.get_mut(left..left.checked_add(width)?)?;
            into.copy_from_slice(row.get(..width)?);
        }
        Some(out)
    }
}

/// An encoder for pictures like `first`: H.264, which every phone and browser plays, or VP8
/// where there is no encoder for that.
fn open_encoder(
    encoders: &dyn CallEncoders,
    first: &I420Frame,
    bitrate_kbps: u32,
    at: Instant,
) -> Option<Pictures> {
    let size = (first.width(), first.height());
    let open = |codec| {
        let encoder = encoders.video_encoder(CallVideoConfig {
            codec,
            width: size.0,
            height: size.1,
            bitrate_kbps,
            max_framerate: FRAMERATE,
        });
        encoder
            .inspect_err(|error| tracing::debug!(%error, ?codec, "not an encoder for a video"))
            .ok()
            .map(|encoder| (encoder, codec))
    };
    let opened = open(VideoCodec::H264).or_else(|| open(VideoCodec::Vp8));
    if opened.is_none() {
        tracing::warn!(?size, "nothing here encodes a video");
    }
    let (encoder, codec) = opened?;
    Some(Pictures {
        encoder,
        codec,
        size,
        shown: first.clone(),
        first: at,
        last: at,
        last_key: at,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use photon_platform::fake::FakeCallEncoders;

    use super::*;

    #[test]
    fn a_smaller_picture_lies_in_the_middle_of_black() {
        let picture = I420Frame::from_planes(4, 2, &[200; 8], &[90; 2], &[60; 2], 0).unwrap();
        let shown = within(&FakeCallEncoders::new(), picture, (8, 6)).unwrap();
        assert_eq!((shown.width(), shown.height()), (8, 6));
        let rows: Vec<&[u8]> = shown.y().chunks(shown.y_stride()).collect();
        let (black, part) = ([16; 8], [16, 16, 200, 200, 200, 200, 16, 16]);
        assert_eq!(rows, [&black, &black, &part, &part, &black, &black]);
        assert_eq!(shown.u(), [128, 128, 128, 128, 128, 90, 90, 128, 128, 128, 128, 128]);
        assert_eq!(shown.v(), [128, 128, 128, 128, 128, 60, 60, 128, 128, 128, 128, 128]);
    }
}
