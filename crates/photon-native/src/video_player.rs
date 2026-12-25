//! Plays the videos people send.
//!
//! Pictures and sound are decoded in the confined children that decode calls (spec 010),
//! started for the video and gone with it. A thread for each hands them over in time with one
//! clock, which starts once both are ready, so neither waits for the other after that.

use std::sync::Arc;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

use photon_codec::pixel_convert::i420_to_rgba;
use photon_decoder::SandboxedDecoders;
use photon_decoder::host::Output as Decoded;
use photon_decoder::host::SandboxError;
use photon_decoder::host::TrackDecoder;
use photon_decoder::wire::TrackCodec;
use photon_platform::FrameSlot;
use photon_platform::video_player::PictureCodec;
use photon_platform::video_player::Piece;
use photon_platform::video_player::SmallVideo;
use photon_platform::video_player::SmallerPictures;
use photon_platform::video_player::SoundCodec;
use photon_platform::video_player::Turn;
use photon_platform::video_player::VideoClip;
use photon_platform::video_player::VideoPlayer;
use photon_platform::voice_player::TellVoice;
use photon_platform::voice_player::VoiceProgress;
use photon_platform::voice_player::VoiceRun;
use photon_types::AudioFrame;
use photon_types::I420Frame;
use photon_types::VideoFrame;

use crate::voice_player::LEAD;
use crate::voice_player::Output;
use crate::voice_player::SandboxedVoicePlayer;
use crate::voice_player::Speaker;
use crate::voice_player::TELL_EVERY;
use crate::voice_player::silence;

mod smaller;

/// How soon a wait notices that the video was stopped.
const NOTICE: Duration = Duration::from_millis(40);

/// Pictures this late are given up, to go on from a later one that needs none before it.
const TOO_LATE: Duration = Duration::from_secs(1);

/// How often decoding may start over before the video is given up.
const MOST_RESTARTS: usize = 20;

/// How many packets a decoder may ask for before its first picture: more than any codec holds
/// back.
const FIRST_WITHIN: usize = 32;

/// How many packets of sound are decoded before the one to start with. An MP3's may need sound
/// kept in several before it.
const WARMS_UP: usize = 4;

/// Plays videos, one at a time.
#[derive(Clone, Debug)]
pub struct SandboxedVideoPlayer {
    speaker: Arc<Mutex<()>>,
}

impl SandboxedVideoPlayer {
    /// A player that takes turns at the speaker with `voice`.
    #[must_use]
    pub fn beside(voice: &SandboxedVoicePlayer) -> Self {
        Self {
            speaker: voice.speaker(),
        }
    }
}

impl VideoPlayer for SandboxedVideoPlayer {
    fn play(&self, clip: VideoClip, from: Duration, slot: FrameSlot, tell: TellVoice) -> VoiceRun {
        let run = VoiceRun::default();
        let stopped = run.stopped();
        let speaker = Arc::clone(&self.speaker);
        let told = Arc::clone(&tell);
        let spawned = std::thread::Builder::new()
            .name("video".to_owned())
            .spawn(move || {
                let _alone = speaker.lock().unwrap_or_else(PoisonError::into_inner);
                let decoders = SandboxedDecoders::for_files();
                let sound = match clip.sound.as_ref().map(|sound| &sound.codec) {
                    Some(SoundCodec::Mp3 { .. }) => TrackCodec::Mp3,
                    Some(SoundCodec::Flac { .. }) => TrackCodec::Flac,
                    Some(SoundCodec::Vorbis { .. }) => TrackCodec::Vorbis,
                    Some(SoundCodec::Plain { .. }) => TrackCodec::Plain,
                    Some(SoundCodec::Opus) => TrackCodec::Opus,
                    Some(SoundCodec::Aac { .. }) | None => TrackCodec::Aac,
                };
                let pictures = pictures_codec(&clip);
                let played = Playing {
                    clip: &clip,
                    from,
                    stopped: &stopped,
                    tell: &*tell,
                };
                played.play(
                    &mut || decoders.file_pictures(pictures),
                    decoders.file_sound(sound),
                    &mut Output::default(),
                    &mut |picture| slot.put(turned(picture, clip.turn)),
                );
            });
        if let Err(error) = spawned {
            tracing::error!(%error, "could not start the thread that plays a video");
            told(VoiceProgress::Failed);
        }
        run
    }

