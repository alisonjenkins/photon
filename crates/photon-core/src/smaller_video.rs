//! Making a video smaller before it is sent: see [`photon_api::smaller`].
//!
//! The pictures are decoded one after another in a confined child, made smaller and encoded
//! anew. The sound is moved over as it is.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use futures_channel::oneshot;
use photon_api::Observable;
use photon_platform::call_encode::CallEncoders;
use photon_platform::call_encode::CallVideoConfig;
use photon_platform::call_encode::CallVideoEncoder;
use photon_platform::codec::VideoCodec;
use photon_platform::video_player::SoundCodec;
use photon_platform::video_player::VideoClip;
use photon_platform::video_reader::VideoReader;
use photon_types::I420Frame;

use crate::call::media_pipeline::fit;
use crate::clip_file;
use crate::device_check::CheckDevices;
use crate::request_ui_wake;
use crate::share_clip::h264::Parameters;
use crate::share_clip::moments::Clip;
use crate::share_clip::moments::Packing;
use crate::share_clip::moments::Piece;
use crate::share_clip::mp4;

/// The largest picture, lying or standing, and how much a second of it takes.
const LARGEST: (u32, u32) = (1_280, 720);
const KBPS: u32 = 2_500;
/// The least a second takes, however small the picture.
const LEAST_KBPS: u32 = 400;
const FRAMERATE: u32 = 30;
/// The least time between two pictures: a little under a thirtieth of a second, as cameras are
/// not that even.
const APART: Duration = Duration::from_millis(28);
/// How often a player can jump into the video.
const KEY_EVERY: Duration = Duration::from_secs(3);

/// The videos being made smaller, one after another.
pub struct Shrinking {
    reader: OnceLock<Arc<dyn VideoReader>>,
    /// Counts the videos, and says up to which they were given up.
    turn: AtomicU64,
    stopped: AtomicU64,
    /// Held while one is worked on.
    busy: Mutex<()>,
    seen: Arc<Observable<Option<u8>>>,
}

impl Default for Shrinking {
    fn default() -> Self {
        Self {
            reader: OnceLock::new(),
            turn: AtomicU64::new(0),
            stopped: AtomicU64::new(0),
            busy: Mutex::default(),
            seen: Arc::new(Observable::new(None, request_ui_wake)),
        }
    }
}

impl Shrinking {
    /// The first one stays.
    pub fn use_reader(&self, reader: Arc<dyn VideoReader>) {
        self.reader.get_or_init(|| reader);
    }

    pub fn reads(&self) -> bool {
        self.reader.get().is_some()
    }

    pub fn seen(&self) -> Arc<Observable<Option<u8>>> {
        Arc::clone(&self.seen)
    }

    fn tell(&self, done: Option<u8>) {
        if *self.seen.snapshot() != done {
            self.seen.publish(done);
        }
    }

    /// Give up what is in hand or waits.
    pub fn stop(&self) {
        let last = self.turn.load(Ordering::Relaxed);
        self.stopped.store(last, Ordering::Relaxed);
    }

    /// The number of the next one, to give to [`Self::smaller`].
    fn next(&self) -> u64 {
        self.turn.fetch_add(1, Ordering::Relaxed).saturating_add(1)
    }

    /// See [`SmallerApi::smaller_video`](photon_api::smaller::SmallerApi::smaller_video).
    pub fn video(
        self: &Arc<Self>,
        devices: Option<&CheckDevices>,
        filename: String,
        bytes: Vec<u8>,
    ) -> impl Future<Output = (String, Vec<u8>)> + Send + use<> {
        let shrinking = Arc::clone(self);
        let encoders = devices.map(|devices| Arc::clone(&devices.encoders));
        let turn = shrinking.next();
        async move {
            let file = Arc::new(bytes);
            let (done, result) = oneshot::channel();
            if let Some(encoders) = encoders {
                let read = Arc::clone(&file);
                // A thread of its own, as this takes far longer than other work off the thread.
                let thread = std::thread::Builder::new().name("smaller-video".to_owned());
                let spawned = thread.spawn(move || {
                    // Nobody waits for one that was given up.
                    let _ = done.send(shrinking.smaller(turn, &read, &*encoders));
                });
                if let Err(error) = spawned {
                    tracing::error!(%error, "no thread to make a video smaller");
                }
            }
            let Some(made) = result.await.ok().flatten() else {
                let bytes = Arc::try_unwrap(file).unwrap_or_else(|file| file.to_vec());
                return (filename, bytes);
            };
            tracing::info!(before = file.len(), after = made.len(), "made smaller");
            (name(&filename), made)
        }
    }

