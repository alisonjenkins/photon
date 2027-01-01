//! An output that opens no device and says what it would have played, for measuring calls.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::{
    JitterConfig, NULL_OUTPUT_INSTALLED, PlayoutMessage, StreamSink, TrackQueues, mix_tracks_into,
    shared_output,
};

const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
/// As deep as it takes that a sender never counts a drop.
const QUEUE: usize = 1024;
/// How many samples of each channel the output asks for at a time: `PipeWire`'s default.
const PERIOD: u32 = 1024;

/// Make [`super::shared_sink`] one that plays nothing and hands `heard` the sound of each track
/// as a device would have played it: buffered and mixed by the same code, at a device's pace.
///
/// `heard` gets the track, when its first sample plays, and interleaved stereo at 48 kHz. Tracks
/// are kept apart, so that a measurement knows who it hears. A track with nothing to play is
/// left out.
///
/// Returns `false`, and changes nothing, if `shared_sink` already started.
#[must_use]
pub fn install_listened_shared_sink(
    mut heard: impl FnMut(&str, Instant, &[f32]) + Send + 'static,
) -> bool {
    let (sender, arrived) = mpsc::sync_channel::<PlayoutMessage>(QUEUE);
    let sink = StreamSink {
        sender,
        sample_rate: RATE,
        channels: CHANNELS,
        player_id: 0,
        dropped_frames: Arc::new(AtomicU64::new(0)),
    };
    if !shared_output().install(sink) {
        return false;
    }
    NULL_OUTPUT_INSTALLED.store(true, Ordering::Release);
    let playing = std::thread::Builder::new()
        .name("audio-listened-output".to_owned())
        .spawn(move || play(&arrived, &mut heard));
    if let Err(error) = playing {
        tracing::error!(%error, "could not start the listened audio output");
        return false;
    }
    true
}

fn play(arrived: &mpsc::Receiver<PlayoutMessage>, heard: &mut impl FnMut(&str, Instant, &[f32])) {
    let jitter = JitterConfig::for_stream(RATE, CHANNELS);
    let period = Duration::from_secs(u64::from(PERIOD))
        .checked_div(RATE)
        .unwrap_or_default();
    let samples = usize::try_from(PERIOD)
        .unwrap_or_default()
        .saturating_mul(usize::from(CHANNELS));
    let mut output = vec![0.0; samples];
    // Each track in a mix of its own.
    let mut mixes: HashMap<String, TrackQueues> = HashMap::new();
    let mut due = Instant::now();
    loop {
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        loop {
            match arrived.try_recv() {
                Ok((track_id, frame, underruns)) => {
                    let mix = mixes.entry(track_id.clone()).or_default();
                    let track = mix.entry(track_id).or_default();
                    if let Some(counter) = underruns {
                        track.observe_underruns(counter);
                    }
                    track.push(frame.data, &jitter);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        for (track_id, mix) in &mut mixes {
            if !mix.is_empty() {
                mix_tracks_into(&mut output, mix, &jitter);
                heard(track_id, due, &output);
            }
        }
        let Some(next) = due.checked_add(period) else {
            return;
        };
        due = next;
    }
}
