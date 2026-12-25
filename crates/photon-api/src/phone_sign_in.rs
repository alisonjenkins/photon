//! Signing this window in with a QR code that a phone scans (parity row A6).
//!
//! [`PhoneSignInApi::sign_in_with_phone`] shows the code. The phone, which has the account,
//! scans it and shows two digits, which the user types here. The phone then asks to allow the
//! sign-in and sends the account's keys, so this session starts out verified.
//! [`crate::session::SessionApi::cancel_sign_in`] gives it up.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::media::Picture;
use crate::observable::Observable;
use crate::session::{BoxFuture, Session, SignInFailed, SignedIn, SignedOut};

/// Why a phone did not sign this window in. The `Display` text is what the user reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhoneSignInFailure {
    /// The homeserver does not sign devices in this way.
    NotOffered,
    /// The digits were not those the phone showed.
    WrongDigits,
    /// It took too long.
    Expired,
    /// The phone gave up, or the user did not allow this device there.
    Refused,
}

impl fmt::Display for PhoneSignInFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotOffered => tr!("Your server does not sign devices in with a QR code."),
            Self::WrongDigits => {
                tr!("Those are not the digits your phone showed, so nobody was signed in. Try again with a new code.")
            }
            Self::Expired => tr!("The code ran out. Try again with a new one."),
            Self::Refused => tr!("Your phone gave up, or the sign-in was not allowed there."),
        })
    }
}

/// How far the sign-in has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneSignInVm {
    /// The homeserver is being asked for a code.
    Starting,
    /// The code to scan, one pixel for each of its squares, with its white border. Draw it
    /// larger without smoothing it.
    Scan(Picture),
    /// The phone shows two digits: [`PhoneSignInApi::send_phone_digits`].
    Digits,
    /// The digits are being checked.
    Checking,
    /// The user allows this window on the phone, whose page may show `code` to compare.
    Allow { code: Arc<str> },
    /// Signed in; the phone sends the account's keys.
    TakingKeys,
}

/// Signing in with the help of a phone.
pub trait PhoneSignInApi: Sized {
    /// Where the sign-in stands; `None` while there is none.
    fn phone_sign_in(&self) -> &Observable<Option<PhoneSignInVm>>;

    /// Show a code of `homeserver` for a phone to scan, and wait until that signed this window
    /// in or failed. The GUI runs the future.
    fn sign_in_with_phone(
        &self,
        session: Session<SignedOut>,
        homeserver: String,
    ) -> BoxFuture<Result<Session<SignedIn>, SignInFailed>>;

    /// Send the digits the phone shows. `false` when `typed` is not two digits, or none are
    /// asked for.
    fn send_phone_digits(&self, typed: &str) -> bool;
}