    fn still(&self, clip: &VideoClip) -> Option<VideoFrame> {
        let decoders = SandboxedDecoders::for_this_system();
        let picture = first_picture(clip, &mut decoders.file_pictures(pictures_codec(clip)))?;
        Some(i420_to_rgba(&turned(picture, clip.turn)))
    }

    fn smaller(
        &self,
        clip: &VideoClip,
        wanted: SmallerPictures,
        tell: &(dyn Fn(u8) -> bool + Sync),
    ) -> Option<SmallVideo> {
        let mut decoder = SandboxedDecoders::for_files().file_pictures(pictures_codec(clip));
        smaller::smaller(clip, &mut decoder, wanted, tell)
    }
}

const fn pictures_codec(clip: &VideoClip) -> TrackCodec {
    match clip.codec {
        PictureCodec::Vp8 => TrackCodec::Vp8,
        PictureCodec::Vp9 => TrackCodec::Vp9,
        PictureCodec::H264 { .. } | PictureCodec::None => TrackCodec::H264File,
    }
}

/// The first picture that comes out of `decoder`.
fn first_picture(clip: &VideoClip, decoder: &mut impl Pictures) -> Option<I420Frame> {
    // One more packet than there are, an empty one, brings out what the decoder held back.
    let last = clip.pictures.len().min(FIRST_WITHIN);
    if last == 0 {
        return None;
    }
    for index in 0..=last {
        let packet = if index == last { Vec::new() } else { clip.picture(index)? };
        match decoder.next(&packet) {
            Ok(None) => {}
            Ok(Some(picture)) => return Some(picture),
            Err(error) => {
                tracing::warn!(%error, "no still could be made of a video");
                return None;
            }
        }
    }
    None
}

/// Where the pictures come from. A trait so that a test can stand in for the decoder's child.
trait Pictures {
    /// Decode `packet`, or an empty one after the last, and give the next picture in the order
    /// they are shown, if one is ready.
    fn next(&mut self, packet: &[u8]) -> Result<Option<I420Frame>, SandboxError>;
}

impl Pictures for TrackDecoder {
    fn next(&mut self, packet: &[u8]) -> Result<Option<I420Frame>, SandboxError> {
        Ok(match self.decode(packet)? {
            Decoded::Picture(picture) => Some(picture),
            // No card decodes files, so none is lent.
            Decoded::Nothing | Decoded::Samples(_) | Decoded::Lent(_) => None,
        })
    }
}

/// Where the sound comes from, as [`Pictures`].
trait Sound: Send {
    fn next(&mut self, packet: &[u8]) -> Result<Vec<f32>, SandboxError>;
}

impl Sound for TrackDecoder {
    fn next(&mut self, packet: &[u8]) -> Result<Vec<f32>, SandboxError> {
        Ok(match self.decode(packet)? {
            Decoded::Samples(samples) => samples,
            Decoded::Nothing | Decoded::Picture(_) | Decoded::Lent(_) => Vec::new(),
        })
    }
}

/// Counts from when everyone is ready.
struct Clock {
    /// How many are not ready yet, and when the last was.
    state: Mutex<(usize, Option<Instant>)>,
    started: Condvar,
}

