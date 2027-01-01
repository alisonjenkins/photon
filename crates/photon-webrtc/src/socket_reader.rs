//! Reads a connection's UDP socket with as few system calls as the platform allows.
//!
//! A call receives hundreds of datagrams a second, so each call made per datagram counts. On
//! Unix one call waits and each read takes what has arrived without waiting, so the socket
//! needs no read timeout, which would take a call of its own at each change.
//!
//! On Linux the kernel notes when each datagram arrived. That lets a loop sleep while a few
//! gather and handle them together, without telling str0m that they all arrived at once: it
//! reports the arrival times to the SFU, which judges from them what the network can carry.

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use crate::media_socket::by_its_own_version;

/// One datagram, in the buffer it was read into.
#[derive(Debug, Clone, Copy)]
pub struct Datagram {
    /// How much of the buffer it fills.
    pub len: usize,
    /// Who sent it, by its own IP version even if the socket serves both.
    pub source: SocketAddr,
    /// When it arrived: by the kernel's account if it gives one, otherwise when it was read.
    pub arrived: Instant,
}

/// What one read of the socket produced: a datagram, or the reason there was none.
pub type SocketRead = std::io::Result<Datagram>;

/// The one reader of a connection's socket.
#[derive(Debug)]
pub struct SocketReader<'a> {
    socket: &'a UdpSocket,
    /// See [`Self::longest_pause`].
    longest_pause: Duration,
    /// Room for what the kernel says about a datagram.
    #[cfg(unix)]
    about: Vec<u8>,
}

impl<'a> SocketReader<'a> {
    /// A reader of `socket`.
    #[must_use]
    #[cfg_attr(
        not(unix),
        expect(clippy::missing_const_for_fn, reason = "it sets the socket up on Unix")
    )]
    pub fn new(socket: &'a UdpSocket) -> Self {
        Self {
            socket,
            longest_pause: prepare(socket),
            #[cfg(unix)]
            about: nix::cmsg_space!(nix::sys::time::TimeSpec),
        }
    }

    /// The socket read from, to send on.
    #[must_use]
    pub const fn socket(&self) -> &'a UdpSocket {
        self.socket
    }

    /// The longest the socket may be left unread with nothing lost by it: each datagram still
    /// says when it arrived, and a burst at [`FAST_LINK`] fits in the socket's buffer. Zero if
    /// the kernel gives no arrival times.
    #[must_use]
    pub const fn longest_pause(&self) -> Duration {
        self.longest_pause
    }
}

/// The room asked for in the socket's buffer. Linux grants it since 6.18, and before that no
/// more than the 208 KiB of its old limit; it counts twice what is asked for.
#[cfg(any(target_os = "linux", target_os = "android"))]
const BUFFER: usize = 2 * 1024 * 1024;

/// How many datagrams a millisecond may arrive in a burst: a full gigabit link's worth. An SFU
/// passes on a keyframe as fast as its link allows.
#[cfg(any(target_os = "linux", target_os = "android"))]
const FAST_LINK: usize = 105;

/// What one datagram takes up in the buffer, at most, the kernel's own notes included.
#[cfg(any(target_os = "linux", target_os = "android"))]
const ROOM_TAKEN: usize = 4096;

/// Ask for arrival times and a larger buffer. Returns the longest the socket may go unread.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn prepare(socket: &UdpSocket) -> Duration {
    use nix::sys::socket::{getsockopt, setsockopt, sockopt};

    let granted = setsockopt(socket, sockopt::ReceiveTimestampns, &true)
        .and_then(|()| setsockopt(socket, sockopt::RcvBuf, &BUFFER))
        .and_then(|()| getsockopt(socket, sockopt::RcvBuf));
    match granted {
        Ok(bytes) => pause_for(bytes),
        Err(error) => {
            tracing::debug!(%error, "the call's socket cannot be left unread");
            Duration::ZERO
        }
    }
}

/// How long a burst at [`FAST_LINK`] takes to fill `bytes` of buffer.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn pause_for(bytes: usize) -> Duration {
    let millis = bytes / (FAST_LINK * ROOM_TAKEN);
    u64::try_from(millis).map_or(Duration::ZERO, Duration::from_millis)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
const fn prepare(_socket: &UdpSocket) -> Duration {
    Duration::ZERO
}

