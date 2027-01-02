//! What each audio track of a connection has done, for the call diagnostics.

use std::sync::Mutex;

use photon_media::audio_events::{AudioCaptureEvents, EventCounter};

use crate::video_pipeline::{LinkHealth, bump_optional};

/// What one outbound audio track has done, cumulative. Counters nothing feeds are `None`,
/// not zero, for the same reason as in the video snapshot.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutboundAudioSnapshot {
    pub frames_captured: Option<u64>,
    pub frames_encoded: Option<u64>,
    pub encrypt_failures: u64,
    pub write_failures: u64,
    /// `microphone` or `screen_audio`.
    pub source: Option<String>,
    /// Capture buffer full, samples lost. `None` until a capture path reports.
    pub capture_overruns: Option<u64>,
    /// Loss and round trip from the SFU's receiver reports.
    pub link: LinkHealth,
}

/// Counters for one outbound audio track, shared between capture, encode, transport and the
/// reporter.
#[derive(Default)]
pub struct OutboundAudioCounters {
    inner: Mutex<OutboundAudioSnapshot>,
    /// The capture pipeline's own counters, once it has been attached. They are read at
    /// snapshot time, so the capture thread never takes a lock to report.
    capture: Mutex<Option<AudioCaptureEvents>>,
}

impl OutboundAudioCounters {
    fn with(&self, f: impl FnOnce(&mut OutboundAudioSnapshot)) {
        if let Ok(mut g) = self.inner.lock() {
            f(&mut g);
        }
    }

    pub fn record_captured(&self) {
        self.with(|s| bump_optional(&mut s.frames_captured));
    }

    pub fn record_encoded(&self) {
        self.with(|s| bump_optional(&mut s.frames_encoded));
    }

    pub fn record_encrypt_failure(&self) {
        self.with(|s| s.encrypt_failures = s.encrypt_failures.saturating_add(1));
    }

    pub fn record_write_failure(&self) {
        self.with(|s| s.write_failures = s.write_failures.saturating_add(1));
    }

    /// The capture buffer was full and samples were lost.
    pub fn record_capture_overrun(&self) {
        self.with(|s| bump_optional(&mut s.capture_overruns));
    }

    /// Report what `events` counts as this track's captured, encoded and overrun totals,
    /// from now on and for everything counted before.
    pub fn attach_capture_events(&self, events: AudioCaptureEvents) {
        if let Ok(mut slot) = self.capture.lock() {
            *slot = Some(events);
        }
    }

    pub fn set_source(&self, source: &str) {
        self.with(|s| s.source = Some(source.to_owned()));
    }

    /// The SFU's latest receiver report for this track.
    pub fn set_link(&self, link: LinkHealth) {
        self.with(|s| s.link = link);
    }

    #[must_use]
    pub fn snapshot(&self) -> OutboundAudioSnapshot {
        let mut snapshot = self.inner.lock().map_or_default(|g| g.clone());
        if let Some(events) = self.capture.lock().ok().and_then(|g| g.clone()) {
            snapshot.frames_captured =
                Some(with_attached(snapshot.frames_captured, &events.captured));
            snapshot.frames_encoded = Some(with_attached(snapshot.frames_encoded, &events.encoded));
            if let Some(overruns) = &events.overruns {
                snapshot.capture_overruns =
                    Some(with_attached(snapshot.capture_overruns, overruns));
            }
        }
        snapshot
    }
}

/// `counted` plus what an attached counter has seen: attaching makes the field reported
/// (possibly 0) even if nothing was counted by hand.
fn with_attached(counted: Option<u64>, attached: &EventCounter) -> u64 {
    counted.unwrap_or(0).saturating_add(attached.total())
}

/// What one inbound audio track has been through, cumulative.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InboundAudioSnapshot {
    pub frames_received: u64,
    pub frames_decoded: u64,
    /// Playback ran dry. `None` until a playback path reports.
    pub playout_underruns: Option<u64>,
    /// Jitter and loss from our own receiver reports for this track.
    pub link: LinkHealth,
}

/// Counters for one inbound audio track (one `mid`).
#[derive(Default)]
pub struct InboundAudioCounters {
    inner: Mutex<InboundAudioSnapshot>,
    /// The playout buffer's own underrun count, once playback has been attached.
    playout_underruns: Mutex<Option<EventCounter>>,
}

impl InboundAudioCounters {
    fn with(&self, f: impl FnOnce(&mut InboundAudioSnapshot)) {
        if let Ok(mut g) = self.inner.lock() {
            f(&mut g);
        }
    }

    pub fn record_received(&self) {
        self.with(|s| s.frames_received = s.frames_received.saturating_add(1));
    }

    pub fn record_decoded(&self) {
        self.with(|s| s.frames_decoded = s.frames_decoded.saturating_add(1));
    }

    /// A frame went to the speaker, and there was a hole in the sound before it or not.
    pub fn record_played(&self, hole: bool) {
        self.with(|s| {
            let holes = s.playout_underruns.unwrap_or(0);
            s.playout_underruns = Some(holes.saturating_add(u64::from(hole)));
        });
    }

    /// Report what `underruns` counts as this track's playout underruns, from now on and
    /// for everything counted before.
    pub fn attach_playout_underruns(&self, underruns: EventCounter) {
        if let Ok(mut slot) = self.playout_underruns.lock() {
            *slot = Some(underruns);
        }
    }

    /// The receive path's latest numbers for this track.
    pub fn set_link(&self, link: LinkHealth) {
        self.with(|s| s.link = link);
    }

    #[must_use]
    pub fn snapshot(&self) -> InboundAudioSnapshot {
        let mut snapshot = self.inner.lock().map_or_default(|g| *g);
        if let Some(underruns) = self.playout_underruns.lock().ok().and_then(|g| g.clone()) {
            snapshot.playout_underruns =
                Some(with_attached(snapshot.playout_underruns, &underruns));
        }
        snapshot
    }
}
