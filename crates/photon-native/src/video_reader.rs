//! Decodes whole video files in the confined children that play them (spec 010).

use std::ops::ControlFlow;
use std::time::Duration;

use photon_decoder::SandboxedDecoders;
use photon_media::upright::turned;
use photon_platform::video_player::PictureCodec;
use photon_platform::video_player::VideoClip;
use photon_platform::video_reader::VideoReader;
use photon_types::I420Frame;

use crate::video_player::Pictures;
use crate::video_player::pictures_codec;

/// Reads each video in a child of its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct SandboxedVideoReader;

impl VideoReader for SandboxedVideoReader {
    fn read(
        &self,
        clip: &VideoClip,
        take: &mut dyn FnMut(Duration, I420Frame) -> ControlFlow<()>,
    ) -> bool {
        let decoders = SandboxedDecoders::for_files();
        read_with(clip, &mut decoders.file_pictures(pictures_codec(clip)), take)
    }
}

fn read_with(
    clip: &VideoClip,
    decoder: &mut impl Pictures,
    take: &mut dyn FnMut(Duration, I420Frame) -> ControlFlow<()>,
) -> bool {
    let mut times: Vec<Duration> = clip.pictures.iter().map(|piece| piece.at).collect();
    times.sort_unstable();
    let mut times = times.into_iter();
    // H.264 gives a picture out some packets later, in its order; the others at once.
    let out_of_order = matches!(clip.codec, PictureCodec::H264 { .. });
    let mut any = false;
    for index in 0.. {
        let ended = index >= clip.pictures.len();
        // Empty packets after the last bring out what the decoder held back. The other codecs
        // hold nothing back, and take an empty packet for a damaged one.
        if ended && !out_of_order {
            break;
        }
        let packet = clip.picture(index).unwrap_or_default();
        if !ended && packet.is_empty() {
            tracing::warn!(index, "a picture of a video is damaged");
            return false;
        }
        match decoder.next(&packet) {
            Ok(Some(picture)) => {
                // More pictures than packets: the rest have no time to be shown at.
                let Some(at) = times.next() else { break };
                any = true;
                if take(at, turned(picture, clip.turn)).is_break() {
                    return false;
                }
            }
            Ok(None) if ended => break,
            Ok(None) => {
                if !out_of_order {
                    // One that is never shown, only kept for those after it.
                    times.next();
                }
            }
            Err(error) => {
                tracing::warn!(%error, index, "a video could not be read to its end");
                return false;
            }
        }
    }
    any
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test that panics is a failing test")]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Arc;

    use photon_decoder::host::SandboxError;
    use photon_platform::video_player::Piece;
    use photon_platform::video_player::Turn;

    use super::*;

    /// Gives a picture as wide as the packet's byte says, two packets late.
    #[derive(Default)]
    struct Late(VecDeque<u8>);

    impl Pictures for Late {
        fn next(&mut self, packet: &[u8]) -> Result<Option<I420Frame>, SandboxError> {
            self.0.extend(packet.last());
            let ready = packet.is_empty() || self.0.len() > 2;
            let wide = ready.then(|| self.0.pop_front()).flatten();
            Ok(wide.map(|wide| {
                let width = u32::from(wide);
                let (all, part) = (usize::from(wide) * 2, usize::from(wide) / 2);
                I420Frame::from_planes(width, 2, &vec![0; all], &vec![0; part], &vec![0; part], 0)
                    .expect("a picture")
            }))
        }
    }

    /// Four pictures, the second of which is shown after the third.
    fn clip(turn: Turn) -> VideoClip {
        let piece = |start: usize, ms: u64| Piece {
            start,
            len: 5,
            at: Duration::from_millis(ms),
            key: start == 0,
        };
        let file = [2, 4, 6, 8].map(|wide| [0, 0, 0, 1, wide]).concat();
        VideoClip {
            file: Arc::new(file),
            pictures: Arc::from([piece(0, 0), piece(5, 80), piece(10, 40), piece(15, 120)]),
            codec: PictureCodec::H264 {
                parameters: Arc::from([]),
                length_bytes: 4,
            },
            turn,
            sound: None,
            length: Duration::from_millis(160),
        }
    }

    fn read(turn: Turn, most: usize) -> (bool, Vec<(u128, u32, u32)>) {
        let mut got = Vec::new();
        let whole = read_with(&clip(turn), &mut Late::default(), &mut |at, picture| {
            got.push((at.as_millis(), picture.width(), picture.height()));
            if got.len() == most {
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(())
        });
        (whole, got)
    }

    #[test]
    fn every_picture_comes_in_the_order_it_is_shown() {
        let all = vec![(0, 2, 2), (40, 4, 2), (80, 6, 2), (120, 8, 2)];
        assert_eq!(read(Turn::None, 99), (true, all));
        assert_eq!(read(Turn::Quarter, 99).1.last(), Some(&(120, 2, 8)));
    }

    #[test]
    fn a_decoder_that_holds_nothing_back_gets_no_empty_packet() {
        #[derive(Default)]
        struct Plain(Vec<usize>);
        impl Pictures for Plain {
            fn next(&mut self, packet: &[u8]) -> Result<Option<I420Frame>, SandboxError> {
                self.0.push(packet.len());
                Ok(I420Frame::from_planes(2, 2, &[0; 4], &[0], &[0], 0))
            }
        }
        let clip = VideoClip {
            codec: PictureCodec::Vp9,
            ..clip(Turn::None)
        };
        let mut decoder = Plain::default();
        assert!(read_with(&clip, &mut decoder, &mut |_, _| ControlFlow::Continue(())));
        assert_eq!(decoder.0, [5; 4]);
    }

    #[test]
    fn it_ends_when_told_to() {
        let (whole, got) = read(Turn::None, 2);
        assert!(!whole);
        assert_eq!(got.len(), 2);
    }
}
