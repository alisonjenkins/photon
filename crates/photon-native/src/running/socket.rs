//! The socket a second start reaches the first through.

use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use super::Ask;

/// Longer than any link worth opening.
const MAX_LINK: usize = 4096;

/// A Photon that does not answer in this long is stuck.
const PATIENCE: Duration = Duration::from_secs(2);

/// What the one that runs answers, so that the other knows it was heard.
const HEARD: &[u8] = b"heard";

/// The socket of the Photon that holds the lock at `lock`.
fn socket_for(lock: &Path) -> PathBuf {
    lock.with_extension("sock")
}

/// Gives `ask` to the Photon that holds the lock at `lock`. Whether it answered.
#[must_use]
pub fn hand_over(lock: &Path, ask: &Ask) -> bool {
    let link = match ask {
        Ask::Show => "",
        Ask::Open(link) => link,
    };
    let answered = || -> std::io::Result<bool> {
        let mut running = UnixStream::connect(socket_for(lock))?;
        running.set_read_timeout(Some(PATIENCE))?;
        running.set_write_timeout(Some(PATIENCE))?;
        running.write_all(link.as_bytes())?;
        running.shutdown(Shutdown::Write)?;
        let mut answer = Vec::new();
        running.read_to_end(&mut answer)?;
        Ok(answer == HEARD)
    };
    answered().unwrap_or_else(|error| {
        tracing::info!(%error, "the Photon that runs did not answer");
        false
    })
}

/// Calls `on_ask`, from a thread of its own, with what each later start of Photon asks.
///
/// Only the one that holds the lock at `lock` may listen. Without a socket, a second start
/// says that Photon already runs, as before.
pub fn listen(lock: &Path, on_ask: impl Fn(Ask) + Send + 'static) {
    let socket = socket_for(lock);
    let listener = match bind(&socket) {
        Ok(listener) => listener,
        Err(error) => {
            tracing::warn!(%error, "another start of Photon cannot reach this one");
            return;
        }
    };
    let spawned = std::thread::Builder::new()
        .name("other-starts".to_owned())
        .spawn(move || {
            for start in listener.incoming() {
                match start.and_then(hear) {
                    Ok(ask) => on_ask(ask),
                    Err(error) => tracing::debug!(%error, "a start of Photon was not understood"),
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "another start of Photon cannot reach this one");
    }
}

/// A listener at `socket`, in place of one left by a Photon that ended.
fn bind(socket: &Path) -> std::io::Result<UnixListener> {
    match std::fs::remove_file(socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// What `start` asks, once it is told that it was heard.
fn hear(mut start: UnixStream) -> std::io::Result<Ask> {
    start.set_read_timeout(Some(PATIENCE))?;
    start.set_write_timeout(Some(PATIENCE))?;
    let mut link = String::new();
    let limit = u64::try_from(MAX_LINK).unwrap_or(u64::MAX);
    Read::by_ref(&mut start)
        .take(limit)
        .read_to_string(&mut link)?;
    if link.len() == MAX_LINK {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "the link is too long",
        ));
    }
    start.write_all(HEARD)?;
    Ok(if link.is_empty() {
        Ask::Show
    } else {
        Ask::Open(link)
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::sync::mpsc::Receiver;
    use std::sync::mpsc::channel;

    use super::*;

    const LINK: &str = "matrix:r/photon:example.org";

    fn running(lock: &Path) -> Receiver<Ask> {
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
    fn nobody_is_reached_when_none_runs_and_a_socket_left_behind_is_replaced() {
        let dir = tempfile::tempdir().expect("a directory");
        let lock = dir.path().join("store.lock");
        assert!(!hand_over(&lock, &Ask::Show));

        drop(UnixListener::bind(socket_for(&lock)).expect("a socket"));
        assert!(!hand_over(&lock, &Ask::Show), "nothing listens there now");
        let told = running(&lock);
        assert!(hand_over(&lock, &Ask::Show));
        assert_eq!(told.recv_timeout(PATIENCE), Ok(Ask::Show));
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
    fn only_the_user_may_write_to_the_socket() {
        let dir = tempfile::tempdir().expect("a directory");
        let lock = dir.path().join("store.lock");
        let _told = running(&lock);
        let socket = std::fs::metadata(socket_for(&lock)).expect("the socket");
        assert_eq!(socket.permissions().mode() & 0o777, 0o600);
    }
}