#[cfg(unix)]
impl SocketReader<'_> {
    /// Block for up to `timeout`, rounded up to a whole millisecond, for one datagram.
    ///
    /// # Errors
    ///
    /// Returns an error only if the socket cannot be waited for; the read's own outcome is
    /// the `Ok` value, `WouldBlock` if nothing came in time.
    pub fn wait(&mut self, buf: &mut [u8], timeout: Duration) -> std::io::Result<SocketRead> {
        use std::os::fd::AsFd;

        use nix::errno::Errno;
        use nix::poll::{PollFd, PollFlags, PollTimeout, poll};

        let millis = timeout.as_micros().div_ceil(1000);
        let timeout = PollTimeout::from(u16::try_from(millis).unwrap_or(u16::MAX));
        match poll(
            &mut [PollFd::new(self.socket.as_fd(), PollFlags::POLLIN)],
            timeout,
        ) {
            Ok(0) | Err(Errno::EINTR) => Ok(Err(std::io::ErrorKind::WouldBlock.into())),
            // A failure waiting on the socket (a refused datagram) is told by the read.
            Ok(_) => Ok(self.take_waiting(buf)),
            Err(error) => Err(error.into()),
        }
    }

    /// A datagram that has already arrived; `WouldBlock` if there is none.
    ///
    /// # Errors
    ///
    /// Whatever the read reports.
    pub fn take_waiting(&mut self, buf: &mut [u8]) -> SocketRead {
        use std::os::fd::AsRawFd;

        use nix::sys::socket::{MsgFlags, SockaddrStorage, recvmsg};

        let mut parts = [std::io::IoSliceMut::new(buf)];
        let read = recvmsg::<SockaddrStorage>(
            self.socket.as_raw_fd(),
            &mut parts,
            Some(&mut self.about),
            MsgFlags::MSG_DONTWAIT,
        )?;
        let source = read
            .address
            .as_ref()
            .and_then(internet_address)
            .map(by_its_own_version)
            .ok_or(std::io::ErrorKind::InvalidData)?;
        Ok(Datagram {
            len: read.bytes,
            source,
            arrived: arrival_time(&read),
        })
    }
}

