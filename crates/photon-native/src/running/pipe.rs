//! The named pipe a second start reaches the first through.
//!
//! A pipe made with the default security lets its user, the system and administrators write to
//! it. Others can at most read, which tells them nothing. Other computers are turned away.

use std::convert::Infallible;
use std::io::Error;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use sha2::Digest;
use sha2::Sha256;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::net::windows::named_pipe::ClientOptions;
use tokio::net::windows::named_pipe::NamedPipeClient;
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::net::windows::named_pipe::ServerOptions;
use tokio::runtime::Runtime;
use tokio::time::timeout;

use super::Ask;
use super::HEARD;
use super::MAX_LINK;
use super::PATIENCE;

/// What Windows says when another start is being heard (`ERROR_PIPE_BUSY`).
const PIPE_BUSY: i32 = 231;

/// Between two tries to reach a Photon that hears another start.
const BUSY_WAIT: Duration = Duration::from_millis(20);

/// The pipe of the Photon that holds the lock at `lock`. A pipe's name may hold neither a
/// backslash nor more than 256 characters, so the path is hashed.
fn pipe_for(lock: &Path) -> String {
    let digest = Sha256::digest(lock.as_os_str().as_encoded_bytes());
    let mut name = String::from(r"\\.\pipe\photon-");
    for byte in digest {
        name.extend(
            [byte >> 4, byte & 0xf].map(|half| char::from_digit(half.into(), 16).unwrap_or('0')),
        );
    }
    name
}

fn runtime() -> std::io::Result<Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

/// Gives `ask` to the Photon that holds the lock at `lock`. Whether it answered.
///
/// It waits for the answer, so it must not be called from async code.
#[must_use]
pub fn hand_over(lock: &Path, ask: &Ask) -> bool {
    let answered = || -> std::io::Result<bool> {
        runtime()?.block_on(async { timeout(PATIENCE, tell(lock, ask)).await? })
    };
    answered().unwrap_or_else(|error| {
        tracing::info!(%error, "the Photon that runs did not answer");
        false
    })
}

/// Sends `ask`, as the length of its link and the link. Whether it was heard.
async fn tell(lock: &Path, ask: &Ask) -> std::io::Result<bool> {
    let mut running = reach(&pipe_for(lock)).await?;
    let link = ask.link();
    let length = u32::try_from(link.len()).map_err(Error::other)?;
    running.write_u32(length).await?;
    running.write_all(link.as_bytes()).await?;
    let mut answer = [0; HEARD.len()];
    running.read_exact(&mut answer).await?;
    Ok(answer == HEARD)
}

/// The pipe at `name`, once it hears nobody else.
async fn reach(name: &str) -> std::io::Result<NamedPipeClient> {
    loop {
        match ClientOptions::new().open(name) {
            Err(error) if error.raw_os_error() == Some(PIPE_BUSY) => {
                tokio::time::sleep(BUSY_WAIT).await;
            }
            reached => return reached,
        }
    }
}

/// Calls `on_ask`, from a thread of its own, with what each later start of Photon asks.
///
/// Only the one that holds the lock at `lock` may listen. Without a pipe, a second start
/// says that Photon already runs.
pub fn listen(lock: &Path, on_ask: impl Fn(Ask) + Send + 'static) {
    let name = pipe_for(lock);
    let bound = runtime().and_then(|runtime| {
        let first = {
            let _entered = runtime.enter();
            ServerOptions::new()
                .first_pipe_instance(true)
                .create(&name)?
        };
        Ok((runtime, first))
    });
    let spawned = bound.and_then(|(runtime, first)| {
        std::thread::Builder::new()
            .name("other-starts".to_owned())
            .spawn(move || {
                let Err(error) = runtime.block_on(hear_all(&name, first, on_ask));
                tracing::warn!(%error, "another start of Photon can no longer reach this one");
            })
    });
    if let Err(error) = spawned {
        tracing::warn!(%error, "another start of Photon cannot reach this one");
    }
}

/// Hears each start in turn. Ends only when Windows gives no further pipe.
async fn hear_all(
    name: &str,
    mut waiting: NamedPipeServer,
    on_ask: impl Fn(Ask),
) -> std::io::Result<Infallible> {
    loop {
        let connected = waiting.connect().await;
        // Made before this one is heard, so that the name never goes away.
        let next = ServerOptions::new().create(name)?;
        let mut start = std::mem::replace(&mut waiting, next);
        let asked = match connected {
            Ok(()) => timeout(PATIENCE, hear(&mut start))
                .await
                .unwrap_or_else(|late| Err(late.into())),
            Err(error) => Err(error),
        };
        match asked {
            Ok(ask) => {
                on_ask(ask);
                // Closing this end first could lose the answer, so wait for the other to close.
                let _ = timeout(PATIENCE, start.read(&mut [0])).await;
            }
            Err(error) => tracing::debug!(%error, "a start of Photon was not understood"),
        }
    }
}

/// What `start` asks, once it is told that it was heard.
async fn hear(start: &mut NamedPipeServer) -> std::io::Result<Ask> {
    let length = usize::try_from(start.read_u32().await?).unwrap_or(usize::MAX);
    if length >= MAX_LINK {
        return Err(Error::new(ErrorKind::InvalidData, "the link is too long"));
    }
    let mut link = vec![0; length];
    start.read_exact(&mut link).await?;
    let link =
        String::from_utf8(link).map_err(|error| Error::new(ErrorKind::InvalidData, error))?;
    start.write_all(HEARD).await?;
    Ok(Ask::from_link(link))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::Read;
    use std::io::Write;

    use super::super::tests::running;
    use super::*;

    #[test]
    fn a_start_that_was_told_it_was_heard_counts_even_if_it_never_leaves() {
        let dir = tempfile::tempdir().expect("a directory");
        let lock = dir.path().join("store.lock");
        let told = running(&lock);
        let mut start = OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_for(&lock))
            .expect("a pipe");
        start.write_all(&0_u32.to_be_bytes()).expect("an ask");
        let mut answer = [0; HEARD.len()];
        start.read_exact(&mut answer).expect("an answer");
        assert_eq!(answer, HEARD);
        assert_eq!(told.recv_timeout(PATIENCE), Ok(Ask::Show));
        drop(start);
    }
}
