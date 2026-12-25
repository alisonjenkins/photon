//! Finding an account's homeserver before signing in, from a user ID or a server's name.

use std::fmt;
use std::sync::Arc;

use photon_text::tr;

use crate::Observable;
use crate::session::BoxFuture;

/// A homeserver one can sign in to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each is a way in that a server has or not")]
pub struct FoundServer {
    /// What the user knows it by, such as `example.org`.
    pub name: Arc<str>,
    /// Its address, which every sign-in takes.
    pub homeserver: Arc<str>,
    /// The user ID that was typed, when it was one.
    pub username: Option<Arc<str>>,
    /// It takes a username and password.
    pub password: bool,
    /// It has a sign-in page of its own, opened in the user's browser.
    pub sso: bool,
    /// That page can make a new account.
    pub sign_up: bool,
    /// It signs this window in with a QR code that a phone scans.
    pub phone: bool,
}

/// Why no homeserver was found. The `Display` text is what the user reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindServerFailure {
    /// What was typed is neither a user ID nor a server. Nothing was asked.
    NotAServer,
    NotFound {
        server: Arc<str>,
    },
    NotFoundThroughProxy {
        server: Arc<str>,
        /// The proxy as shown, without its password.
        proxy: Arc<str>,
    },
    /// Something answers there, but its certificate is not one Photon trusts.
    Certificate {
        server: Arc<str>,
        /// What is wrong with it and what to do, to follow "because".
        problem: Arc<str>,
    },
    /// The network settings cannot be used, so nothing was asked.
    Proxy {
        reason: Arc<str>,
    },
    /// It would be sent the password in the clear.
    NotSecure {
        server: Arc<str>,
    },
    /// It answers, but offers no way to sign in that Photon has.
    NoWayIn {
        server: Arc<str>,
    },
}

impl fmt::Display for FindServerFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAServer => f.write_str(
                tr!("Type a user ID such as @you:example.org, or a server such as example.org."),
            ),
            Self::NotFound { server } => {
                write!(
                    f,
                    "{}", tr!("No Matrix server answers at {server}. Check the name and your connection.", server = server)
                )
            }
            Self::NotFoundThroughProxy { server, proxy } => write!(
                f,
                "{}", tr!("No Matrix server answers at {server} through {proxy}. Check the name, and that the proxy is running.", server = server, proxy = proxy)
            ),
            Self::Certificate { server, problem } => {
                write!(f, "{}", tr!("Photon did not connect to {server}, because {problem}.", server = server, problem = problem))
            }
            Self::Proxy { reason } => write!(
                f,
                "{}", tr!("Photon did not connect, because {reason}. Check Settings, then Network.", reason = reason)
            ),
            Self::NotSecure { server } => {
                write!(
                    f,
                    "{}", tr!("{server} does not encrypt its connections, so signing in there is not safe.", server = server)
                )
            }
            Self::NoWayIn { server } => {
                write!(f, "{}", tr!("{server} has no way to sign in that Photon can use.", server = server))
            }
        }
    }
}

impl std::error::Error for FindServerFailure {}

/// Where finding the homeserver stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FindServerVm {
    /// The user has not said which server yet.
    #[default]
    Asking,
    Finding,
    Found(FoundServer),
    Failed(FindServerFailure),
}

impl FindServerVm {
    /// The homeserver, once found.
    #[must_use]
    pub const fn found(&self) -> Option<&FoundServer> {
        match self {
            Self::Found(found) => Some(found),
            Self::Asking | Self::Finding | Self::Failed(_) => None,
        }
    }
}

/// Finding the homeserver to sign in to.
pub trait FindServerApi: Sized {
    /// Where finding it stands. It stays found through signing in and out again.
    fn server_found(&self) -> &Observable<FindServerVm>;

    /// Find the homeserver for `typed`: a user ID, a server's name or an address. The GUI runs
    /// the future; the answer is in [`Self::server_found`]. `None` when `typed` is none of
    /// those, which the view-model says.
    fn find_server(&self, typed: &str) -> Option<BoxFuture<()>>;

    /// Ask for the server again. An answer still on its way is dropped.
    fn forget_server(&self);

    /// The server that somebody last signed in to on this device, to offer it again; `None`
    /// before the first sign-in. Reads it anew each time, so ask only when the form opens.
    fn last_server(&self) -> Option<Arc<str>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_names_the_server_that_was_tried() {
        let server: Arc<str> = Arc::from("example.org");
        for failure in [
            FindServerFailure::NotFound {
                server: Arc::clone(&server),
            },
            FindServerFailure::NotSecure {
                server: Arc::clone(&server),
            },
            FindServerFailure::NoWayIn { server },
        ] {
            assert!(failure.to_string().contains("example.org"), "{failure:?}");
        }
    }
}
