//! Resetting the account's identity (parity row A3), for someone who lost their recovery key
//! and every other session.
//!
//! [`IdentityResetApi::ask_identity_reset`] opens a card that says what is lost. Each yes then
//! goes one step further: the homeserver may want the account's password, or have the reset
//! approved on a web page of its own. It ends with a new recovery key, shown once.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::encryption::RecoveryKey;
use crate::observable::Observable;
use crate::session::{BoxFuture, Password, Session, SignedIn};

/// What the card asks for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ResetAsk {
    /// Whether to do it, knowing what is lost.
    #[default]
    Sure,
    /// The account's password.
    Password,
    /// To approve it on the homeserver's web page. The core waits for that.
    Approve,
    /// Nothing more: the identity is new, and the notice says what is left to do.
    Nothing,
}

/// Something the card has to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResetNotice {
    WrongPassword,
    /// The web page did not say yes in time.
    NotApproved,
    /// The homeserver wants a proof of identity Photon cannot give.
    NotOffered,
    Failed,
    /// The identity is new, but there is no new recovery key yet.
    NoNewKey,
}

impl fmt::Display for ResetNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::WrongPassword => tr!("That password is wrong."),
            Self::NotApproved => tr!("The reset was not approved in time. Nothing was changed."),
            Self::NotOffered => {
                tr!("Your server does not let Photon reset your identity. Nothing was changed.")
            }
            Self::Failed => tr!("Your identity could not be reset. The log has details."),
            Self::NoNewKey => {
                tr!("Your identity was reset, but a new recovery key could not be made. Set up the key backup to get one.")
            }
        })
    }
}

/// The open card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdentityResetVm {
    pub ask: ResetAsk,
    /// The homeserver is being asked, or its web page waited for.
    pub busy: bool,
    pub notice: Option<ResetNotice>,
}

impl IdentityResetVm {
    /// Whether the user can still back out with nothing changed.
    #[must_use]
    pub const fn can_cancel(&self) -> bool {
        !self.busy || matches!(self.ask, ResetAsk::Approve)
    }
}

/// What a GUI has to do after a yes.
#[derive(Debug)]
pub enum ResetAnswer {
    /// Show the card as it is now.
    Shown,
    /// Open this web page, then say yes again: that waits for the user to approve it there.
    Approve(Arc<str>),
    /// Show this new recovery key, the only copy. The card has closed.
    NewKey(RecoveryKey),
}

/// What the core offers for resetting the account's identity.
pub trait IdentityResetApi: Sized {
    /// The open card; `None` while it is closed.
    fn identity_reset(&self) -> &Observable<Option<IdentityResetVm>>;

    /// Open the card. Nothing is asked of the homeserver yet.
    fn ask_identity_reset(&self);

    /// The user said yes to what the card asks. `None` when the card is closed or busy, or a
    /// password is wanted and missing.
    fn confirm_identity_reset(
        &self,
        session: &Session<SignedIn>,
        password: Option<Password>,
    ) -> Option<BoxFuture<ResetAnswer>>;

    /// Close the card, and give up on a web page that is waited for. Does nothing while
    /// [`IdentityResetVm::can_cancel`] says no. The GUI must run the future.
    fn cancel_identity_reset(&self) -> BoxFuture<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_reset_the_homeserver_is_doing_cannot_be_cancelled() {
        let card = |ask, busy| IdentityResetVm {
            ask,
            busy,
            notice: None,
        };
        assert!(card(ResetAsk::Sure, false).can_cancel());
        assert!(!card(ResetAsk::Sure, true).can_cancel());
        assert!(!card(ResetAsk::Password, true).can_cancel());
        assert!(card(ResetAsk::Approve, true).can_cancel());
    }
}
