//! Waiting for what a capture thread puts in its queue.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// The next item of `queue`, waiting for up to `most`.
///
/// Waits as long when the capture thread has gone and nothing will come any more, so that a
/// loop around this does not spin until it notices.
pub fn next_within<T>(queue: &Receiver<T>, most: Duration) -> Option<T> {
    let started = Instant::now();
    match queue.recv_timeout(most) {
        Ok(item) => Some(item),
        Err(RecvTimeoutError::Timeout) => None,
        Err(RecvTimeoutError::Disconnected) => {
            std::thread::sleep(most.saturating_sub(started.elapsed()));
            None
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::next_within;

    #[test]
    fn an_item_ends_the_wait() {
        let (tx, rx) = mpsc::channel();
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            tx.send(7).expect("send");
            tx
        });
        let started = Instant::now();
        assert_eq!(next_within(&rx, Duration::from_secs(20)), Some(7));
        assert!(started.elapsed() < Duration::from_secs(10));
        drop(sender.join());
    }

    #[test]
    fn nothing_is_waited_for_in_full_whether_or_not_the_capture_is_gone() {
        let most = Duration::from_millis(30);
        let (tx, rx) = mpsc::channel::<u8>();
        for tx in [Some(tx), None] {
            let started = Instant::now();
            assert_eq!(next_within(&rx, most), None);
            assert!(started.elapsed() >= most);
            drop(tx);
        }
    }
}
