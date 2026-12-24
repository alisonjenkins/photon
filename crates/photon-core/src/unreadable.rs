//! What the timeline says of a message that will not decrypt: why, and what may help.

use photon_api::unreadable::Unlock;
use photon_client::UtdReason;

/// Why the message cannot be read, in the place of its text.
#[must_use]
pub const fn words(reason: UtdReason) -> &'static str {
    match reason {
        UtdReason::MissingKey => "This message can't be read yet: its key has not reached you.",
        UtdReason::SentBeforeJoined => "Sent before you joined, so you can't read it.",
        UtdReason::VerificationViolation => {
            "Not shown: the sender's identity changed after you verified them."
        }
        UtdReason::UnsignedDevice => {
            "Not shown: it came from a session that its owner has not verified."
        }
        UtdReason::UnknownDevice => {
            "Not shown: it came from a session that is unknown or no longer there."
        }
        UtdReason::HistoricalNoBackup => {
            "Sent before you signed in here, and there is no key backup to read it with."
        }
        UtdReason::HistoricalUnverifiedDevice => {
            "Sent before you signed in here. To read it, verify this session or enter your recovery key."
        }
        UtdReason::WithheldUnverifiedDevice => {
            "The sender shares messages with verified sessions only, and this one is not verified."
        }
        UtdReason::WithheldBySender => "The sender's app did not share this message with you.",
        UtdReason::Malformed => "This message is broken and can't be read.",
    }
}

/// What the user can do about it, if anything.
#[must_use]
pub const fn unlock(reason: UtdReason) -> Option<Unlock> {
    match reason {
        UtdReason::MissingKey => Some(Unlock::AskForKey),
        UtdReason::HistoricalUnverifiedDevice | UtdReason::WithheldUnverifiedDevice => {
            Some(Unlock::OpenEncryption)
        }
        UtdReason::SentBeforeJoined
        | UtdReason::VerificationViolation
        | UtdReason::UnsignedDevice
        | UtdReason::UnknownDevice
        | UtdReason::HistoricalNoBackup
        | UtdReason::WithheldBySender
        | UtdReason::Malformed => None,
    }
}
