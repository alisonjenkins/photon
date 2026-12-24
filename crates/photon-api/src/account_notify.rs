//! Which messages notify in rooms with no choice of their own, and the words that always do.
//!
//! These are push rules on the homeserver, so every client of the account follows them. The
//! user sees and edits them on the notifications page of the settings
//! ([`crate::settings::SettingsApi`]).

use crate::room_notify::NotifyMode;
use crate::session::{BoxFuture, Session, SignedIn};

/// The account's notification rules.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct AccountNotify {
    /// In rooms of two people; `None` when encrypted and other rooms differ.
    pub direct: Option<NotifyMode>,
    /// In larger rooms; `None` when encrypted and other rooms differ.
    pub groups: Option<NotifyMode>,
    /// Whether a message to everyone in a room (`@room`) counts as a mention; `None` when the
    /// homeserver has no rule for it.
    pub everyone: Option<bool>,
    /// The words that notify wherever mentions do.
    pub keywords: Vec<String>,
}

/// Keywords can be private, so only their number shows.
impl std::fmt::Debug for AccountNotify {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountNotify")
            .field("direct", &self.direct)
            .field("groups", &self.groups)
            .field("everyone", &self.everyone)
            .field("keywords", &self.keywords.len())
            .finish()
    }
}

/// One change to [`AccountNotify`].
#[derive(Clone, PartialEq, Eq)]
pub enum NotifyChange {
    Direct(NotifyMode),
    Groups(NotifyMode),
    Everyone(bool),
    AddKeyword(String),
    RemoveKeyword(String),
}

impl std::fmt::Debug for NotifyChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Direct(mode) => f.debug_tuple("Direct").field(mode).finish(),
            Self::Groups(mode) => f.debug_tuple("Groups").field(mode).finish(),
            Self::Everyone(on) => f.debug_tuple("Everyone").field(on).finish(),
            Self::AddKeyword(_) => f.write_str("AddKeyword"),
            Self::RemoveKeyword(_) => f.write_str("RemoveKeyword"),
        }
    }
}

impl AccountNotify {
    /// Make `change` here.
    pub fn apply(&mut self, change: &NotifyChange) {
        match change {
            NotifyChange::Direct(mode) => self.direct = Some(*mode),
            NotifyChange::Groups(mode) => self.groups = Some(*mode),
            NotifyChange::Everyone(on) => self.everyone = Some(*on),
            NotifyChange::AddKeyword(word) if self.keywords.contains(word) => {}
            NotifyChange::AddKeyword(word) => self.keywords.push(word.clone()),
            NotifyChange::RemoveKeyword(word) => self.keywords.retain(|kept| kept != word),
        }
    }
}

/// Keeping the account's notification rules on the settings screen, and saving edits to them.
pub trait AccountNotifyApi: Sized {
    /// Call it on each wake while signed in. It returns the work to run: reading the rules,
    /// saving what the user changed on the settings page, and following changes other clients
    /// make. The future ends at sign-out. `None` while one runs or there is nothing to do.
    fn poll_account_notify(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;
}
