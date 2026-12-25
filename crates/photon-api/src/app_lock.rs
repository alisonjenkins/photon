//! Locking Photon with a PIN (backlog B123).
//!
//! While [`AppLockVm::locked`] the GUI shows nothing of the account, in any window: only a
//! field for the PIN. The lock keeps someone at the unlocked computer from reading along. It
//! does not protect the files on disk, which are encrypted under a key of their own.

use photon_text::tr;
use photon_text::trn;
use std::fmt;

use crate::observable::Observable;
use crate::session::{BoxFuture, Password};

/// The fewest characters a PIN has.
pub const SHORTEST_PIN: usize = 4;

/// Why a PIN was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinProblem {
    Wrong,
    /// Too many were wrong; the next one is read after this many minutes, at least 1.
    TooMany(u32),
    TooShort,
    /// The new PIN and its repeat are not the same.
    NotSame,
    /// The keyring did not give the PIN back.
    NotRead,
    /// The keyring or the settings did not keep the change.
    NotSaved,
}

impl fmt::Display for PinProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wrong => f.write_str(tr!("That PIN is wrong.")),
            Self::TooMany(minutes) => f.write_str(&trn!(
                *minutes,
                tr!("Too many wrong PINs. Wait a minute, then try again."),
                "Too many wrong PINs. Try again in {n} minutes."
            )),
            Self::TooShort => {
                f.write_str(&tr!("Use at least {most} characters.", most = SHORTEST_PIN))
            }
            Self::NotSame => f.write_str(tr!("The two PINs are not the same.")),
            Self::NotRead => f.write_str(
                tr!("Your PIN could not be read from your keyring. Unlock the keyring, then try again."),
            ),
            Self::NotSaved => f.write_str(tr!("The change could not be saved. The log has details.")),
        }
    }
}

/// What the open PIN card changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinChange {
    /// Choose a first PIN.
    Set,
    /// Replace the PIN.
    Replace,
    /// Ask for no PIN any more.
    TurnOff,
}

impl PinChange {
    /// Whether the PIN in use is asked for.
    #[must_use]
    pub const fn needs_current(self) -> bool {
        !matches!(self, Self::Set)
    }

    /// Whether a new PIN and its repeat are asked for.
    #[must_use]
    pub const fn needs_new(self) -> bool {
        !matches!(self, Self::TurnOff)
    }
}

/// The open PIN card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinCard {
    pub change: PinChange,
    pub problem: Option<PinProblem>,
}

/// The lock.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppLockVm {
    /// A PIN is set, so [`AppLockApi::lock_app`] works.
    pub on: bool,
    pub locked: bool,
    /// A PIN is being checked or saved.
    pub busy: bool,
    /// Why the latest try did not unlock.
    pub problem: Option<PinProblem>,
    /// The card that sets, replaces or removes the PIN.
    pub card: Option<PinCard>,
}

/// What the PIN card was filled with. A field that [`PinChange`] does not ask for is not read.
#[derive(Debug)]
pub struct PinEntry {
    pub current: Password,
    pub new: Password,
    pub repeat: Password,
}

/// What the core offers for locking Photon.
pub trait AppLockApi: Sized {
    /// The lock and its card.
    fn app_lock(&self) -> &Observable<AppLockVm>;

    /// Lock now. `false` when no PIN is set.
    fn lock_app(&self) -> bool;

    /// Try `pin`. The GUI must run the future. `None` when Photon is not locked or a PIN is
    /// being checked.
    fn unlock_app(&self, pin: Password) -> Option<BoxFuture<()>>;

    /// Open the card for `change`, if that fits whether a PIN is set.
    fn ask_pin(&self, change: PinChange);

    /// Close the card, changing nothing.
    fn close_pin(&self);

    /// Do what the open card says with `entry`. The GUI must run the future. `None` when no
    /// card is open, the entry was refused at once, or a PIN is being checked.
    fn save_pin(&self, entry: PinEntry) -> Option<BoxFuture<()>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_change_asks_for_what_it_needs() {
        for (change, current, new) in [
            (PinChange::Set, false, true),
            (PinChange::Replace, true, true),
            (PinChange::TurnOff, true, false),
        ] {
            assert_eq!(change.needs_current(), current, "{change:?}");
            assert_eq!(change.needs_new(), new, "{change:?}");
        }
    }

    #[test]
    fn a_wait_is_told_in_minutes() {
        assert!(PinProblem::TooMany(1).to_string().contains("a minute"));
        assert!(PinProblem::TooMany(8).to_string().contains("8 minutes"));
    }
}
