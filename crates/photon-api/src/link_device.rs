//! Signing another device in with a QR code this window shows (parity row A6).
//!
//! [`LinkDeviceApi::start_link`] shows the code. The other device scans it and shows two
//! digits, which the user types here; the homeserver's web page then asks to allow the new
//! device, and it gets the account's keys, so it starts out verified.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::media::Picture;
use crate::observable::Observable;
use crate::session::{BoxFuture, Session, SignedIn};

/// Why a device was not linked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkFailure {
    /// The homeserver does not sign devices in this way.
    NotOffered,
    /// This session is not verified, so it has no keys to give.
    NotVerified,
    /// The digits were not those the other device showed.
    WrongDigits,
    /// It took too long.
    Expired,
    /// The other device gave up, or the sign-in was refused.
    Refused,
    Other,
}

impl LinkFailure {
    /// Whether a new code may do better.
    #[must_use]
    pub const fn can_retry(self) -> bool {
        !matches!(self, Self::NotOffered)
    }
}

impl fmt::Display for LinkFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotOffered => {
                tr!("Your server does not sign devices in with a QR code. Sign in on the other device with your account instead.")
            }
            Self::NotVerified => {
                tr!("Verify this session first: only then can it give the other device your keys.")
            }
            Self::WrongDigits => {
                tr!("Those are not the digits the other device showed, so nothing was linked. Try again with a new code.")
            }
            Self::Expired => tr!("The code ran out. Try again with a new one."),
            Self::Refused => tr!("The other device gave up, or was not allowed in."),
            Self::Other => tr!("The device could not be linked. The log has details."),
        })
    }
}

/// How far the open card has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkDeviceVm {
    /// The homeserver is being asked for a code.
    Starting,
    /// The code to scan, one pixel for each of its squares, with its white border. Draw it
    /// larger without smoothing it.
    Scan(Picture),
    /// The other device shows two digits: [`LinkDeviceApi::send_link_digits`].
    Digits,
    /// The digits are being checked.
    Checking,
    /// The user allows the new device on a web page: [`LinkDeviceApi::allow_link`] opens it.
    Allow,
    /// The page is open; the new device waits for the user's answer there.
    Allowing,
    /// The new device is signed in, and is being sent the account's keys.
    SendingKeys,
    Done,
    Failed(LinkFailure),
}

/// What the core offers for linking another device.
pub trait LinkDeviceApi: Sized {
    /// The open card; `None` while it is closed.
    fn link_device(&self) -> &Observable<Option<LinkDeviceVm>>;

    /// Open the card and show a new code, in place of one shown before. The GUI must run the
    /// future: it ends when the device is linked, or is not.
    fn start_link(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Send the digits the other device shows. `false` when `typed` is not two digits, or none
    /// are asked for.
    fn send_link_digits(&self, typed: &str) -> bool;

    /// Go on to the web page that allows the new device: its address, for the GUI to open.
    /// `None` when there is none to open.
    fn allow_link(&self) -> Option<Arc<str>>;

    /// Close the card. A device that is not signed in yet will not be.
    fn close_link(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_that_cannot_do_it_is_not_tried_again() {
        assert!(!LinkFailure::NotOffered.can_retry());
        assert!(LinkFailure::Expired.can_retry());
        assert!(LinkFailure::NotVerified.to_string().contains("Verify"));
    }
}