    /// The video in `file` as a smaller MP4 file; `None` when it cannot be read, would hardly
    /// get smaller, or was given up. Blocks for a good part of the time it lasts.
    fn smaller(&self, turn: u64, file: &Arc<Vec<u8>>, encoders: &dyn CallEncoders) -> Option<Vec<u8>> {
        let _alone = self.busy.lock();
        let reader = self.reader.get()?;
        let on = |percent| {
            let wanted = turn > self.stopped.load(Ordering::Relaxed);
            if wanted {
                self.tell(Some(percent));
            }
            wanted
        };
        let made = smaller(file, &**reader, encoders, &on);
        self.tell(None);
        made
    }
}

/// `on` is told how much is done, and says whether to go on.
fn smaller(
    file: &Arc<Vec<u8>>,
    reader: &dyn VideoReader,
    encoders: &dyn CallEncoders,
    on: &dyn Fn(u8) -> bool,
) -> Option<Vec<u8>> {
    let clip = clip_file::read(Arc::clone(file))
        .inspect_err(|error| tracing::info!(%error, "a video is sent as it is"))
        .ok()?;
    if !on(0) || clip.pictures.is_empty() {
        return None;
    }
    let sound_codec = clip.sound.as_ref().map_or(SoundCodec::Opus, |sound| sound.codec.clone());
    if !matches!(sound_codec, SoundCodec::Aac { .. } | SoundCodec::Opus) {
        tracing::info!("a video is sent as it is: its sound does not go in an MP4 file here");
        return None;
    }
    // A little less is not worth what encoding it again takes from it.
    let worth_it = file.len().saturating_sub(file.len() / 4);
    let mut made = Film {
        encoders,
        worth_it,
        length: clip.length,
        meaning: crate::mp4::colours(file),
        ..Film::new(encoders)
    };
    let whole = reader.read(&clip, &mut |at, picture| {
        if on(share(at, clip.length)) && made.see(at, &picture).is_some() {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    });
    if !whole {
        tracing::info!("a video is sent as it is: it was not made smaller to its end");
        return None;
    }
    let made = made.finish(sound_of(&clip), sound_codec)?;
    (made.len() < worth_it).then_some(made)
}

/// How much of `length` lies before `at`, in percent.
fn share(at: Duration, length: Duration) -> u8 {
    let share = at.as_millis().saturating_mul(100).checked_div(length.as_millis());
    u8::try_from(share.unwrap_or(0).min(100)).unwrap_or(100)
}

fn sound_of(clip: &VideoClip) -> Vec<Piece> {
    let Some(sound) = &clip.sound else {
        return Vec::new();
    };
    // As they lie in the file, without what a decoder is given with them.
    let packet = |piece: &photon_platform::video_player::Piece| {
        let end = piece.start.checked_add(piece.len)?;
        Some(Piece {
            at: piece.at,
            key: true,
            data: clip.file.get(piece.start..end)?.into(),
        })
    };
    sound.packets.iter().filter_map(packet).collect()
}

/// What is encoded so far.
struct Film<'a> {
    encoders: &'a dyn CallEncoders,
    encoder: Option<Box<dyn CallVideoEncoder>>,
    size: (u32, u32),
    /// How many bytes it may take at most, and how long it is.
    worth_it: usize,
    length: Duration,
    /// What the numbers of the pictures mean, as in [`Clip::colours`].
    meaning: Option<[u8; 7]>,
    last: Option<Duration>,
    last_key: Duration,
    /// When the pictures are shown that the encoder got since it last gave some back.
    inside: Vec<Duration>,
    parameters: Option<Parameters>,
    pictures: Vec<Piece>,
    /// How many bytes those take.
    bytes: usize,
}

impl<'a> Film<'a> {
    fn new(encoders: &'a dyn CallEncoders) -> Self {
        Self {
            encoders,
            encoder: None,
            size: LARGEST,
            worth_it: 0,
            length: Duration::ZERO,
            meaning: None,
            last: None,
            last_key: Duration::ZERO,
            inside: Vec::new(),
            parameters: None,
            pictures: Vec::new(),
            bytes: 0,
        }
    }

