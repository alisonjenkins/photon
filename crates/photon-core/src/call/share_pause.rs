//! Pausing the local screen share: the tracks stay up and nothing new goes out on them.
//!
//! The call's sources write to a [`GatedWriter`], which tells them while the share is paused
//! and drops the share's audio itself. The sources stop their own video, as only they know
//! what the far end saw last: the encoder sends the last picture again when someone new asks
//! for one, and a stream passed through starts again at a keyframe.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use photon_platform::call_media::{MediaWriter, SentSize, TrackKind, WriteError};
use photon_platform::codec::VideoCodec;
use photon_types::PlaintextMedia;

use crate::share_clip::Clips;

/// Whether the share is paused, and the writer of the current transport that says so.
#[derive(Default)]
pub struct SharePause {
    paused: Arc<AtomicBool>,
    /// Whether less than the whole share is to go out.
    cut: AtomicBool,
    /// Keeps what goes out of the share, for the user to save the last of it.
    clips: Option<Arc<Clips>>,
    /// Kept so that the same transport is always given out as the same writer.
    gate: Mutex<Option<Arc<GatedWriter>>>,
}

impl SharePause {
    /// Have `clips` keep what goes out, from the next writer on.
    pub fn keep_for(&mut self, clips: Arc<Clips>) {
        self.clips = Some(clips);
    }

    pub fn set(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    pub fn set_cut(&self, cut: bool) {
        self.cut.store(cut, Ordering::Release);
    }

    /// Whether a transport that sends the source as it is must send nothing of it.
    pub fn holds_source(&self) -> bool {
        self.paused.load(Ordering::Acquire) || self.cut.load(Ordering::Acquire)
    }

    /// `writer`, with the share's tracks held back while it is paused.
    pub fn gate(&self, writer: Arc<dyn MediaWriter>) -> Arc<dyn MediaWriter> {
        let mut kept = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        let same = kept
            .as_ref()
            .filter(|gate| std::ptr::addr_eq(Arc::as_ptr(&gate.inner), Arc::as_ptr(&writer)));
        if let Some(gate) = same {
            return Arc::<GatedWriter>::clone(gate);
        }
        let gate = Arc::new(GatedWriter {
            inner: writer,
            paused: Arc::clone(&self.paused),
            clips: self.clips.clone(),
        });
        *kept = Some(Arc::clone(&gate));
        drop(kept);
        gate
    }

    /// Let go of the transport's writer: the session ended.
    pub fn forget_writer(&self) {
        self.gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }
}

struct GatedWriter {
    inner: Arc<dyn MediaWriter>,
    paused: Arc<AtomicBool>,
    clips: Option<Arc<Clips>>,
}

impl MediaWriter for GatedWriter {
    fn write(&self, track: TrackKind, media: PlaintextMedia) -> Result<(), WriteError> {
        if track == TrackKind::ScreenAudio && self.paused(track) {
            return Ok(());
        }
        if let Some(clips) = &self.clips
            && matches!(track, TrackKind::Screen | TrackKind::ScreenAudio)
        {
            clips.sent(track, self.inner.video_codec(track), media.as_bytes());
        }
        self.inner.write(track, media)
    }

    fn left_out(&self, track: TrackKind, frames: u32) {
        self.inner.left_out(track, frames);
    }

    fn paused(&self, track: TrackKind) -> bool {
        matches!(track, TrackKind::Screen | TrackKind::ScreenAudio)
            && self.paused.load(Ordering::Acquire)
    }

    fn take_keyframe_request(&self, track: TrackKind) -> bool {
        self.inner.take_keyframe_request(track)
    }

    fn wants(&self, track: TrackKind, size: SentSize) -> bool {
        self.inner.wants(track, size)
    }

    fn write_smaller(
        &self,
        track: TrackKind,
        size: SentSize,
        media: PlaintextMedia,
    ) -> Result<(), WriteError> {
        self.inner.write_smaller(track, size, media)
    }

    fn take_smaller_keyframe_request(&self, track: TrackKind, size: SentSize) -> bool {
        self.inner.take_smaller_keyframe_request(track, size)
    }

    fn video_ready(&self, track: TrackKind) -> bool {
        self.inner.video_ready(track)
    }

    fn announce_video_size(&self, track: TrackKind, width: u32, height: u32) {
        if let Some(clips) = self.clips.as_ref().filter(|_| track == TrackKind::Screen) {
            clips.size(width, height);
        }
        self.inner.announce_video_size(track, width, height);
    }

    fn upload_kbps(&self) -> Option<u32> {
        self.inner.upload_kbps()
    }

    fn wish_upload(&self, video_kbps: u32) {
        self.inner.wish_upload(video_kbps);
    }

    fn video_codec(&self, track: TrackKind) -> VideoCodec {
        self.inner.video_codec(track)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<(TrackKind, usize)>>);

    impl MediaWriter for Recorder {
        fn write(&self, track: TrackKind, media: PlaintextMedia) -> Result<(), WriteError> {
            let mut written = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            written.push((track, media.len()));
            drop(written);
            Ok(())
        }
    }

    #[test]
    fn a_paused_shares_audio_is_dropped_and_the_microphone_goes_on() {
        let recorder = Arc::new(Recorder::default());
        let pause = SharePause::default();
        let writer = pause.gate(Arc::<Recorder>::clone(&recorder));
        let send = |track, len: usize| writer.write(track, PlaintextMedia::from_encoder(vec![1; len]));

        pause.set(true);
        assert_eq!(send(TrackKind::ScreenAudio, 5), Ok(()));
        assert_eq!(send(TrackKind::Microphone, 6), Ok(()));
        pause.set(false);
        assert_eq!(send(TrackKind::ScreenAudio, 7), Ok(()));

        let written = recorder.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert_eq!(
            written,
            [(TrackKind::Microphone, 6), (TrackKind::ScreenAudio, 7)]
        );
    }

    #[test]
    fn a_new_transport_gets_a_writer_of_its_own_that_is_paused_too() {
        let pause = SharePause::default();
        pause.set(true);
        let first = pause.gate(Arc::new(Recorder::default()));
        let second = pause.gate(Arc::new(Recorder::default()));
        assert!(!Arc::ptr_eq(&first, &second));
        assert!(second.paused(TrackKind::Screen));
    }

    #[test]
    fn an_ended_sessions_transport_is_let_go() {
        let recorder: Arc<dyn MediaWriter> = Arc::new(Recorder::default());
        let pause = SharePause::default();
        drop(pause.gate(Arc::clone(&recorder)));
        assert_eq!(Arc::strong_count(&recorder), 2);
        pause.forget_writer();
        assert_eq!(Arc::strong_count(&recorder), 1);
    }
}
