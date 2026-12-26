//! The homeserver's own web page for the account (parity row A7), for what it keeps to itself:
//! the password, the email address and closing the account.

use photon_text::tr;
use std::sync::Arc;

use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// What the user wants to do on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerPage {
    /// Change the password, the email address and other details.
    Details,
    /// Close the account for good. The page asks before it does.
    CloseAccount,
}

/// Why the page could not be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerPageFailed {
    /// The homeserver has no such page.
    NoPage,
    /// The homeserver could not be asked; the cause is in the core's log.
    Unreachable,
}

impl ServerPageFailed {
    /// What to tell the user.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::NoPage => {
                tr!("Your server has no web page for this. Ask the people who run it for help.")
            }
            Self::Unreachable => {
                tr!("Your server could not be asked for its page. The log has details.")
            }
        }
    }
}

/// Finding the homeserver's account page.
pub trait ServerPageApi: Sized {
    /// The address of the page for `what`, for the GUI to open in the browser.
    fn server_page(
        &self,
        session: &Session<SignedIn>,
        what: ServerPage,
    ) -> BoxFuture<Result<Arc<str>, ServerPageFailed>>;
}