impl Clock {
    const fn new(waits_for: usize) -> Self {
        Self {
            state: Mutex::new((waits_for, None)),
            started: Condvar::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, (usize, Option<Instant>)> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One more is ready. Each says so once, also when it has nothing to give.
    fn ready(&self) {
        let mut state = self.state();
        state.0 = state.0.saturating_sub(1);
        let all = state.0 == 0;
        if all {
            state.1 = Some(Instant::now());
        }
        drop(state);
        if all {
            self.started.notify_all();
        }
    }

    /// How long it has run. Nothing while it waits.
    fn now(&self) -> Duration {
        self.state().1.map_or(Duration::ZERO, |began| began.elapsed())
    }

    /// Wait until it has run `after`. `false` when `stopped` before that.
    fn wait_until(&self, after: Duration, stopped: &dyn Fn() -> bool) -> bool {
        loop {
            if stopped() {
                return false;
            }
            let state = self.state();
            let Some(began) = state.1 else {
                // Woken when it starts, and now and then to see whether to go on.
                drop(self.started.wait_timeout(state, NOTICE));
                continue;
            };
            drop(state);
            let left = after.saturating_sub(began.elapsed());
            if left.is_zero() {
                return true;
            }
            std::thread::sleep(left.min(NOTICE));
        }
    }
}

/// One playing of a video.
struct Playing<'a> {
    clip: &'a VideoClip,
    from: Duration,
    stopped: &'a (dyn Fn() -> bool + Sync),
    tell: &'a (dyn Fn(VoiceProgress) + Sync),
}

/// How showing the pictures went.
#[derive(Debug, PartialEq, Eq)]
enum Shown {
    ToTheEnd,
    Stopped,
    /// Not one could be decoded.
    None,
}

impl Playing<'_> {
    fn play<P: Pictures>(
        &self,
        pictures: &mut dyn FnMut() -> P,
        sound: impl Sound,
        speaker: &mut (impl Speaker + Send),
        show: &mut dyn FnMut(I420Frame),
    ) {
        if self.clip.pictures.is_empty() {
            return self.play_song(sound, speaker);
        }
        let has_sound = self.clip.sound.is_some();
        let clock = Clock::new(if has_sound { 2 } else { 1 });
        let shown = std::thread::scope(|threads| {
            if has_sound {
                let spawned = std::thread::Builder::new()
                    .name("video-sound".to_owned())
                    .spawn_scoped(threads, || {
                        self.play_sound(sound, speaker, &clock, false);
                    });
                if let Err(error) = spawned {
                    tracing::error!(%error, "a video plays without its sound");
                    clock.ready();
                }
            }
            self.show_pictures(pictures, &clock, show)
        });
        match shown {
            Shown::ToTheEnd if !(self.stopped)() => (self.tell)(VoiceProgress::Ended),
            Shown::None => (self.tell)(VoiceProgress::Failed),
            Shown::ToTheEnd | Shown::Stopped => {}
        }
    }

    /// Play a clip that is sound alone.
    fn play_song(&self, sound: impl Sound, speaker: &mut impl Speaker) {
        match self.play_sound(sound, speaker, &Clock::new(1), true) {
            Ran::ToTheEnd if !(self.stopped)() => (self.tell)(VoiceProgress::Ended),
            Ran::Nothing => (self.tell)(VoiceProgress::Failed),
            Ran::ToTheEnd | Ran::Stopped => {}
        }
    }

    /// Show each picture when it is due, starting with the one at [`Self::from`].
    fn show_pictures<P: Pictures>(
        &self,
        pictures: &mut dyn FnMut() -> P,
        clock: &Clock,
        show: &mut dyn FnMut(I420Frame),
    ) -> Shown {
        let mut first = self.clip.start_for(self.from);
        let mut shown = Progress::default();
        for _ in 0..MOST_RESTARTS {
            match self.show_run(first, &mut pictures(), clock, show, &mut shown) {
                Run::Ended => break,
                Run::Stopped => return Shown::Stopped,
                Run::GoOnFrom(next) => first = next,
            }
        }
        if !shown.any {
            clock.ready();
            tracing::warn!("no picture of a video could be decoded");
            return Shown::None;
        }
        Shown::ToTheEnd
    }

