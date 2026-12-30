//! The last moments of the own screen share, as they were sent.
//!
//! The pictures and the sound are kept encoded, in memory alone. Keeping them costs a copy of
//! what goes out and no encoding of its own.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use photon_platform::codec::VideoCodec;
use photon_platform::video_player::SoundCodec;
use web_time::Instant;

use super::h264;

/// Past this long without a picture the share stopped and started again. A still screen sends
/// its picture again several times a second.
const STOPPED: Duration = Duration::from_secs(10);
/// The most memory the moments take, whatever length the user picked.
const MOST_BYTES: usize = 128 * 1024 * 1024;
/// How long one packet of the share's sound lasts.
pub const PACKET: Duration = Duration::from_millis(20);
/// How far a packet may come from its turn before it is taken for one after a silence.
const JITTER: Duration = Duration::from_millis(100);

/// One picture or packet of sound, and when it was sent.
#[derive(Debug, Clone)]
struct Sent {
    at: Instant,
    /// A decoder can start here. Always so for sound.
    key: bool,
    data: Arc<[u8]>,
}

/// How the pictures are packed. All that are kept at one time are packed alike.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Packing {
    Vp8,
    H264(h264::Parameters),
}

/// What is kept.
#[derive(Debug, Default)]
pub struct Moments {
    form: Option<(Packing, (u32, u32))>,
    pictures: VecDeque<Sent>,
    sound: VecDeque<Sent>,
    bytes: usize,
}

/// One picture or packet of sound of a clip, by when it comes in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub at: Duration,
    pub key: bool,
    pub data: Arc<[u8]>,
}

/// What the numbers of a call's pictures mean: the colours of a screen (sRGB), turned as BT.601
/// says, over the range of television (16 to 235).
pub const OF_A_CALL: [u8; 7] = [0, 1, 0, 13, 0, 6, 0];

/// The moments that were kept when the user asked for them.
#[derive(Debug, Clone)]
pub struct Clip {
    pub packing: Packing,
    pub size: (u32, u32),
    /// What the numbers of the pictures mean, as an MP4 file says it: the primaries, the
    /// transfer and the matrix in two bytes each (ITU-T H.273), and whether the range is full.
    pub colours: [u8; 7],
    /// Never empty, and the first is a key picture at the clip's start.
    pub pictures: Vec<Piece>,
    pub sound: Vec<Piece>,
    pub sound_codec: SoundCodec,
    pub length: Duration,
}

impl Moments {
    /// A picture of `size` went out at `at`. What is older than `keep` is let go of, up to a
    /// picture that a decoder can start at.
    pub fn picture(
        &mut self,
        at: Instant,
        codec: VideoCodec,
        size: (u32, u32),
        data: &[u8],
        keep: Duration,
    ) {
        let stopped = self
            .pictures
            .back()
            .is_some_and(|last| at.saturating_duration_since(last.at) > STOPPED);
        let packing = match codec {
            // The lowest bit of a VP8 picture is clear in a key picture alone (RFC 6386, 9.1).
            VideoCodec::Vp8 => data
                .first()
                .is_some_and(|first| first & 1 == 0)
                .then_some(Packing::Vp8),
            VideoCodec::H264 => h264::Parameters::of(data).map(Packing::H264),
            // No call sends these from here.
            VideoCodec::Vp9 | VideoCodec::Av1 => return self.clear(),
        };
        let key = packing.is_some();
        let form = packing.map(|packing| (packing, size));
        let changed = match (&form, &self.form) {
            (Some(new), Some(old)) => new != old,
            (None, Some((_, old))) => *old != size,
            (_, None) => false,
        };
        if stopped || changed {
            self.clear();
        }
        if key {
            self.form = form;
        } else if self.pictures.is_empty() {
            return;
        }
        self.bytes = self.bytes.saturating_add(data.len());
        self.pictures.push_back(Sent {
            at,
            key,
            data: data.into(),
        });
        self.let_go(at, keep);
    }

    /// A packet of the share's sound went out at `at`.
    pub fn sound(&mut self, at: Instant, data: &[u8]) {
        if self.pictures.is_empty() {
            return;
        }
        self.bytes = self.bytes.saturating_add(data.len());
        self.sound.push_back(Sent {
            at,
            key: true,
            data: data.into(),
        });
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    #[cfg(test)]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.pictures.is_empty()
    }

    /// The moments up to `now`, or `None` when there are none.
    #[must_use]
    pub fn clip(&self, now: Instant) -> Option<Clip> {
        let (packing, size) = self.form.clone()?;
        let start = self.pictures.front()?.at;
        let since = |at: Instant| at.saturating_duration_since(start);
        let pictures = self
            .pictures
            .iter()
            .map(|sent| Piece {
                at: since(sent.at),
                key: sent.key,
                data: Arc::clone(&sent.data),
            })
            .collect();
        let mut turn = Duration::ZERO;
        let sound = self
            .sound
            .iter()
            .map(|sent| {
                let came = since(sent.at);
                // Packets are sent a little early and late; they follow one another evenly.
                let at = if came > turn.saturating_add(JITTER) { came } else { turn };
                turn = at.saturating_add(PACKET);
                Piece {
                    at,
                    key: true,
                    data: Arc::clone(&sent.data),
                }
            })
            .collect();
        Some(Clip {
            packing,
            size,
            colours: OF_A_CALL,
            pictures,
            sound,
            sound_codec: SoundCodec::Opus,
            length: since(now),
        })
    }