    /// Encode `picture`, which is shown at `at`. `None` when the video cannot be made, or not
    /// small enough.
    fn see(&mut self, at: Duration, picture: &I420Frame) -> Option<()> {
        if self.last.is_some_and(|last| at.saturating_sub(last) < APART) {
            return Some(());
        }
        if self.encoder.is_none() {
            self.open(picture)?;
        }
        let (width, height) = self.size;
        let made;
        let picture = if self.size == (picture.width(), picture.height()) {
            picture
        } else {
            made = self.encoders.scale_i420(picture, width, height)?;
            &made
        };
        let encoder = self.encoder.as_mut()?;
        self.last = Some(at);
        if at.saturating_sub(self.last_key) >= KEY_EVERY {
            self.last_key = at;
            encoder.request_keyframe();
        }
        self.inside.push(at);
        let packets = encoder
            .encode(picture)
            .inspect_err(|error| tracing::warn!(%error, "a picture of a video was not encoded"))
            .ok()?;
        if packets.is_empty() {
            return Some(());
        }
        // An encoder leaves a picture out where it would take too much room. So what it gives is
        // of the last pictures it got, and the ones before those are gone.
        let gone = self.inside.len().saturating_sub(packets.len());
        let times = std::mem::take(&mut self.inside).into_iter().skip(gone);
        for (at, packet) in times.zip(packets) {
            let data = packet.data.as_bytes();
            self.bytes = self.bytes.saturating_add(data.len());
            if self.bytes >= self.worth_it {
                tracing::info!("a video is sent as it is: it is too lively to get smaller");
                return None;
            }
            let parameters = Parameters::of(data);
            let key = parameters.is_some();
            match (&self.parameters, parameters) {
                (None, None) => return None,
                (None, new) => self.parameters = new,
                // The file has them once, at its front.
                (Some(old), Some(new)) if *old != new => return None,
                _ => {}
            }
            self.pictures.push(Piece {
                at,
                key,
                data: data.into(),
            });
        }
        Some(())
    }

    /// Open the encoder for pictures like `first`, unless the video would hardly get smaller.
    fn open(&mut self, first: &I420Frame) -> Option<()> {
        let (width, height) = (first.width(), first.height());
        let (long, short) = LARGEST;
        let largest = if width >= height { (long, short) } else { (short, long) };
        self.size = fit(largest, width, height);
        let pixels = |(width, height): (u32, u32)| width.saturating_mul(height);
        let part = u64::from(KBPS).saturating_mul(u64::from(pixels(self.size)));
        let part = part.checked_div(u64::from(pixels(LARGEST))).unwrap_or(0);
        let bitrate_kbps = u32::try_from(part).unwrap_or(KBPS).clamp(LEAST_KBPS, KBPS);
        let bytes = self.length.as_millis().saturating_mul(u128::from(bitrate_kbps)) / 8;
        if usize::try_from(bytes).map_or(true, |bytes| bytes >= self.worth_it) {
            tracing::info!(bytes, "a video is sent as it is: it is small for its length");
            return None;
        }
        // Players take a large picture without a word on it for one of television.
        let television = width.max(height) >= 1_280 || width.min(height) > 576;
        self.meaning.get_or_insert(if television {
            [0, 1, 0, 1, 0, 1, 0]
        } else {
            [0, 6, 0, 6, 0, 6, 0]
        });
        let config = CallVideoConfig {
            codec: VideoCodec::H264,
            width: self.size.0,
            height: self.size.1,
            bitrate_kbps,
            max_framerate: FRAMERATE,
        };
        self.encoder = self
            .encoders
            .file_encoder(config)
            .inspect_err(|error| tracing::warn!(%error, "nothing here encodes a video"))
            .ok();
        self.encoder.is_some().then_some(())
    }

    fn finish(self, sound: Vec<Piece>, sound_codec: SoundCodec) -> Option<Vec<u8>> {
        let parameters = self.parameters?;
        let clip = Clip {
            packing: Packing::H264(parameters.clone()),
            size: self.size,
            colours: self.meaning?,
            pictures: self.pictures,
            sound,
            sound_codec,
            length: self.length,
        };
        Some(mp4::write(&clip, &parameters))
    }
}

