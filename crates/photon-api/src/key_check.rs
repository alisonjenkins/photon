//! Checking that the user still has their recovery key, and asking them to from time to time
//! (parity row A3). A key nobody kept is only missed on the day it is needed.
//!
//! What is typed never enters the view-model.

use photon_text::tr;
use std::fmt;

use crate::encryption::RecoveryKey;
use crate::observable::Observable;
use crate::session::{BoxFuture, Session, SignedIn};

/// How the last check ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCheckResult {
    /// It is the account's recovery key, or its passphrase.
    Right,
    Wrong,
    /// Nothing was typed.
    Missing,
    /// The account has no recovery key.
    NoRecovery,
    /// The homeserver could not be asked, so nobody knows.
    Failed,
}

impl fmt::Display for KeyCheckResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Right => tr!("That is your recovery key. Keep it where it is."),
            Self::Wrong => {
                tr!("That is not your recovery key. If you no longer have it, change it to get a new one.")
            }
            Self::Missing => tr!("Enter your recovery key or passphrase first."),
            Self::NoRecovery => tr!("This account has no recovery key set up yet."),
            Self::Failed => tr!("The key could not be checked. The log has details."),
        })
    }
}

/// What the core publishes about checking the recovery key. Holds no key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyCheckVm {
    pub busy: bool,
    pub result: Option<KeyCheckResult>,
    /// It is time to ask whether the user still has the key.
    pub due: bool,
}

/// How long to put the reminder off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PutOff {
    /// Ask again in two weeks.
    Later,
    /// Never ask again on this computer.
    Forever,
}

/// What the core offers for checking the recovery key.
pub trait KeyCheckApi: Sized {
    fn key_check(&self) -> &Observable<KeyCheckVm>;

    /// Ask the homeserver whether `key`, or a passphrase, opens the account's secret storage.
    /// It changes nothing there. `None` when a check runs or nothing was typed, which the
    /// result then says.
    fn check_recovery_key(
        &self,
        session: &Session<SignedIn>,
        key: RecoveryKey,
    ) -> Option<BoxFuture<()>>;

    /// Put the reminder away for as long as `how` says.
    fn put_off_key_check(&self, session: &Session<SignedIn>, how: PutOff);

    /// The user has read the result.
    fn clear_key_check(&self);
}
