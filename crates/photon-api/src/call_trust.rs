//! Whether the people in the running call are who they say (spec 021 B18): what this account's
//! keys know about each person and the device they joined from.

use photon_text::tr;
use std::sync::Arc;

use crate::session::{BoxFuture, Session, SignedIn};
use crate::{Observable, UserId};

/// What is known about a person and the devices they are in the call with. The worse one is
/// the greater, so the maximum over a person's devices speaks for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CallTrust {
    /// This account verified the person, and they verified the device.
    Verified,
    /// They verified the device, but this account never verified them. The usual case.
    Unverified,
    /// The keys of the device have not been seen, so nothing can be said.
    UnknownDevice,
    /// The person never verified the device they joined from.
    UnsignedDevice,
    /// This account verified the person, and their identity is another one now.
    IdentityChanged,
}

impl CallTrust {
    /// The words for it on the person's card.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Verified => tr!("Verified"),
            Self::Unverified => tr!("You have not verified them"),
            Self::UnknownDevice => tr!("Their device could not be checked"),
            Self::UnsignedDevice => tr!("They have not verified this device"),
            Self::IdentityChanged => tr!("Their identity changed since you verified them"),
        }
    }

    /// The badge on the person's tile. Only what needs a look gets one.
    #[must_use]
    pub fn badge(self) -> Option<&'static str> {
        match self {
            Self::Verified | Self::Unverified | Self::UnknownDevice => None,
            Self::UnsignedDevice => Some(tr!("Unverified device")),
            Self::IdentityChanged => Some(tr!("Identity changed")),
        }
    }

    /// Verifying the person would settle it. An unsigned device is its owner's to verify.
    #[must_use]
    pub const fn can_verify(self) -> bool {
        matches!(self, Self::Unverified | Self::IdentityChanged)
    }
}

/// What is known about each other person in the running call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallTrustVm {
    /// One entry for each person; whoever is missing has not been looked up yet.
    pub people: Arc<[(UserId, CallTrust)]>,
}

impl CallTrustVm {
    /// What is known about `user`; `None` until it was looked up.
    #[must_use]
    pub fn of(&self, user: &UserId) -> Option<CallTrust> {
        self.people
            .iter()
            .find(|(person, _)| person == user)
            .map(|(_, trust)| *trust)
    }
}

/// What the core offers about who is in a call.
pub trait CallTrustApi: Sized {
    fn call_trust(&self) -> &Observable<CallTrustVm>;

    /// Follow who is in the call and what is known about them. Never blocks.
    ///
    /// Returns a future when someone is to be looked up, which the GUI runs to its end.
    fn poll_call_trust(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worst_device_speaks_for_a_person() {
        use CallTrust::{IdentityChanged, UnknownDevice, UnsignedDevice, Unverified, Verified};
        let worst = [Verified, UnsignedDevice, Unverified].into_iter().max();
        assert_eq!(worst, Some(UnsignedDevice));
        assert!(IdentityChanged > UnsignedDevice && UnsignedDevice > UnknownDevice);
        assert!(UnknownDevice > Unverified && Unverified > Verified);
    }

    #[test]
    fn only_what_needs_a_look_has_a_badge() {
        assert_eq!(CallTrust::Unverified.badge(), None);
        assert_eq!(CallTrust::UnknownDevice.badge(), None);
        assert!(CallTrust::UnsignedDevice.badge().is_some());
        assert!(CallTrust::IdentityChanged.badge().is_some());
    }

    #[test]
    fn a_person_not_looked_up_has_no_answer() {
        let bob = UserId::new("@bob:example.org");
        let vm = CallTrustVm {
            people: Arc::from([(bob.clone(), CallTrust::Verified)]),
        };
        assert_eq!(vm.of(&bob), Some(CallTrust::Verified));
        assert_eq!(vm.of(&UserId::new("@ana:example.org")), None);
    }
}