    /// Drop the pictures before the last key picture that is at least `keep` old, and more
    /// where they take too much memory, with the sound from before the first that stays.
    fn let_go(&mut self, now: Instant, keep: Duration) {
        while let Some(next) = self.next_start()
            && (now.saturating_duration_since(next) >= keep || self.bytes > MOST_BYTES)
        {
            while self.pictures.front().is_some_and(|sent| sent.at < next) {
                let gone = self.pictures.pop_front();
                self.forget(gone.as_ref());
            }
            while self.sound.front().is_some_and(|sent| sent.at < next) {
                let gone = self.sound.pop_front();
                self.forget(gone.as_ref());
            }
        }
    }

    fn forget(&mut self, gone: Option<&Sent>) {
        self.bytes = self
            .bytes
            .saturating_sub(gone.map_or(0, |sent| sent.data.len()));
    }

    /// When the key picture after the first was sent.
    fn next_start(&self) -> Option<Instant> {
        let first = self.pictures.front()?.at;
        self.pictures
            .iter()
            .skip(1)
            .find(|sent| sent.key && sent.at > first)
            .map(|sent| sent.at)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use super::*;

    const KEEP: Duration = Duration::from_secs(30);
    const SIZE: (u32, u32) = (640, 360);
    const KEY: &[u8] = &[0, 1, 2];
    const DELTA: &[u8] = &[1, 1, 2];

    /// A share of `seconds` with ten pictures a second, a key picture every three seconds, and
    /// the sound that goes with them.
    fn shared(moments: &mut Moments, start: Instant, seconds: u32) {
        for tenth in 0..seconds * 10 {
            let at = start + Duration::from_millis(100) * tenth;
            let data = if tenth % 30 == 0 { KEY } else { DELTA };
            moments.picture(at, VideoCodec::Vp8, SIZE, data, KEEP);
            for packet in 0..5 {
                moments.sound(at + PACKET * packet, &[9]);
            }
        }
    }

    #[test]
    fn a_clip_is_the_last_moments_from_a_key_picture() {
        let start = Instant::now();
        let mut moments = Moments::default();
        shared(&mut moments, start, 100);
        let clip = moments.clip(start + Duration::from_secs(100)).unwrap();
        assert!(clip.length >= KEEP, "{:?}", clip.length);
        assert!(clip.length < KEEP + Duration::from_secs(4), "{:?}", clip.length);
        assert_eq!(clip.size, SIZE);
        let first = clip.pictures.first().unwrap();
        assert!(first.key);
        assert_eq!(first.at, Duration::ZERO);
        assert_eq!(clip.sound.first().unwrap().at, Duration::ZERO);
        let next = clip.sound.iter().skip(1);
        let even = clip.sound.iter().zip(next).all(|(one, next)| next.at == one.at + PACKET);
        assert!(even, "the sound is not even");
    }

    #[test]
    fn a_short_share_is_kept_whole() {
        let start = Instant::now();
        let mut moments = Moments::default();
        shared(&mut moments, start, 5);
        let clip = moments.clip(start + Duration::from_secs(5)).unwrap();
        assert_eq!(clip.length, Duration::from_secs(5));
        assert_eq!(clip.pictures.len(), 50);
    }

    #[test]
    fn nothing_is_kept_before_a_key_picture() {
        let mut moments = Moments::default();
        moments.picture(Instant::now(), VideoCodec::Vp8, SIZE, DELTA, KEEP);
        moments.sound(Instant::now(), &[9]);
        assert!(moments.is_empty());
        assert!(moments.clip(Instant::now()).is_none());
    }

    #[test]
    fn a_new_size_or_a_new_share_starts_over() {
        let start = Instant::now();
        let mut moments = Moments::default();
        shared(&mut moments, start, 5);
        let at = start + Duration::from_secs(5);
        moments.picture(at, VideoCodec::Vp8, (320, 180), DELTA, KEEP);
        assert!(moments.is_empty(), "a picture of another size has no start");
        moments.picture(at, VideoCodec::Vp8, (320, 180), KEY, KEEP);
        assert_eq!(moments.clip(at).unwrap().size, (320, 180));

        let later = at + Duration::from_mins(1);
        moments.picture(later, VideoCodec::Vp8, (320, 180), KEY, KEEP);
        assert_eq!(moments.clip(later).unwrap().pictures.len(), 1);
    }

    #[test]
    fn sound_after_a_silence_keeps_its_place() {
        let start = Instant::now();
        let mut moments = Moments::default();
        moments.picture(start, VideoCodec::Vp8, SIZE, KEY, KEEP);
        moments.sound(start, &[9]);
        moments.sound(start + Duration::from_millis(35), &[9]);
        moments.sound(start + Duration::from_secs(2), &[9]);
        let clip = moments.clip(start + Duration::from_secs(3)).unwrap();
        let at: Vec<u128> = clip.sound.iter().map(|piece| piece.at.as_millis()).collect();
        assert_eq!(at, [0, 20, 2_000]);
    }

    #[test]
    fn it_never_takes_more_memory_than_it_may() {
        let start = Instant::now();
        let mut moments = Moments::default();
        let key = vec![0; 40 * 1024 * 1024];
        for second in 0..8 {
            let at = start + Duration::from_secs(second);
            moments.picture(at, VideoCodec::Vp8, SIZE, &key, KEEP);
        }
        assert!(moments.bytes <= MOST_BYTES);
        assert_eq!(moments.pictures.len(), 3);
    }
}
