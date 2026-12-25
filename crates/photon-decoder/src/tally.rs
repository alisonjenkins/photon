//! Counters of one host's children, readable while a packet is being decoded.

use std::sync::atomic::AtomicU8;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use photon_platform::DecodedMedia;
use photon_platform::DecoderLayers;
use photon_platform::DecoderStats;

use crate::wire::Layers;
use crate::wire::MediaKind;

/// Written under the host's lock and read without it, so that a stuck child does not hold up
/// the diagnostics.
#[derive(Debug, Default)]
pub struct Tally {
    children: AtomicU64,
    crashes: AtomicU64,
    packets: AtomicU64,
    dropped: AtomicU64,
    /// Nanoseconds; 0 before the first round trip.
    round_trip_ns: AtomicU64,
    /// Of the newest child.
    layers: AtomicU8,
}

impl Tally {
    pub fn started(&self, layers: Layers) {
        self.layers.store(layers.bits(), Relaxed);
        self.children.fetch_add(1, Relaxed);
    }

    pub fn crashed(&self) {
        self.crashes.fetch_add(1, Relaxed);
    }

    pub fn packet(&self, decoded: bool) {
        self.packets.fetch_add(1, Relaxed);
        if !decoded {
            self.dropped.fetch_add(1, Relaxed);
        }
    }

    pub fn round_trip(&self, took: Duration) {
        let took = u64::try_from(took.as_nanos()).unwrap_or(u64::MAX).max(1);
        let before = self.round_trip_ns.load(Relaxed);
        let now = if before == 0 {
            took
        } else {
            // One part in 64 of the newest.
            before.saturating_sub(before / 64).saturating_add(took / 64)
        };
        self.round_trip_ns.store(now.max(1), Relaxed);
    }

    pub fn stats(&self, kind: MediaKind) -> DecoderStats {
        let children = self.children.load(Relaxed);
        let round_trip = self.round_trip_ns.load(Relaxed);
        let layers = Layers::from_bits(self.layers.load(Relaxed));
        DecoderStats {
            media: match kind {
                MediaKind::Audio => DecodedMedia::Audio,
                MediaKind::Video => DecodedMedia::Video,
                MediaKind::VideoOnCard => DecodedMedia::VideoOnCard,
            },
            layers: (children > 0).then(|| DecoderLayers {
                syscalls: layers.has(Layers::SYSCALLS),
                limits: layers.has(Layers::LIMITS),
                files: layers.has(Layers::FILES),
                network: layers.has(Layers::NETWORK),
            }),
            children,
            crashes: self.crashes.load(Relaxed),
            packets: self.packets.load(Relaxed),
            dropped: self.dropped.load(Relaxed),
            round_trip_us: (round_trip > 0).then_some(round_trip / 1000),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_round_trip_follows_the_latest_packets() {
        let tally = Tally::default();
        assert_eq!(tally.stats(MediaKind::Video).round_trip_us, None);
        tally.round_trip(Duration::from_millis(1));
        assert_eq!(tally.stats(MediaKind::Video).round_trip_us, Some(1000));
        for _ in 0..1000 {
            tally.round_trip(Duration::from_millis(3));
        }
        let settled = tally.stats(MediaKind::Video).round_trip_us;
        assert!(
            settled.is_some_and(|us| (2990..=3000).contains(&us)),
            "{settled:?}"
        );
    }
}
