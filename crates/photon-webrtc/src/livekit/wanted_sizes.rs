//! Which of the sizes the camera is sent in somebody receives, as the SFU says.

use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU8;
use std::sync::atomic::Ordering;

use livekit_protocol::SubscribedQualityUpdate;
use livekit_protocol::VideoQuality;
use photon_platform::call_media::SentSize;

/// Read by the encoder's thread for every picture and written by the signalling loop.
///
/// A smaller size is encoded only once the SFU says that somebody receives it, and the full one
/// until the SFU says that nobody does.
///
/// The SFU asks for every size up to the largest that is received, to have a smaller one ready
/// for a receiver whose connection gets worse. With a single receiver that is a quarter more work
/// for pictures that nobody sees, so then only the largest is sent.
#[derive(Debug)]
pub struct WantedSizes {
    received: AtomicU8,
    several_receivers: AtomicBool,
}

impl Default for WantedSizes {
    fn default() -> Self {
        Self {
            received: AtomicU8::new(bit(SentSize::Full)),
            several_receivers: AtomicBool::new(false),
        }
    }
}

const fn bit(size: SentSize) -> u8 {
    match size {
        SentSize::Full => 1,
        SentSize::Half => 2,
        SentSize::Quarter => 4,
    }
}

/// The largest size of `sizes` alone.
const fn largest(sizes: u8) -> u8 {
    sizes & sizes.wrapping_neg()
}

/// The name the SFU gives a size.
pub const fn quality_of(size: SentSize) -> VideoQuality {
    match size {
        SentSize::Full => VideoQuality::High,
        SentSize::Half => VideoQuality::Medium,
        SentSize::Quarter => VideoQuality::Low,
    }
}

impl WantedSizes {
    /// Whether somebody receives `size`, or may.
    #[must_use]
    pub fn wants(&self, size: SentSize) -> bool {
        let received = self.received.load(Ordering::Relaxed);
        let of_use = if self.several_receivers.load(Ordering::Relaxed) {
            received
        } else {
            largest(received)
        };
        of_use & bit(size) != 0
    }

    /// How many others are in the room, who may each receive the camera in another size.
    pub(crate) fn others_present(&self, others: usize) {
        self.several_receivers.store(others > 1, Ordering::Relaxed);
    }

    /// A new track starts out as one nobody was said to receive yet.
    pub(crate) fn start_over(&self) {
        self.received.store(bit(SentSize::Full), Ordering::Relaxed);
    }

    /// Takes in what the SFU says its subscribers receive.
    pub(crate) fn update(&self, update: &SubscribedQualityUpdate) {
        let enabled = |size: SentSize| {
            let quality = i32::from(quality_of(size));
            update
                .subscribed_codecs
                .iter()
                .flat_map(|codec| &codec.qualities)
                .any(|wanted| wanted.enabled && wanted.quality == quality)
        };
        // An SFU from before codecs were told apart says it in a field of its own; without
        // either there is nothing to go by.
        if update.subscribed_codecs.is_empty() {
            return;
        }
        let bits = SentSize::ALL
            .into_iter()
            .filter(|size| enabled(*size))
            .fold(0, |bits, size| bits | bit(size));
        let before = self.received.swap(bits, Ordering::Relaxed);
        if before != bits {
            tracing::info!(
                full = self.wants(SentSize::Full),
                half = self.wants(SentSize::Half),
                quarter = self.wants(SentSize::Quarter),
                "the sizes of the camera that somebody receives changed"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use livekit_protocol::SubscribedCodec;
    use livekit_protocol::SubscribedQuality;

    use super::*;

    fn received(sizes: &[SentSize]) -> SubscribedQualityUpdate {
        let qualities = SentSize::ALL
            .into_iter()
            .map(|size| SubscribedQuality {
                quality: quality_of(size).into(),
                enabled: sizes.contains(&size),
            })
            .collect();
        SubscribedQualityUpdate {
            subscribed_codecs: vec![SubscribedCodec {
                codec: "vp8".to_owned(),
                qualities,
            }],
            ..Default::default()
        }
    }

    fn wanted(sizes: &WantedSizes) -> Vec<SentSize> {
        SentSize::ALL
            .into_iter()
            .filter(|size| sizes.wants(*size))
            .collect()
    }

    #[test]
    fn only_the_full_size_is_sent_until_the_sfu_says_who_receives_what() {
        let sizes = WantedSizes::default();
        sizes.others_present(2);
        assert_eq!(wanted(&sizes), [SentSize::Full]);

        sizes.update(&received(&SentSize::SMALLER));
        assert_eq!(wanted(&sizes), SentSize::SMALLER);
        sizes.update(&received(&[]));
        assert_eq!(wanted(&sizes), []);

        sizes.start_over();
        assert_eq!(wanted(&sizes), [SentSize::Full]);
    }

    #[test]
    fn a_single_receiver_is_sent_the_largest_size_it_receives_alone() {
        let sizes = WantedSizes::default();
        sizes.others_present(1);
        sizes.update(&received(&SentSize::ALL));
        assert_eq!(wanted(&sizes), [SentSize::Full]);
        sizes.update(&received(&SentSize::SMALLER));
        assert_eq!(wanted(&sizes), [SentSize::Half]);

        sizes.others_present(2);
        assert_eq!(wanted(&sizes), SentSize::SMALLER);
        sizes.others_present(1);
        assert_eq!(wanted(&sizes), [SentSize::Half]);
        sizes.update(&received(&[]));
        assert_eq!(wanted(&sizes), []);
    }

    #[test]
    fn an_update_that_names_no_codec_changes_nothing() {
        let sizes = WantedSizes::default();
        sizes.update(&SubscribedQualityUpdate::default());
        assert_eq!(wanted(&sizes), [SentSize::Full]);
    }
}