/// What a smaller `filename` is called: it is an MP4 file whatever it was.
fn name(filename: &str) -> String {
    let name = filename.rsplit_once('.').map_or(filename, |(name, _)| name);
    format!("{name}.mp4")
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::unimplemented,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use photon_platform::call_encode::AudioTuning;
    use photon_platform::call_encode::CallAudioEncoder;
    use photon_platform::call_encode::CallPacket;
    use photon_platform::codec::CodecImpl;
    use photon_platform::codec::EncoderError;
    use photon_platform::fake::FakeCallEncoders;
    use photon_types::MjpegFrame;
    use photon_types::PlaintextMedia;

    use super::*;

    /// A second of 128 by 72 pixels, with AAC.
    const FILE: &[u8] = include_bytes!("../tests/data/turned.mov");
    const KEY: &[u8] = &[0, 0, 0, 1, 0x67, 66, 0xc0, 30, 5, 0, 0, 0, 1, 0x68, 1, 2, 0, 0, 1, 0x65, 9];

    /// `file` with a box at its end that says nothing, so that it is worth making smaller.
    fn padded(file: &[u8]) -> Arc<Vec<u8>> {
        let mut file = file.to_vec();
        file.extend_from_slice(&[0, 0x10, 0, 0, b'f', b'r', b'e', b'e']);
        file.resize(file.len().saturating_add(0x0f_fff8), 0);
        Arc::new(file)
    }

    /// Gives as many pictures of `size` as the file has, or stops after `most`.
    struct Reader {
        size: (u32, u32),
        most: usize,
    }

    impl VideoReader for Reader {
        fn read(
            &self,
            clip: &VideoClip,
            take: &mut dyn FnMut(Duration, I420Frame) -> ControlFlow<()>,
        ) -> bool {
            let (width, height) = self.size;
            let side = |side: u32| usize::try_from(side).unwrap();
            let all = side(width).saturating_mul(side(height));
            let (all, part) = (vec![90; all], vec![128; all.div_euclid(4)]);
            let mut times: Vec<Duration> = clip.pictures.iter().map(|piece| piece.at).collect();
            times.sort_unstable();
            for at in times.into_iter().take(self.most) {
                let picture = I420Frame::from_planes(width, height, &all, &part, &part, 0).unwrap();
                if take(at, picture).is_break() {
                    return false;
                }
            }
            self.most >= clip.pictures.len()
        }
    }

    /// Makes H.264 of a few bytes and some more, and leaves the third picture out.
    struct Encoder(u32, usize);

    impl CallVideoEncoder for Encoder {
        fn implementation(&self) -> CodecImpl {
            CodecImpl::Software {
                codec: "test".to_owned(),
            }
        }

        fn request_keyframe(&mut self) {}

        fn encode_mjpeg(&mut self, _: &[u8]) -> Option<Result<Vec<CallPacket>, EncoderError>> {
            None
        }

        fn encode(&mut self, _: &I420Frame) -> Result<Vec<CallPacket>, EncoderError> {
            self.0 = self.0.saturating_add(1);
            let mut data = match self.0 {
                1 => KEY.to_vec(),
                3 => return Ok(Vec::new()),
                _ => vec![0, 0, 1, 0x41, 6],
            };
            data.resize(data.len().saturating_add(self.1), 7);
            Ok(vec![CallPacket {
                data: PlaintextMedia::from_encoder(data),
                keyframe: false,
            }])
        }
    }

    #[derive(Default)]
    struct Encoders(Mutex<Option<CallVideoConfig>>, usize);

    impl CallEncoders for Encoders {
        fn video_encoder(
            &self,
            config: CallVideoConfig,
        ) -> Result<Box<dyn CallVideoEncoder>, EncoderError> {
            *self.0.lock().unwrap() = Some(config);
            Ok(Box::new(Encoder(0, self.1)))
        }

        fn opus_encoder(
            &self,
            _: u32,
            _: u16,
            _: AudioTuning,
        ) -> Result<Box<dyn CallAudioEncoder>, EncoderError> {
            unimplemented!("the sound is not encoded")
        }

        fn rgba_to_i420(&self, _: u32, _: u32, _: &[u8]) -> I420Frame {
            unimplemented!("no picture is RGBA")
        }

        fn scale_i420(&self, frame: &I420Frame, width: u32, height: u32) -> Option<I420Frame> {
            FakeCallEncoders::new().scale_i420(frame, width, height)
        }

        fn decode_mjpeg(&self, _: &MjpegFrame) -> Option<I420Frame> {
            None
        }

        fn resample(&self, _: &[f32], _: u16, _: u32, _: u32) -> Vec<f32> {
            unimplemented!("the sound is not encoded")
        }
    }

    fn shrink(file: &Arc<Vec<u8>>, size: (u32, u32), most: usize) -> (Option<Vec<u8>>, Encoders) {
        let encoders = Encoders::default();
        let made = smaller(file, &Reader { size, most }, &encoders, &|_| true);
        (made, encoders)
    }

    #[test]
    fn a_large_video_gets_fewer_pixels_and_keeps_its_sound_and_its_times() {
        let (made, encoders) = shrink(&padded(FILE), (1_080, 1_920), usize::MAX);
        let made = made.unwrap();
        let config = encoders.0.lock().unwrap().unwrap();
        assert_eq!((config.width, config.height), (720, 1_280));
        assert_eq!(config.bitrate_kbps, KBPS);

        let before = clip_file::read(FILE.to_vec()).unwrap();
        let after = clip_file::read(made.clone()).unwrap();
        assert_eq!(after.turn, photon_platform::video_player::Turn::None);
        let mut times: Vec<u128> = before.pictures.iter().map(|one| one.at.as_millis()).collect();
        times.sort_unstable();
        times.remove(2);
        let kept: Vec<u128> = after.pictures.iter().map(|one| one.at.as_millis()).collect();
        assert_eq!(kept, times, "the one left out moved the others");

        let (old, new) = (before.sound.as_ref().unwrap(), after.sound.as_ref().unwrap());
        assert_eq!(new.codec, old.codec);
        assert!(new.packets.len() > 20);
        let packets = |clip: &VideoClip, count: usize| -> Vec<Option<Vec<u8>>> {
            (0..count).map(|at| clip.sound(at)).collect()
        };
        let count = old.packets.len();
        assert_eq!(packets(&after, count), packets(&before, count));
        let apart = |(old, new): (&photon_platform::video_player::Piece, &photon_platform::video_player::Piece)| old.at.abs_diff(new.at);
        let worst = old.packets.iter().zip(new.packets.iter()).map(apart).max().unwrap();
        assert!(worst < Duration::from_millis(2), "{worst:?}");
        assert_eq!(crate::mp4::colours(&made), Some([0, 1, 0, 1, 0, 1, 0]));
    }

    #[test]
    fn a_small_picture_takes_less_and_keeps_its_size() {
        let (made, encoders) = shrink(&padded(FILE), (320, 180), usize::MAX);
        let config = encoders.0.lock().unwrap().unwrap();
        assert_eq!((config.width, config.height, config.bitrate_kbps), (320, 180, LEAST_KBPS));
        assert_eq!(crate::mp4::colours(&made.unwrap()), Some([0, 6, 0, 6, 0, 6, 0]));
    }

    #[test]
    fn what_cannot_be_made_smaller_is_left_alone() {
        let (made, encoders) = shrink(&Arc::new(FILE.to_vec()), (1_920, 1_080), usize::MAX);
        assert!(made.is_none() && encoders.0.lock().unwrap().is_none(), "small already");
        assert!(shrink(&padded(FILE), (1_920, 1_080), 5).0.is_none(), "not read to its end");
        assert!(shrink(&padded(b"a letter"), (1_920, 1_080), 5).0.is_none());
        let song = include_bytes!("../tests/data/song.mp3");
        assert!(shrink(&padded(song), (1_920, 1_080), 5).0.is_none());
    }

    #[test]
    fn a_video_that_takes_too_much_is_given_up_early() {
        let encoders = Encoders(Mutex::default(), 200_000);
        let reader = Reader { size: (1_920, 1_080), most: usize::MAX };
        let furthest = std::cell::Cell::new(0);
        let made = smaller(&padded(FILE), &reader, &encoders, &|percent| {
            furthest.set(percent);
            true
        });
        assert!(made.is_none());
        assert!((1..50).contains(&furthest.get()), "{}", furthest.get());
    }

    #[test]
    fn it_says_how_far_it_is_and_can_be_given_up() {
        let shrinking = Shrinking::default();
        let size = (640, 360);
        shrinking.use_reader(Arc::new(Reader { size, most: usize::MAX }));
        let turn = shrinking.next();
        assert!(shrinking.smaller(turn, &padded(FILE), &Encoders::default()).is_some());
        assert!(shrinking.seen().version() > 2, "it said nothing");
        assert_eq!(*shrinking.seen().snapshot(), None);

        let turn = shrinking.next();
        shrinking.stop();
        assert!(shrinking.smaller(turn, &padded(FILE), &Encoders::default()).is_none());
    }

    #[test]
    fn it_is_an_mp4_file_by_its_name_too() {
        assert_eq!(name("a.b.MOV"), "a.b.mp4");
        assert_eq!(name("holiday"), "holiday.mp4");
    }
}