    /// Show the pictures from packet `first` on, which needs none before it.
    fn show_run(
        &self,
        first: usize,
        decoder: &mut impl Pictures,
        clock: &Clock,
        show: &mut dyn FnMut(I420Frame),
        shown: &mut Progress,
    ) -> Run {
        let pieces = self.clip.pictures.get(first..).unwrap_or_default();
        let mut times: Vec<Duration> = pieces.iter().map(|piece| piece.at).collect();
        times.sort_unstable();
        let mut times = times.into_iter().peekable();
        // H.264 gives a picture out some packets later, in its order; the others at once.
        let out_of_order = matches!(self.clip.codec, PictureCodec::H264 { .. });
        let mut index = first;
        loop {
            if (self.stopped)() {
                return Run::Stopped;
            }
            let ended = index >= self.clip.pictures.len();
            let packet = self.clip.picture(index).unwrap_or_default();
            if !ended && packet.is_empty() {
                tracing::warn!("a picture of a video is damaged, so it goes on from a later one");
                return self.next_start(index, Duration::MAX);
            }
            let picture = match decoder.next(&packet) {
                Ok(picture) => picture,
                Err(error) => {
                    tracing::warn!(%error, "a video goes on from a later picture");
                    return self.next_start(index, Duration::MAX);
                }
            };
            index = index.saturating_add(1);
            let Some(picture) = picture else {
                if ended {
                    return Run::Ended;
                }
                if !out_of_order {
                    // One that is never shown, only kept for those after it.
                    times.next();
                }
                continue;
            };
            // More pictures than packets: the rest have no time to be shown at.
            let Some(at) = times.next() else {
                return Run::Ended;
            };
            if times.peek().is_some_and(|&next| next <= self.from) {
                // Only decoded for those after it.
                continue;
            }
            let due = at.saturating_sub(self.from);
            if !shown.any {
                shown.any = true;
                show(picture);
                clock.ready();
                continue;
            }
            if !clock.wait_until(due, self.stopped) {
                return Run::Stopped;
            }
            let now = clock.now();
            let next_due = times.peek().map(|next| next.saturating_sub(self.from));
            // One whose time is over makes room for the next.
            if next_due.is_none_or(|next| now < next) {
                show(picture);
            }
            if due.saturating_sub(shown.told) >= TELL_EVERY && !(self.stopped)() {
                shown.told = due;
                (self.tell)(VoiceProgress::At(at));
            }
            if now.saturating_sub(due) > TOO_LATE
                && let Run::GoOnFrom(next) =
                    self.next_start(index, now.saturating_add(self.from))
            {
                tracing::info!("a video is decoded too slowly, so some pictures are left out");
                return Run::GoOnFrom(next);
            }
        }
    }

    /// The last packet from `index` on that needs none before it and is due by `by`; or, when
    /// `by` is the end of time, the first after `index`.
    fn next_start(&self, index: usize, by: Duration) -> Run {
        let after = index.saturating_add(1);
        let rest = self.clip.pictures.get(after..).unwrap_or_default();
        let found = if by == Duration::MAX {
            rest.iter().position(|piece| piece.key)
        } else {
            rest.iter().rposition(|piece| piece.key && piece.at <= by)
        };
        found.map_or(Run::Ended, |at| Run::GoOnFrom(after.saturating_add(at)))
    }