#[cfg(unix)]
fn internet_address(address: &nix::sys::socket::SockaddrStorage) -> Option<SocketAddr> {
    let v4 = address
        .as_sockaddr_in()
        .map(|a| SocketAddr::V4((*a).into()));
    v4.or_else(|| {
        address
            .as_sockaddr_in6()
            .map(|a| SocketAddr::V6((*a).into()))
    })
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn arrival_time<S>(read: &nix::sys::socket::RecvMsg<'_, '_, S>) -> Instant {
    use nix::sys::socket::ControlMessageOwned;

    let stamp = read.cmsgs().ok().and_then(|mut about| {
        about.find_map(|said| match said {
            ControlMessageOwned::ScmTimestampns(at) => Some(Duration::from(at)),
            _ => None,
        })
    });
    let now = Instant::now();
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    match (stamp, clock) {
        (Some(stamp), Ok(clock)) => arrived_at(stamp, clock, now),
        _ => now,
    }
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
fn arrival_time<S>(_read: &nix::sys::socket::RecvMsg<'_, '_, S>) -> Instant {
    Instant::now()
}

/// The longest a datagram is believed to have waited to be read.
#[cfg(any(target_os = "linux", target_os = "android"))]
const LONGEST_WAIT: Duration = Duration::from_secs(1);

/// When a datagram stamped `stamp` arrived, if the wall clock says `clock` at `now`. The stamp
/// is of the wall clock, which may be set between the two: a time in the future, or longer ago
/// than a datagram can have waited, is taken for that and answered with `now`.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn arrived_at(stamp: Duration, clock: Duration, now: Instant) -> Instant {
    clock
        .checked_sub(stamp)
        .filter(|waited| *waited <= LONGEST_WAIT)
        .and_then(|waited| now.checked_sub(waited))
        .unwrap_or(now)
}

/// Here a single read cannot be told not to wait, so each sets the read timeout.
#[cfg(not(unix))]
impl SocketReader<'_> {
    /// Block for up to `timeout`, and for at least a millisecond, for one datagram.
    ///
    /// # Errors
    ///
    /// Returns an error only if the socket's read timeout cannot be set; the read's own
    /// outcome, including a timeout, is the `Ok` value.
    pub fn wait(&mut self, buf: &mut [u8], timeout: Duration) -> std::io::Result<SocketRead> {
        self.socket
            .set_read_timeout(Some(timeout.max(Duration::from_millis(1))))?;
        Ok(self.socket.recv_from(buf).map(|(len, source)| Datagram {
            len,
            source: by_its_own_version(source),
            arrived: Instant::now(),
        }))
    }

    /// A datagram that has already arrived, or arrives within a millisecond.
    ///
    /// # Errors
    ///
    /// Whatever the read reports.
    pub fn take_waiting(&mut self, buf: &mut [u8]) -> SocketRead {
        self.wait(buf, Duration::ZERO)?
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::io::ErrorKind;
    use std::net::UdpSocket;
    use std::time::{Duration, Instant};

    use super::SocketReader;

    fn pair() -> (UdpSocket, UdpSocket) {
        let to = UdpSocket::bind("127.0.0.1:0").expect("bind");
        let from = UdpSocket::bind("127.0.0.1:0").expect("bind");
        from.connect(to.local_addr().expect("address"))
            .expect("connect");
        (from, to)
    }

    #[test]
    fn a_wait_returns_the_datagram_and_who_sent_it() {
        let (from, to) = pair();
        from.send(b"hello").expect("send");
        let mut buf = [0; 16];
        let got = SocketReader::new(&to)
            .wait(&mut buf, Duration::from_secs(2))
            .expect("wait")
            .expect("a datagram");
        assert_eq!(buf.get(..got.len), Some(&b"hello"[..]));
        assert_eq!(got.source, from.local_addr().expect("address"));
    }

    #[test]
    fn what_has_arrived_is_taken_in_order_and_then_nothing_without_waiting() {
        let (from, to) = pair();
        let mut reader = SocketReader::new(&to);
        let mut buf = [0; 16];
        from.send(b"one").expect("send");
        from.send(b"two!").expect("send");
        // A long timeout in force must not be what an empty socket waits for.
        let first = reader.wait(&mut buf, Duration::from_secs(5)).expect("wait");
        assert_eq!(first.expect("a datagram").len, 3);
        let got = reader.take_waiting(&mut buf).expect("a datagram");
        assert_eq!(buf.get(..got.len), Some(&b"two!"[..]));
        assert_eq!(got.source, from.local_addr().expect("address"));
        let started = Instant::now();
        let none = reader.take_waiting(&mut buf).expect_err("nothing is left");
        assert!(matches!(
            none.kind(),
            ErrorKind::WouldBlock | ErrorKind::TimedOut
        ));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_wait_lasts_as_long_as_asked_and_no_longer() {
        let (_from, to) = pair();
        let mut buf = [0; 16];
        for wait in [Duration::from_millis(40), Duration::ZERO] {
            let started = Instant::now();
            let none = SocketReader::new(&to).wait(&mut buf, wait).expect("wait");
            let kind = none.expect_err("nothing was sent").kind();
            assert!(matches!(kind, ErrorKind::WouldBlock | ErrorKind::TimedOut));
            assert!(started.elapsed() >= wait);
            assert!(started.elapsed() < Duration::from_secs(2));
        }
    }

    /// What gathered while nobody read keeps the time it arrived.
    #[test]
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn a_datagram_read_late_says_when_it_arrived() {
        let (from, to) = pair();
        let mut reader = SocketReader::new(&to);
        let mut buf = [0; 16];
        let sent = Instant::now();
        from.send(b"early").expect("send");
        std::thread::sleep(Duration::from_millis(60));
        let got = reader.take_waiting(&mut buf).expect("a datagram");
        let read = Instant::now();
        assert!(read.duration_since(got.arrived) >= Duration::from_millis(50));
        // The two clocks are read one after the other, so allow a little.
        assert!(sent.saturating_duration_since(got.arrived) < Duration::from_millis(5));
    }

    #[test]
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn a_stamp_the_clock_cannot_explain_counts_as_now() {
        use super::{LONGEST_WAIT, arrived_at};

        let now = Instant::now();
        let clock = Duration::from_secs(1_000_000);
        let ago = |waited| arrived_at(clock.saturating_sub(waited), clock, now);
        assert_eq!(now.duration_since(ago(LONGEST_WAIT)), LONGEST_WAIT);
        assert_eq!(
            ago(LONGEST_WAIT.saturating_add(Duration::from_nanos(1))),
            now
        );
        assert_eq!(
            arrived_at(clock.saturating_add(LONGEST_WAIT), clock, now),
            now
        );
    }

    /// The old limit is too small to leave the socket for the time datagrams gather.
    #[test]
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn a_pause_is_as_long_as_the_buffer_holds_a_burst() {
        use super::{BUFFER, pause_for};

        assert_eq!(pause_for(0), Duration::ZERO);
        assert_eq!(pause_for(2 * 212_992), Duration::ZERO);
        assert_eq!(pause_for(2 * BUFFER), Duration::from_millis(9));
    }
}
