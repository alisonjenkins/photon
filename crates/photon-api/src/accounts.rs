//! Several accounts signed in on this device, one of them in use (backlog row B125).
//!
//! The account in use is the only one that syncs: the others keep their sign-in, their keys and
//! their messages on this device, and get nothing new until they are used again.

use photon_text::tr;

use crate::observable::Observable;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::session::SignedOut;

/// Names an account that is signed in on this device. Two sign-ins to one account differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(u32);

impl AccountId {
    #[must_use]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Which account to use next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountChoice {
    /// One that is signed in on this device.
    Saved(AccountId),
    /// One that is still to sign in.
    New,
}

/// An account that is signed in on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountVm {
    pub id: AccountId,
    /// Its address, or "Account 2" while streamer mode hides who the user is.
    pub name: String,
    pub in_use: bool,
    /// Something came in for it since it was last in use.
    pub has_news: bool,
}

/// Why the account in use stays in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchRefused {
    /// A call would end.
    InCall,
}

impl std::fmt::Display for SwitchRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InCall => f.write_str(tr!("Leave your call before you switch to another account.")),
        }
    }
}

/// The accounts on this device, and the card that lists them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AccountsVm {
    /// The accounts signed in on this device, the oldest sign-in first.
    pub accounts: Vec<AccountVm>,
    /// Whether this build can keep more than one.
    pub can_add: bool,
    /// Whether the card is open.
    pub open: bool,
    /// Why the last switch did not happen.
    pub refused: Option<SwitchRefused>,
}

impl AccountsVm {
    /// The accounts that are not in use.
    pub fn others(&self) -> impl Iterator<Item = &AccountVm> {
        self.accounts.iter().filter(|account| !account.in_use)
    }
}

/// What the core offers for several accounts.
pub trait AccountsApi: Sized {
    fn accounts(&self) -> &Observable<AccountsVm>;

    /// Read again which accounts there are. A GUI calls it once a sign-in, a restore or a
    /// sign-out has ended.
    fn read_accounts(&self);

    /// Open the card.
    fn open_accounts(&self);

    /// Close the card.
    fn close_accounts(&self);

    /// Tell of what is new for the accounts that are not in use, as
    /// [`Event::NotifyOther`](crate::events::Event::NotifyOther), and have them sync for it, or
    /// stop, as the user's settings say. The GUI runs the future it gets, and asks again on
    /// each wake.
    fn poll_other_accounts(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Stop using the signed-in account, which stays signed in, so that `next` can be used: the
    /// GUI then calls [`SessionApi::restore`] with the session it gets back. A new account has
    /// nothing to restore, so the sign-in form shows.
    ///
    /// # Errors
    /// The session as it was, when the switch is refused; [`AccountsVm::refused`] says why.
    ///
    /// [`SessionApi::restore`]: crate::session::SessionApi::restore
    fn leave_account(
        &self,
        session: Session<SignedIn>,
        next: AccountChoice,
    ) -> Result<BoxFuture<Session<SignedOut>>, Session<SignedIn>>;

    /// While nobody is signed in, have [`SessionApi::restore`] bring back `account`. `false`
    /// when it is not signed in on this device.
    ///
    /// [`SessionApi::restore`]: crate::session::SessionApi::restore
    fn choose_account(&self, session: &Session<SignedOut>, account: AccountId) -> bool;
}