    /// Hand the sound from [`Self::from`] on to `speaker`, a little ahead of time, and say how
    /// far it is if it is `alone`.
    fn play_sound(
        &self,
        mut decoder: impl Sound,
        speaker: &mut impl Speaker,
        clock: &Clock,
        alone: bool,
    ) -> Ran {
        let Some(sound) = &self.clip.sound else {
            clock.ready();
            return Ran::Nothing;
        };
        let packets = &sound.packets;
        let first = packets.partition_point(|piece| piece.at <= self.from).saturating_sub(1);
        // Those before it, which it may need to sound right there.
        for packet in (first.saturating_sub(WARMS_UP)..first).filter_map(|at| self.clip.sound(at)) {
            let _ = decoder.next(&packet);
        }
        // Opening the speaker takes a while, and the pictures wait for it.
        let speaks = speaker.open();
        clock.ready();
        if !speaks {
            tracing::warn!("a video plays without its sound: there is no speaker");
            return Ran::Nothing;
        }
        let rate = sound.codec.rate();
        let end_of = |index: usize| {
            let next = packets.get(index.saturating_add(1)).map(|piece: &Piece| piece.at);
            next.unwrap_or(self.clip.length).saturating_sub(self.from)
        };
        if !clock.wait_until(Duration::ZERO, self.stopped) {
            return Ran::Stopped;
        }
        let mut heard = Ran::Nothing;
        let mut told = Duration::ZERO;
        for index in first..packets.len() {
            let samples = self
                .clip
                .sound(index)
                .and_then(|packet| decoder.next(&packet).ok())
                .filter(|samples| !samples.is_empty());
            if samples.is_some() {
                heard = Ran::ToTheEnd;
            }
            let frame = samples.map_or_else(
                || silence(Duration::from_millis(20)),
                |data| AudioFrame {
                    sample_rate: rate,
                    channels: 2,
                    data,
                    timestamp_us: 0,
                },
            );
            if !speaker.play(frame)
                || !clock.wait_until(end_of(index).saturating_sub(LEAD), self.stopped)
            {
                return Ran::Stopped;
            }
            let now = clock.now();
            if alone && now.saturating_sub(told) >= TELL_EVERY {
                told = now;
                (self.tell)(VoiceProgress::At(now.saturating_add(self.from)));
            }
        }
        let _ = speaker.play(silence(LEAD));
        if clock.wait_until(end_of(packets.len()), self.stopped) {
            heard
        } else {
            Ran::Stopped
        }
    }
}

/// How playing the sound went.
#[derive(Debug, PartialEq, Eq)]
enum Ran {
    ToTheEnd,
    /// It was stopped, or the speaker went away.
    Stopped,
    /// None of it could be decoded, or there is no speaker.
    Nothing,
}

/// How far showing has come.
#[derive(Default)]
struct Progress {
    any: bool,
    told: Duration,
}

/// Why a run of pictures ended.
#[derive(Debug, PartialEq, Eq)]
enum Run {
    Ended,
    Stopped,
    /// It has to start over from this packet.
    GoOnFrom(usize),
}

/// `picture` turned by `turn`.
fn turned(picture: I420Frame, turn: Turn) -> I420Frame {
    if turn == Turn::None {
        return picture;
    }
    let (width, height) = (picture.width(), picture.height());
    let sideways = turn != Turn::Half;
    let (to_width, to_height) = if sideways { (height, width) } else { (width, height) };
    let plane = |data: &[u8], stride: usize, width: u32, height: u32| {
        turned_plane(data, stride, width, height, turn)
    };
    let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
    let made = I420Frame::from_planes(
        to_width,
        to_height,
        &plane(picture.y(), picture.y_stride(), width, height),
        &plane(picture.u(), picture.uv_stride(), half_width, half_height),
        &plane(picture.v(), picture.uv_stride(), half_width, half_height),
        0,
    );
    // Lying on its side is better than not there; the sizes above always fit, though.
    made.unwrap_or(picture)
}

