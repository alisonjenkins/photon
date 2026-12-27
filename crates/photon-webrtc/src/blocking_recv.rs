//! Waiting for a channel on an ordinary thread, for a limited time.
//!
//! Tokio's `blocking_recv` has no limit, and its timers need a running runtime: they panic on
//! a thread that outlives it, as one started by `spawn_blocking` can.

use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TryRecvError;

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

/// A waker for [`recv_within`] that wakes the thread this is called on.
#[must_use]
pub fn this_thread() -> Waker {
    Waker::from(Arc::new(Unpark(std::thread::current())))
}

/// The next item of `rx`, waiting for up to `most`. `waker` is this thread's, from
/// [`this_thread`].
///
/// # Errors
///
/// `Empty` if nothing came in time, `Disconnected` if nothing ever will.
pub fn recv_within<T>(
    rx: &mut mpsc::Receiver<T>,
    waker: &Waker,
    most: Duration,
) -> Result<T, TryRecvError> {
    let started = Instant::now();
    loop {
        match rx.poll_recv(&mut Context::from_waker(waker)) {
            Poll::Ready(Some(item)) => return Ok(item),
            Poll::Ready(None) => return Err(TryRecvError::Disconnected),
            Poll::Pending => {}
        }
        let left = most.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(TryRecvError::Empty);
        }
        std::thread::park_timeout(left);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::time::{Duration, Instant};

    use tokio::sync::mpsc;
    use tokio::sync::mpsc::error::TryRecvError;

    use super::{recv_within, this_thread};

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn an_item_sent_while_waiting_ends_the_wait() {
        let (tx, mut rx) = mpsc::channel(1);
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            tx.blocking_send(7).expect("send");
            tx
        });
        let started = Instant::now();
        assert_eq!(recv_within(&mut rx, &this_thread(), LONG), Ok(7));
        assert!(started.elapsed() < LONG / 2);
        drop(sender.join());
    }

    #[test]
    fn a_quiet_channel_is_empty_once_the_time_is_up_and_not_before() {
        let (_tx, mut rx) = mpsc::channel::<u8>(1);
        let started = Instant::now();
        let most = Duration::from_millis(30);
        assert_eq!(
            recv_within(&mut rx, &this_thread(), most),
            Err(TryRecvError::Empty)
        );
        assert!(started.elapsed() >= most);
    }

    #[test]
    fn the_last_sender_going_away_ends_the_wait() {
        let (tx, mut rx) = mpsc::channel::<u8>(1);
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            drop(tx);
        });
        let started = Instant::now();
        assert_eq!(
            recv_within(&mut rx, &this_thread(), LONG),
            Err(TryRecvError::Disconnected)
        );
        assert!(started.elapsed() < LONG / 2);
        drop(sender.join());
    }
}
