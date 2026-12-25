//! The account's sessions: everywhere it is signed in, this app among them (parity row A1).
//!
//! [`SessionsApi::open_sessions`] opens the list and reads it. From it a session is renamed,
//! verified ([`VerifyWith::OneSession`](crate::encryption::VerifyWith::OneSession)) or signed out.
//! Where the homeserver has sessions signed out on its own web page,
//! [`SessionsApi::end_session`] gives that page for the GUI to open.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::DeviceId;
use crate::new_sessions::NewSession;
use crate::observable::Observable;
use crate::session::{BoxFuture, Password, Session, SignedIn};

/// How far a session of the account can be trusted, as this one sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionTrust {
    Verified,
    Unverified,
    /// This session is not verified itself, so it cannot vouch for the others.
    Unknown,
    /// It has no encryption keys, so there is nothing to verify.
    NoKeys,
}

impl SessionTrust {
    /// What the list says.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::Verified => tr!("Verified"),
            Self::Unverified => tr!("Not verified"),
            Self::Unknown => tr!("Verify this session first to check it"),
            Self::NoKeys => tr!("Does not support encryption"),
        }
    }
}

/// One session of the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub device: DeviceId,
    /// Its name, or its id when it has none.
    pub name: Arc<str>,
    /// When and from where the homeserver last heard from it.
    pub last_seen: Option<Arc<str>>,
    pub trust: SessionTrust,
    /// It is the session this app runs in.
    pub current: bool,
}

impl SessionRow {
    /// Whether the user can verify it from here.
    #[must_use]
    pub const fn can_verify(&self) -> bool {
        matches!(self.trust, SessionTrust::Unverified)
    }
}

/// The question whether to sign sessions out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndSession {
    /// Never empty, and never this app's own.
    pub devices: Arc<[DeviceId]>,
    /// The homeserver wants the account's password with the answer.
    pub needs_password: bool,
}

/// Something the open list has to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionsNotice {
    /// The sign-out goes on in the browser.
    OnWebsite,
    ReadFailed,
    RenameFailed,
    SignOutFailed,
    /// The homeserver wants a proof of identity Photon cannot give.
    SignOutNotOffered,
    WrongPassword,
}

impl SessionsNotice {
    /// Whether it says that something went wrong.
    #[must_use]
    pub const fn is_failure(self) -> bool {
        !matches!(self, Self::OnWebsite)
    }
}

impl fmt::Display for SessionsNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::OnWebsite => {
                tr!("Finish signing out in your browser, then press Refresh.")
            }
            Self::ReadFailed => tr!("Your sessions could not be read. The log has details."),
            Self::RenameFailed => tr!("The session could not be renamed. The log has details."),
            Self::SignOutFailed => tr!("Signing out did not work. The log has details."),
            Self::SignOutNotOffered => {
                tr!("Your server does not let Photon sign other sessions out. Use the server's own account page.")
            }
            Self::WrongPassword => tr!("That password is wrong."),
        })
    }
}

/// The open list of sessions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionsVm {
    /// The homeserver is being asked for the list; `rows` holds the last one until then.
    pub reading: bool,
    /// This app's session first, then the one heard from last.
    pub rows: Arc<[SessionRow]>,
    /// The sessions the user is asked about signing out.
    pub ending: Option<EndSession>,
    /// A rename or sign-out runs; another waits for it.
    pub busy: bool,
    pub notice: Option<SessionsNotice>,
}

/// What the core offers for the account's sessions.
pub trait SessionsApi: Sized {
    /// The open list; `None` while it is closed.
    fn sessions(&self) -> &Observable<Option<SessionsVm>>;

    /// Open the list, or read it again when it is open. The GUI must run the future.
    fn open_sessions(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Close the list.
    fn close_sessions(&self);

    /// The sessions that signed in lately and that nobody has said are the user's.
    fn new_sessions(&self) -> &Observable<Arc<[NewSession]>>;

    /// The user said that the new sessions `shown` are theirs.
    fn accept_sessions(&self, session: &Session<SignedIn>, shown: &[DeviceId]);

    /// Call the session `device` `name`. `None` when the name is empty or the one it has, or
    /// the list is busy.
    fn rename_session(
        &self,
        session: &Session<SignedIn>,
        device: &DeviceId,
        name: &str,
    ) -> Option<BoxFuture<()>>;

    /// Ask the user whether to sign the sessions `devices` out. This app's own is left out: it
    /// has its own card, [`SessionApi::ask_sign_out`](crate::session::SessionApi::ask_sign_out).
    fn ask_end_session(&self, devices: &[DeviceId]);

    /// The user said no.
    fn keep_other_session(&self);

    /// The user said yes: sign out the sessions asked about. When the homeserver wants the
    /// account's password, the question comes back with [`EndSession::needs_password`]. The
    /// answer is a web page to open when the homeserver has it done there. `None` when nothing
    /// is asked, a password is wanted and missing, or the list is busy.
    fn end_session(
        &self,
        session: &Session<SignedIn>,
        password: Option<Password>,
    ) -> Option<BoxFuture<Option<Arc<str>>>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unverified_session_can_be_verified() {
        let row = |trust| SessionRow {
            device: DeviceId::new("A"),
            name: Arc::from("Phone"),
            last_seen: None,
            trust,
            current: false,
        };
        assert!(row(SessionTrust::Unverified).can_verify());
        for trust in [
            SessionTrust::Verified,
            SessionTrust::Unknown,
            SessionTrust::NoKeys,
        ] {
            assert!(!row(trust).can_verify(), "{trust:?}");
        }
    }

    #[test]
    fn going_on_in_the_browser_is_no_failure() {
        assert!(!SessionsNotice::OnWebsite.is_failure());
        assert!(SessionsNotice::WrongPassword.is_failure());
        assert!(SessionsNotice::OnWebsite.to_string().contains("Refresh"));
    }
}