fn turned_plane(data: &[u8], stride: usize, width: u32, height: u32, turn: Turn) -> Vec<u8> {
    let side = |side: u32| usize::try_from(side).unwrap_or(0);
    let (width, height) = (side(width), side(height));
    let mut out = Vec::with_capacity(width.saturating_mul(height));
    if stride == 0 {
        return out;
    }
    let rows: Vec<&[u8]> = data
        .chunks(stride)
        .take(height)
        .map(|row| row.get(..width).unwrap_or(row))
        .collect();
    match turn {
        Turn::None => rows.iter().for_each(|row| out.extend_from_slice(row)),
        Turn::Half => {
            for row in rows.iter().rev() {
                out.extend(row.iter().rev());
            }
        }
        Turn::Quarter => {
            for column in 0..width {
                out.extend(rows.iter().rev().filter_map(|row| row.get(column)));
            }
        }
        Turn::ThreeQuarters => {
            for column in (0..width).rev() {
                out.extend(rows.iter().filter_map(|row| row.get(column)));
            }
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::expect_used)]
mod tests {
    use std::cell::RefCell;

    use photon_decoder::wire::Refusal;
    use photon_platform::video_player::ClipSound;

    use super::*;

    /// Makes a grey picture out of the last byte of each packet, one packet late, and refuses
    /// packets that end with 255.
    #[derive(Default)]
    struct Late(Option<u8>);

    impl Pictures for Late {
        fn next(&mut self, packet: &[u8]) -> Result<Option<I420Frame>, SandboxError> {
            let grey = packet.last().copied();
            if grey == Some(u8::MAX) {
                return Err(SandboxError::Refused(Refusal::Packet));
            }
            let before = std::mem::replace(&mut self.0, grey);
            Ok(before.and_then(|grey| {
                I420Frame::from_planes(2, 2, &[grey; 4], &[128], &[128], 0)
            }))
        }
    }

    /// Gives each packet's last byte back as its sound, and refuses those that end with 255.
    struct Echo;

    impl Sound for Echo {
        fn next(&mut self, packet: &[u8]) -> Result<Vec<f32>, SandboxError> {
            if packet.last() == Some(&u8::MAX) {
                return Err(SandboxError::Refused(Refusal::Packet));
            }
            Ok(packet.last().map(|&last| f32::from(last)).into_iter().collect())
        }
    }

    #[derive(Default)]
    struct Heard {
        first_of_each: Vec<f32>,
        missing: bool,
    }

    impl Speaker for Heard {
        fn open(&mut self) -> bool {
            !self.missing
        }

        fn play(&mut self, frame: AudioFrame) -> bool {
            self.first_of_each.extend(frame.data.first());
            true
        }

        fn wait_until(&mut self, _: Duration) {}
    }

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// Pictures of these greys 20 ms apart, every fourth one a key, and as much sound.
    fn clip(greys: &[u8]) -> VideoClip {
        let file: Vec<u8> = greys.iter().flat_map(|&grey| [1, grey]).collect();
        let pieces: Vec<Piece> = (0..greys.len())
            .map(|index| Piece {
                start: index * 2,
                len: 2,
                at: ms(20) * u32::try_from(index).expect("few"),
                key: index % 4 == 0,
            })
            .collect();
        VideoClip {
            file: Arc::new(file),
            pictures: pieces.clone().into(),
            codec: PictureCodec::H264 {
                parameters: [].into(),
                length_bytes: 1,
            },
            turn: Turn::None,
            sound: Some(ClipSound {
                packets: pieces.into(),
                codec: SoundCodec::Aac {
                    rate_index: 3,
                    channels: 2,
                },
            }),
            unheard: false,
            length: ms(20) * u32::try_from(greys.len()).expect("few"),
        }
    }

    struct Played {
        shown: Vec<u8>,
        heard: Vec<f32>,
        told: Vec<VoiceProgress>,
        took: Duration,
    }

    fn play(clip: &VideoClip, from: u64, mut speaker: Heard, stop_after: Duration) -> Played {
        let told = Mutex::new(Vec::new());
        let shown = RefCell::new(Vec::new());
        let began = Instant::now();
        let playing = Playing {
            clip,
            from: ms(from),
            stopped: &|| began.elapsed() > stop_after,
            tell: &|progress| told.lock().expect("told").push(progress),
        };
        playing.play(&mut Late::default, Echo, &mut speaker, &mut |picture| {
            shown.borrow_mut().extend(picture.y().first());
        });
        Played {
            shown: shown.into_inner(),
            heard: speaker.first_of_each,
            told: told.into_inner().expect("told"),
            took: began.elapsed(),
        }
    }

    const FOR_EVER: Duration = Duration::MAX;

    #[test]
    fn every_picture_is_shown_in_its_time_and_the_sound_is_heard() {
        let greys: Vec<u8> = (1..=20).collect();
        let played = play(&clip(&greys), 0, Heard::default(), FOR_EVER);
        // One may be left out on a busy machine, but never the first, and never the order.
        assert_eq!(played.shown.first(), Some(&1));
        assert!(played.shown.is_sorted() && played.shown.len() > 10, "{:?}", played.shown);
        assert_eq!(played.heard.len(), 21);
        assert!(played.took >= ms(400), "{:?}", played.took);
        assert_eq!(played.told.last(), Some(&VoiceProgress::Ended));
        assert!(matches!(played.told.first(), Some(VoiceProgress::At(at)) if *at >= ms(200)));
    }

    #[test]
    fn it_starts_in_the_middle_with_the_picture_and_sound_of_that_place() {
        let greys: Vec<u8> = (1..=20).collect();
        let played = play(&clip(&greys), 310, Heard::default(), FOR_EVER);
        // At 300 ms comes the sixteenth.
        assert_eq!(played.shown.first(), Some(&16));
        assert!((played.heard.first().expect("sound") - 16.0).abs() < 0.1);
        assert!(played.took < ms(400), "{:?}", played.took);
    }

    #[test]
    fn a_refused_picture_leaves_out_what_hangs_on_it() {
        let greys = [1, 2, 255, 4, 5, 6, 7, 8];
        let played = play(&clip(&greys), 0, Heard::default(), FOR_EVER);
        assert_eq!(played.shown.first(), Some(&1));
        assert!(!played.shown.contains(&4) && played.shown.contains(&8), "{:?}", played.shown);
        assert_eq!(played.told.last(), Some(&VoiceProgress::Ended));
    }

    #[test]
    fn a_video_without_one_good_picture_fails() {
        let played = play(&clip(&[255; 8]), 0, Heard::default(), FOR_EVER);
        assert_eq!(played.told, [VoiceProgress::Failed]);
    }

    #[test]
    fn without_a_speaker_it_plays_in_silence() {
        let speaker = Heard {
            missing: true,
            ..Heard::default()
        };
        let played = play(&clip(&[1, 2, 3, 4]), 0, speaker, FOR_EVER);
        assert!(played.heard.is_empty());
        assert_eq!(played.shown.first(), Some(&1));
        assert_eq!(played.told.last(), Some(&VoiceProgress::Ended));
    }

    /// Makes a grey picture out of each packet at once, but shows none for a 0.
    struct AtOnce;

    impl Pictures for AtOnce {
        fn next(&mut self, packet: &[u8]) -> Result<Option<I420Frame>, SandboxError> {
            let grey = packet.last().copied().filter(|&grey| grey != 0);
            Ok(grey.and_then(|grey| I420Frame::from_planes(2, 2, &[grey; 4], &[128], &[128], 0)))
        }
    }

    #[test]
    fn a_picture_that_is_not_shown_does_not_put_the_others_behind() {
        let mut clip = clip(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
        clip.codec = PictureCodec::Vp8;
        clip.sound = None;
        let shown = RefCell::new(Vec::new());
        let began = Instant::now();
        let playing = Playing {
            clip: &clip,
            from: Duration::ZERO,
            stopped: &|| false,
            tell: &|_| {},
        };
        playing.play(&mut || AtOnce, Echo, &mut Heard::default(), &mut |picture| {
            shown.borrow_mut().push((picture.y().first().copied(), began.elapsed()));
        });
        let shown = shown.into_inner();
        assert_eq!(shown.iter().map(|(grey, _)| *grey).collect::<Vec<_>>(), [Some(1), Some(2)]);
        let last = shown.last().expect("the second").1;
        assert!(last >= ms(200), "{last:?}");
    }

    /// `clip` without its pictures.
    fn song(sounds: &[u8]) -> VideoClip {
        VideoClip {
            pictures: Arc::from([]),
            codec: PictureCodec::None,
            ..clip(sounds)
        }
    }

    #[test]
    fn a_song_is_heard_and_says_how_far_it_is() {
        let played = play(&song(&[9; 20]), 0, Heard::default(), FOR_EVER);
        assert_eq!((played.heard.len(), played.shown.len()), (21, 0));
        assert!(played.took >= ms(400), "{:?}", played.took);
        assert!(matches!(played.told.first(), Some(VoiceProgress::At(at)) if *at >= ms(200)));
        assert_eq!(played.told.last(), Some(&VoiceProgress::Ended));

        let sounds: Vec<u8> = (1..=20).collect();
        let played = play(&song(&sounds), 310, Heard::default(), FOR_EVER);
        assert!((played.heard.first().expect("sound") - 16.0).abs() < 0.1);
        assert_eq!(played.told.last(), Some(&VoiceProgress::Ended));
    }

    #[test]
    fn a_song_nobody_can_hear_fails() {
        let missing = Heard {
            missing: true,
            ..Heard::default()
        };
        let played = play(&song(&[9; 4]), 0, missing, FOR_EVER);
        assert_eq!(played.told, [VoiceProgress::Failed]);
        let played = play(&song(&[255; 4]), 0, Heard::default(), FOR_EVER);
        assert_eq!(played.told, [VoiceProgress::Failed]);
        let played = play(&song(&[9; 250]), 0, Heard::default(), ms(100));
        assert!(played.took < ms(1_500) && played.told.is_empty());
    }

    #[test]
    fn stopping_ends_it_soon_and_nothing_more_is_told() {
        let played = play(&clip(&[7; 250]), 0, Heard::default(), ms(100));
        assert!(played.took < ms(1_500), "{:?}", played.took);
        assert_eq!(played.told, []);
    }

    #[test]
    fn a_still_is_the_first_picture_also_when_the_decoder_holds_it_back() {
        let grey = |greys: &[u8]| {
            let picture = first_picture(&clip(greys), &mut Late::default())?;
            picture.y().first().copied()
        };
        assert_eq!(grey(&[7, 8, 9]), Some(7));
        assert_eq!(grey(&[7]), Some(7), "the only one");
        assert_eq!(grey(&[255, 8]), None);
        assert!(first_picture(&song(&[9; 4]), &mut Late::default()).is_none());
    }

    #[test]
    fn a_picture_is_turned_upright() {
        // 3x2, with an odd width whose colour planes are 2x1.
        let lying = || {
            I420Frame::from_planes(3, 2, &[1, 2, 3, 4, 5, 6], &[7, 8], &[9, 10], 0).expect("fits")
        };
        let seen = |turn| {
            let picture = turned(lying(), turn);
            let size = (picture.width(), picture.height());
            (size, picture.y().to_vec(), picture.u().to_vec())
        };
        assert_eq!(seen(Turn::None), ((3, 2), vec![1, 2, 3, 4, 5, 6], vec![7, 8]));
        assert_eq!(seen(Turn::Quarter), ((2, 3), vec![4, 1, 5, 2, 6, 3], vec![7, 8]));
        assert_eq!(seen(Turn::Half), ((3, 2), vec![6, 5, 4, 3, 2, 1], vec![8, 7]));
        assert_eq!(seen(Turn::ThreeQuarters), ((2, 3), vec![3, 6, 2, 5, 1, 4], vec![8, 7]));
    }
}
