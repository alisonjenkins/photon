//! H.264 on the graphics card when that works, and in software when it does not. Both in
//! confined children: this chooses between the two, never around them.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use photon_platform::DecoderStats;

use crate::host::{CrashCause, DecoderHost, Output, SandboxError, TrackDecoder};
use crate::link::{ChildEnd, DecoderSandbox};
use crate::wire::{MediaKind, Refusal, TrackCodec};

/// Crashes after which the card is left alone until Photon starts again.
const STRIKES: u32 = 3;

/// The child that decodes on the card. Clones share it.
#[derive(Clone)]
pub struct Card {
    host: DecoderHost,
    strikes: Arc<AtomicU32>,
}

impl Card {
    pub fn new(sandbox: Arc<dyn DecoderSandbox>) -> Self {
        Self {
            host: DecoderHost::new(sandbox, MediaKind::VideoOnCard),
            strikes: Arc::default(),
        }
    }

    fn is_off(&self) -> bool {
        self.strikes.load(Relaxed) >= STRIKES
    }

    /// Hold `error` against the card, if it was the card's or the driver's doing.
    fn note(&self, error: &SandboxError) {
        let strikes = match error {
            // There is no card this knows, or its driver asks for more than it is allowed.
            // Neither gets better by trying again.
            SandboxError::Spawn(_)
            | SandboxError::Crashed(CrashCause::Ended(
                ChildEnd::ForbiddenCall | ChildEnd::ForbiddenCallTo { .. },
            )) => STRIKES,
            SandboxError::Crashed(_) => 1,
            _ => return,
        };
        let before = self
            .strikes
            .fetch_update(Relaxed, Relaxed, |now| Some(now.saturating_add(strikes)))
            .unwrap_or_default();
        if before < STRIKES && self.is_off() {
            tracing::warn!("H.264 is decoded in software from now on, not on the graphics card");
        }
    }

    pub fn stats(&self) -> DecoderStats {
        self.host.stats()
    }
}

/// One H.264 track. It starts on the card and moves to software at most once.
pub struct CardFirst {
    on_card: Option<(Card, TrackDecoder)>,
    /// Remembers crashes by stream; the card's side of a stream ends with its first one.
    in_software: TrackDecoder,
}

impl CardFirst {
    pub fn new(card: &Card, software: &DecoderHost, stream: Option<&str>) -> Self {
        let on_card = (!card.is_off()).then(|| (card.clone(), card.host.track(TrackCodec::H264)));
        Self {
            on_card,
            in_software: software.track_of(TrackCodec::H264, stream),
        }
    }

    pub const fn in_software(&self) -> &TrackDecoder {
        &self.in_software
    }

    /// As [`TrackDecoder::decode_for_gpu`] with `on_gpu`, else as [`TrackDecoder::decode`].
    pub fn decode(&mut self, packet: &[u8], on_gpu: bool) -> Result<Output, SandboxError> {
        let Some((card, track)) = &mut self.on_card else {
            return self.in_software.decode(packet);
        };
        let decoded = if on_gpu {
            track.decode_for_gpu(packet)
        } else {
            track.decode(packet)
        };
        let error = match decoded {
            Ok(output) => return Ok(output),
            Err(error) => error,
        };
        card.note(&error);
        let gone = matches!(
            error,
            SandboxError::Spawn(_)
                | SandboxError::Crashed(_)
                | SandboxError::Refused(Refusal::Start)
        );
        // The card may refuse a packet only because it missed the ones before. A picture that
        // needs no others is one it cannot decode.
        let whole = starts_over(packet);
        if !gone && !whole {
            return Err(error);
        }
        self.on_card = None;
        if whole {
            self.in_software.decode(packet)
        } else {
            // The caller asks for a keyframe, and that one goes to software.
            Err(error)
        }
    }
}

/// Whether an Annex B packet has a picture that needs no earlier one (an IDR slice).
fn starts_over(packet: &[u8]) -> bool {
    const IDR: u8 = 5;
    packet
        .windows(4)
        .any(|bytes| matches!(bytes, [0, 0, 1, header] if header & 0x1f == IDR))
}
