//! Starting Photon while it already runs: the second one hands over what it was started for,
//! such as a link, and ends.
//!
//! The one that holds the store's lock listens on a Unix socket beside the lock, or on Windows
//! on a named pipe called after it, so only a Photon with the same data answers. The desktop's
//! user alone may write to it. What comes through is as little trusted as a link in a message.

#[cfg(any(unix, windows))]
use std::time::Duration;

#[cfg(windows)]
mod pipe;
#[cfg(unix)]
mod socket;
#[cfg(windows)]
pub use pipe::hand_over;
#[cfg(windows)]
pub use pipe::listen;
#[cfg(unix)]
pub use socket::hand_over;
#[cfg(unix)]
pub use socket::listen;

/// Longer than any link worth opening.
#[cfg(any(unix, windows))]
const MAX_LINK: usize = 4096;

/// A Photon that does not answer in this long is stuck.
#[cfg(any(unix, windows))]
const PATIENCE: Duration = Duration::from_secs(2);

/// What the one that runs answers, so that the other knows it was heard.
#[cfg(any(unix, windows))]
const HEARD: &[u8] = b"heard";

/// What another start of Photon asks of the one that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Come to the front.
    Show,
    /// Come to the front and open this link.
    Open(String),
}

#[cfg(any(unix, windows))]
impl Ask {
    /// The link to open, as it is sent: empty for none.
    fn link(&self) -> &str {
        match self {
            Self::Show => "",
            Self::Open(link) => link,
        }
    }

    /// What a start that sent `link` asks.
    fn from_link(link: String) -> Self {
        if link.is_empty() {
            Self::Show
        } else {
            Self::Open(link)
        }
    }
}

#[cfg(all(test, any(unix, windows)))]
#[allow(clippy::expect_used)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc::Receiver;
    use std::sync::mpsc::channel;

    use super::*;

    const LINK: &str = "matrix:r/photon:example.org";

    pub(super) fn running(lock: &Path) -> Receiver<Ask> {
        let (tell, told) = channel();
        listen(lock, move |ask| {
            let _ = tell.send(ask);
        });
        told
    }

    #[test]
    fn a_second_start_hands_over_its_link_or_asks_to_be_shown() {
        let dir = tempfile::tempdir().expect("a directory");
        let lock = dir.path().join("store.lock");
        let told = running(&lock);
        let link = Ask::Open(LINK.to_owned());
        assert!(hand_over(&lock, &link));
        assert!(hand_over(&lock, &Ask::Show));
        assert_eq!(told.recv_timeout(PATIENCE), Ok(link));
        assert_eq!(told.recv_timeout(PATIENCE), Ok(Ask::Show));
    }

    #[test]
    fn nobody_is_reached_when_none_runs_with_the_same_data() {
        let dir = tempfile::tempdir().expect("a directory");
        let lock = dir.path().join("store.lock");
        assert!(!hand_over(&lock, &Ask::Show));
        let told = running(&dir.path().join("other.lock"));
        assert!(!hand_over(&lock, &Ask::Show));
        assert!(told.try_recv().is_err());
    }

    #[test]
    fn a_link_too_long_is_refused_and_the_next_is_heard() {
        let dir = tempfile::tempdir().expect("a directory");
        let lock = dir.path().join("store.lock");
        let told = running(&lock);
        let long = Ask::Open("m".repeat(MAX_LINK * 2));
        assert!(!hand_over(&lock, &long));
        assert!(hand_over(&lock, &Ask::Show));
        assert_eq!(told.recv_timeout(PATIENCE), Ok(Ask::Show));
    }

    #[test]
    fn starts_at_the_same_time_are_all_heard() {
        const STARTS: usize = 8;
        let dir = tempfile::tempdir().expect("a directory");
        let lock = dir.path().join("store.lock");
        let told = running(&lock);
        let heard = std::thread::scope(|scope| {
            let starts: [_; STARTS] =
                std::array::from_fn(|_| scope.spawn(|| hand_over(&lock, &Ask::Show)));
            starts
                .into_iter()
                .filter_map(|start| start.join().ok())
                .filter(|heard| *heard)
                .count()
        });
        assert_eq!(heard, STARTS);
        for _ in 0..STARTS {
            assert_eq!(told.recv_timeout(PATIENCE), Ok(Ask::Show));
        }
    }
}
