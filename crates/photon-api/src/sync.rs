//! Where sync stands, and starting a failed one again (spec 017 T012).
//!
//! An offline sync retries by itself, so a GUI only reports it. A sync that stopped with an
//! error is started again by the core, waiting longer after each failure so a homeserver that
//! keeps refusing is not hammered. The GUI runs each future [`SyncApi::poll_sync`] hands back
//! and shows [`SyncVm::banner`]; it keeps no timer of its own.

use photon_text::tr;

use crate::Observable;
use crate::session::{BoxFuture, Session, SignedIn};

/// Where sync stands.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum SyncConnection {
    /// Syncing, or not signed in: no banner.
    #[default]
    Connected,
    /// The homeserver cannot be reached; sync keeps trying by itself.
    Offline,
    /// Sync stopped with an error; the core starts it again after a growing wait.
    Failed { message: String },
}

/// What the core publishes about sync.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncVm {
    pub connection: SyncConnection,
    /// Restarts of a failed sync since it last worked.
    pub attempt: u32,
    /// Times sync has worked again after a break since sign-in. What was asked of the homeserver
    /// before may have failed, and is worth asking again when this moves.
    pub returns: u32,
}

impl SyncVm {
    /// What the connection banner says, or `None` when it is hidden.
    #[must_use]
    pub fn banner(&self) -> Option<String> {
        match &self.connection {
            SyncConnection::Connected => None,
            SyncConnection::Offline => Some(tr!("Can't reach the homeserver. Reconnecting…").to_owned()),
            SyncConnection::Failed { message } => {
                Some(tr!("Sync stopped: {message}. Retrying…", message = message))
            }
        }
    }
}

/// Sync's status and its restarts.
pub trait SyncApi: Sized {
    fn sync(&self) -> &Observable<SyncVm>;

    /// Take in what sync reported since the last call and publish it. While sync is failed,
    /// gives back the future that waits and then restarts it, one at a time; the GUI runs it.
    /// The UI wakes when sync reports and when that future ends, and the next call hands out
    /// the next restart, a longer wait away, if sync is still failed: call it on each wake.
    /// Never blocks.
    fn poll_sync(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Start sync again from scratch now, as when the user asks. A GUI never needs this for a
    /// failed sync or a changed network: the core restarts those itself.
    fn restart_sync(&self, session: &Session<SignedIn>) -> BoxFuture<()>;
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn vm(connection: SyncConnection) -> SyncVm {
        SyncVm {
            connection,
            ..SyncVm::default()
        }
    }

    #[test]
    fn a_connected_sync_has_no_banner() {
        assert_eq!(vm(SyncConnection::Connected).banner(), None);
        assert_eq!(SyncVm::default().banner(), None);
    }

    #[test]
    fn offline_says_it_is_reconnecting() {
        let banner = vm(SyncConnection::Offline).banner().expect("a banner");
        assert!(banner.contains("Reconnecting"), "{banner}");
    }

    #[test]
    fn a_failure_names_its_message() {
        let failed = vm(SyncConnection::Failed {
            message: "boom".to_owned(),
        });
        assert_eq!(
            failed.banner().as_deref(),
            Some("Sync stopped: boom. Retrying…")
        );
    }
}
