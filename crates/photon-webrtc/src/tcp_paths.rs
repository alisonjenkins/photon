//! Media over TCP, for networks that carry no UDP.
//!
//! An SFU may also listen for media on a TCP port (`LiveKit` does by default, on 7881) and
//! says so with a `tcp` candidate in the same place as its UDP ones. Such a connection is
//! opened by us (RFC 6544's active role) and carries the packets that would have been
//! datagrams, each with its length in front (RFC 4571). ICE treats it as one more path to
//! check, worse than any UDP path that works.
//!
//! Nothing is opened on a network where UDP works: our own TCP candidate, without which ICE
//! pairs nothing with the SFU's, is only added once [`UDP_HEAD_START`] has gone by without a
//! working path.
//!
//! Each connection is a task of its own. What arrives waits in a queue for the connection's
//! I/O loop, which is woken as it is for a frame to send.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use str0m::net::{Protocol, Receive, TcpType, Transmit};
use str0m::{Candidate, Input};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;
use tracing::Instrument;

use photon_types::PeerConnectionState;

use crate::livekit::write_wake::WriteWake;
use crate::peer_connection::{PeerConnectionInner, classify_packet, rtp_payload_type};

/// How long UDP has to itself. A path over UDP is found in two or three round trips, which
/// even a slow phone network makes in this time.
pub const UDP_HEAD_START: Duration = Duration::from_secs(1);

/// The port an active TCP candidate names, as it listens on none (RFC 6544, section 4.5).
const NO_PORT: u16 = 9;

/// How long a connection may take to open.
pub(crate) const OPEN_WITHIN: Duration = Duration::from_secs(5);

/// How long after opening a connection the next to the same address may be opened.
const REOPEN_AFTER: Duration = Duration::from_secs(1);

/// How many addresses are connected to at most. An SFU names one or two.
const MOST_LINKS: usize = 8;

/// How many packets wait to be sent, or to be handled.
pub(crate) const WAITING_PACKETS: usize = 512;

/// How old a video packet may be when its turn to be sent comes. TCP loses nothing, so what
/// the network cannot carry queues up, with the voice behind it. Dropped here, video is asked
/// for again, as it is when UDP loses it.
pub(crate) const VIDEO_KEEPS: Duration = Duration::from_millis(250);

/// How much the kernel takes before it has sent what it has. More would only queue there,
/// where a late packet cannot be dropped.
const UNSENT: u32 = 16 * 1024;

/// How much is handed to the kernel in one call.
const WRITTEN_TOGETHER: usize = 16 * 1024;

/// A packet that arrived over TCP.
struct Heard {
    source: SocketAddr,
    arrived: Instant,
    packet: Vec<u8>,
}

/// A packet to send.
pub(crate) struct Outgoing {
    pub(crate) queued: Instant,
    /// Whether it may be dropped for being late.
    pub(crate) video: bool,
    pub(crate) packet: Vec<u8>,
}

/// Since when a connection has had no working path.
#[derive(Debug, Default)]
pub(crate) struct WithoutPath(Option<Instant>);

impl WithoutPath {
    /// How long it has lasted at `now`.
    pub(crate) fn lasted(&mut self, has_path: bool, now: Instant) -> Duration {
        if has_path {
            self.0 = None;
            return Duration::ZERO;
        }
        now.saturating_duration_since(*self.0.get_or_insert(now))
    }
}

/// One TCP connection, ended when this is dropped.
struct Link {
    outgoing: mpsc::Sender<Outgoing>,
    opened: Instant,
    /// Whether an ICE check went first. An SFU learns from it whose connection this is, and
    /// closes one that starts with anything else.
    introduced: bool,
    task: AbortHandle,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The TCP connections of one peer connection.
pub struct TcpPaths {
    runtime: tokio::runtime::Handle,
    wake: Option<Arc<WriteWake>>,
    links: HashMap<SocketAddr, Link>,
    heard: mpsc::Receiver<Heard>,
    heard_by: mpsc::Sender<Heard>,
    without_path: WithoutPath,
    /// The addresses of our TCP candidates; none until TCP is tried.
    ours: Vec<SocketAddr>,
    /// The SFU's name for the ICE session the connections belong to.
    session: Option<String>,
}

impl TcpPaths {
    /// Connections run on `runtime`, and `wake` the I/O loop for what arrives.
    #[must_use]
    pub fn new(runtime: tokio::runtime::Handle, wake: Option<Arc<WriteWake>>) -> Self {
        let (heard_by, heard) = mpsc::channel(WAITING_PACKETS);
        Self {
            runtime,
            wake,
            links: HashMap::new(),
            heard,
            heard_by,
            without_path: WithoutPath::default(),
            ours: Vec::new(),
            session: None,
        }
    }

    /// Whether it is time to try TCP: the connection went [`UDP_HEAD_START`] without a path, and
    /// TCP is not being tried yet.
    fn due(&mut self, has_path: bool, now: Instant) -> bool {
        let lasted = self.without_path.lasted(has_path, now);
        self.ours.is_empty() && lasted >= UDP_HEAD_START
    }

    /// Queue `packet` for `to`, opening a connection if there is none.
    fn send(&mut self, to: SocketAddr, packet: &[u8], video: bool, now: Instant) -> std::io::Result<()> {
        use std::io::ErrorKind;

        if let Some(link) = self.links.get(&to)
            && link.outgoing.is_closed()
        {
            if now.saturating_duration_since(link.opened) < REOPEN_AFTER {
                return Err(ErrorKind::NotConnected.into());
            }
            self.links.remove(&to);
        }
        if !self.links.contains_key(&to) {
            if self.links.len() >= MOST_LINKS {
                return Err(ErrorKind::QuotaExceeded.into());
            }
            let link = self.open(to, now);
            self.links.insert(to, link);
        }
        let Some(link) = self.links.get_mut(&to) else {
            return Err(ErrorKind::NotConnected.into());
        };
        link.introduced |= classify_packet(packet) == "STUN";
        if !link.introduced {
            return Err(ErrorKind::NotConnected.into());
        }
        link.outgoing
            .try_send(Outgoing {
                queued: now,
                video,
                packet: packet.to_vec(),
            })
            .map_err(|_| ErrorKind::WouldBlock.into())
    }

    fn open(&self, to: SocketAddr, now: Instant) -> Link {
        let (outgoing, queue) = mpsc::channel(WAITING_PACKETS);
        let heard_by = self.heard_by.clone();
        let wake = self.wake.clone();
        let task = self.runtime.spawn(
            async move {
                match run_link(to, queue, heard_by, wake).await {
                    Ok(()) => tracing::info!(%to, "the SFU closed a media connection over TCP"),
                    Err(error) => tracing::warn!(%to, %error, "a media connection over TCP failed"),
                }
            }
            .instrument(tracing::Span::current()),
        );
        Link {
            outgoing,
            opened: now,
            introduced: false,
            task: task.abort_handle(),
        }
    }
}

/// Open a connection to `to` and carry packets over it until either end closes it.
async fn run_link(
    to: SocketAddr,
    queue: mpsc::Receiver<Outgoing>,
    heard: mpsc::Sender<Heard>,
    wake: Option<Arc<WriteWake>>,
) -> std::io::Result<()> {
    let started = Instant::now();
    let stream = tokio::time::timeout(OPEN_WITHIN, TcpStream::connect(to))
        .await
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??;
    stream.set_nodelay(true)?;
    keep_little_unsent(&stream);
    tracing::info!(
        %to,
        ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "opened a media connection over TCP"
    );
    let (read, write) = stream.into_split();
    tokio::select! {
        ended = read_packets(read, to, heard, wake) => ended,
        ended = write_packets(write, queue) => ended,
    }
}

/// Ask the kernel to hold back no more than [`UNSENT`].
#[cfg(any(target_os = "android", target_os = "linux"))]
pub(crate) fn keep_little_unsent(stream: &TcpStream) {
    if let Err(error) = socket2::SockRef::from(stream).set_tcp_notsent_lowat(UNSENT) {
        tracing::debug!(%error, "the kernel may queue media sent over TCP");
    }
}

#[cfg(not(any(target_os = "android", target_os = "linux")))]
pub(crate) fn keep_little_unsent(stream: &TcpStream) {
    // These can only limit what is sent and not yet acknowledged as well, which takes more.
    let limit = usize::try_from(UNSENT).unwrap_or(usize::MAX).saturating_mul(8);
    if let Err(error) = socket2::SockRef::from(stream).set_send_buffer_size(limit) {
        tracing::debug!(%error, "the system may queue media sent over TCP");
    }
}

/// Pass on each packet read from `stream`, until it ends.
async fn read_packets(
    stream: impl AsyncRead + Unpin,
    source: SocketAddr,
    heard: mpsc::Sender<Heard>,
    wake: Option<Arc<WriteWake>>,
) -> std::io::Result<()> {
    let mut stream = BufReader::with_capacity(64 * 1024, stream);
    loop {
        let len = match stream.read_u16().await {
            Ok(len) => usize::from(len),
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
        };
        let mut packet = vec![0; len];
        stream.read_exact(&mut packet).await?;
        if packet.is_empty() {
            continue;
        }
        let heard = heard.send(Heard {
            source,
            arrived: Instant::now(),
            packet,
        });
        // A full queue is waited for: TCP then slows the SFU down.
        if heard.await.is_err() {
            return Ok(());
        }
        if let Some(wake) = &wake {
            wake.ring();
        }
    }
}

/// Write what is queued to `stream`, leaving out video that waited too long.
async fn write_packets(
    mut stream: impl AsyncWrite + Unpin,
    mut queue: mpsc::Receiver<Outgoing>,
) -> std::io::Result<()> {
    let mut together = Vec::with_capacity(WRITTEN_TOGETHER);
    let mut late: u64 = 0;
    while let Some(first) = queue.recv().await {
        let mut next = Some(first);
        together.clear();
        while let Some(outgoing) = next {
            if outgoing.video && outgoing.queued.elapsed() > VIDEO_KEEPS {
                late = late.saturating_add(1);
                if late.is_power_of_two() {
                    tracing::info!(late, "video waited too long to be sent over TCP; dropped");
                }
            } else {
                frame_into(&mut together, &outgoing.packet);
            }
            next = if together.len() < WRITTEN_TOGETHER {
                queue.try_recv().ok()
            } else {
                None
            };
        }
        stream.write_all(&together).await?;
    }
    Ok(())
}

/// Append `packet` with its length in front. One too long for that, which no packet made for
/// a datagram is, is left out.
fn frame_into(out: &mut Vec<u8>, packet: &[u8]) {
    if let Ok(len) = u16::try_from(packet.len()) {
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(packet);
    }
}

/// Whether `pc` has a working path, or need not have one yet: ICE looks for one once both
/// descriptions are known, which is when DTLS starts too.
pub(crate) fn has_path(pc: &PeerConnectionInner) -> bool {
    !pc.dtls_initialized || pc.connection_state == PeerConnectionState::Connected
}

/// Whether `packet`, one of ours, carries video. Voice is RTP of the payload type `voice`.
pub(crate) fn is_video(packet: &[u8], voice: Option<u8>) -> bool {
    rtp_payload_type(packet).is_some_and(|kind| Some(kind) != voice)
}

/// Carry `transmit`, which ICE addressed to a TCP candidate. What cannot be sent is lost, as a
/// datagram would be.
pub(crate) fn send(pc: &mut PeerConnectionInner, transmit: &Transmit) {
    let video = is_video(&transmit.contents, pc.audio_pt);
    let Some(paths) = pc.tcp_paths.as_mut() else {
        return;
    };
    if let Err(error) = paths.send(transmit.destination, &transmit.contents, video, Instant::now()) {
        tracing::debug!(pc_id = %pc.id, to = %transmit.destination, %error, "not sent over TCP");
    }
}

/// Look after the connection's TCP paths, once for each turn of its I/O loop: hand over what
/// arrived on them, and let ICE try TCP if UDP had its chance.
pub(crate) fn tend(pc: &mut PeerConnectionInner, now: Instant) {
    let Some(mut paths) = pc.tcp_paths.take() else {
        return;
    };
    hand_over(pc, &mut paths);
    if paths.due(has_path(pc), now) {
        paths.ours = offer_candidates(pc);
    }
    pc.tcp_paths = Some(paths);
}

fn hand_over(pc: &mut PeerConnectionInner, paths: &mut TcpPaths) {
    while let Ok(heard) = paths.heard.try_recv() {
        // The SFU is there as much as if it had sent a datagram (livekit/media_silence.rs).
        pc.recv_log_count = pc.recv_log_count.saturating_add(1);
        let same_version = |ours: &&SocketAddr| ours.is_ipv4() == heard.source.is_ipv4();
        let Some(destination) = paths.ours.iter().find(same_version).copied() else {
            continue;
        };
        let contents = match heard.packet.as_slice().try_into() {
            Ok(contents) => contents,
            Err(error) => {
                tracing::debug!(pc_id = %pc.id, ?error, "dropped an unknown packet heard over TCP");
                continue;
            }
        };
        let receive = Receive {
            proto: Protocol::Tcp,
            source: heard.source,
            destination,
            contents,
        };
        if let Err(error) = pc.rtc.handle_input(Input::Receive(heard.arrived, receive)) {
            tracing::debug!(pc_id = %pc.id, %error, "the connection refused a packet heard over TCP");
        }
    }
}

/// Go on from the addresses this machine has now. The connections opened from the old ones are
/// of no more use.
pub(crate) fn follow_addresses(pc: &mut PeerConnectionInner) {
    let Some(mut paths) = pc.tcp_paths.take() else {
        return;
    };
    paths.links.clear();
    if !paths.ours.is_empty() {
        for address in &paths.ours {
            if let Some(gone) = our_candidate(pc, *address) {
                pc.rtc.direct_api().invalidate_candidate(&gone);
            }
        }
        paths.ours = offer_candidates(pc);
    }
    pc.tcp_paths = Some(paths);
}

/// Take in the description `sdp` of the SFU's side. Where it restarts ICE, the connections are
/// opened anew: the SFU gave each to the ICE session of its first check, which is over.
pub(crate) fn heed_restart(pc: &mut PeerConnectionInner, sdp: &str) {
    let Some(paths) = pc.tcp_paths.as_mut() else {
        return;
    };
    let session = sdp.lines().find_map(|line| line.strip_prefix("a=ice-ufrag:"));
    if let Some(session) = session.map(str::trim)
        && paths.session.as_deref() != Some(session)
    {
        paths.session = Some(session.to_owned());
        paths.links.clear();
    }
}

/// Add our TCP candidates, one for each IP version this machine has a route for, and return
/// their addresses. The SFU need not be told of them: it has nothing to connect to.
fn offer_candidates(pc: &mut PeerConnectionInner) -> Vec<SocketAddr> {
    let ours: Vec<SocketAddr> = [pc.local_address, pc.local_address_v6]
        .into_iter()
        .flatten()
        .map(|address| SocketAddr::new(address.ip(), NO_PORT))
        .collect();
    tracing::info!(pc_id = %pc.id, ?ours, "no path over UDP yet; trying TCP as well");
    for address in &ours {
        if let Some(candidate) = our_candidate(pc, *address) {
            pc.rtc.add_local_candidate(candidate);
        }
    }
    ours
}

fn our_candidate(pc: &PeerConnectionInner, address: SocketAddr) -> Option<Candidate> {
    Candidate::builder()
        .tcp()
        .host(address)
        .tcptype(TcpType::Active)
        .build()
        .inspect_err(|error| tracing::error!(pc_id = %pc.id, %address, %error, "no TCP candidate"))
        .ok()
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::arithmetic_side_effects)]
mod tests {
    use std::net::SocketAddr;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll};
    use std::time::{Duration, Instant};

    use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;

    use super::{
        Heard, Outgoing, REOPEN_AFTER, TcpPaths, UDP_HEAD_START, VIDEO_KEEPS, follow_addresses,
        heed_restart, is_video, read_packets, tend, write_packets,
    };
    use crate::peer_connection::{PeerConnectionInner, create_peer_connection};

    /// The start of an ICE check, as far as telling packets apart goes.
    const CHECK: &[u8] = &[0, 1, 0, 0];
    const VOICE: &[u8] = &[0x80, 111, 0, 1];

    fn paths() -> TcpPaths {
        TcpPaths::new(tokio::runtime::Handle::current(), None)
    }

    async fn sfu() -> (TcpListener, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("address");
        (listener, address)
    }

    #[tokio::test]
    async fn tcp_waits_for_udp_to_have_had_its_chance() {
        let mut paths = paths();
        let start = Instant::now();
        assert!(!paths.due(false, start));
        assert!(!paths.due(false, start + UDP_HEAD_START / 2));
        // A path was found, so the wait starts again when it is lost.
        assert!(!paths.due(true, start + UDP_HEAD_START));
        assert!(!paths.due(false, start + UDP_HEAD_START));
        assert!(paths.due(false, start + UDP_HEAD_START * 2));
        paths.ours.push(([192, 0, 2, 1], 9).into());
        assert!(!paths.due(false, start + UDP_HEAD_START * 3), "once is enough");
    }

    #[tokio::test]
    async fn packets_arrive_whole_whatever_pieces_tcp_makes_of_them() {
        let (mut from, to) = tokio::io::duplex(3);
        let source: SocketAddr = ([192, 0, 2, 1], 7881).into();
        let (heard_by, mut heard) = mpsc::channel(8);
        let reading = tokio::spawn(read_packets(to, source, heard_by, None));
        from.write_all(&[0, 3, 1, 2, 3, 0, 0, 0, 1, 9]).await.expect("write");
        drop(from);
        reading.await.expect("join").expect("a closed connection is no error");
        let mut packets = Vec::new();
        while let Some(packet) = heard.recv().await {
            assert_eq!(packet.source, source);
            packets.push(packet.packet);
        }
        assert_eq!(packets, [vec![1, 2, 3], vec![9]]);
    }

    #[tokio::test]
    async fn video_that_waited_too_long_is_left_out_and_voice_is_not() {
        let (ours, mut theirs) = tokio::io::duplex(1024);
        let (outgoing, queue) = mpsc::channel(8);
        let now = Instant::now();
        let long_ago = now
            .checked_sub(VIDEO_KEEPS + Duration::from_secs(1))
            .expect("the machine has been up for a second");
        for (queued, video, byte) in [
            (long_ago, true, 1),
            (long_ago, false, 2),
            (now + Duration::from_secs(60), true, 3),
        ] {
            let packet = vec![byte];
            let sent = outgoing.try_send(Outgoing { queued, video, packet });
            assert!(sent.is_ok());
        }
        drop(outgoing);
        write_packets(ours, queue).await.expect("write");
        let mut written = Vec::new();
        theirs.read_to_end(&mut written).await.expect("read");
        assert_eq!(written, [0, 1, 2, 0, 1, 3]);
    }

    /// The SFU reads whose connection it is from the first packet.
    #[tokio::test]
    async fn a_connection_starts_with_an_ice_check() {
        let (listener, address) = sfu().await;
        let mut paths = paths();
        let now = Instant::now();
        assert!(paths.send(address, VOICE, false, now).is_err());
        paths.send(address, CHECK, false, now).expect("a check opens it");
        paths.send(address, VOICE, false, now).expect("voice may follow");
        let (mut stream, _) = listener.accept().await.expect("accept");
        let mut got = [0; 12];
        stream.read_exact(&mut got).await.expect("read");
        assert_eq!(got, [0, 4, 0, 1, 0, 0, 0, 4, 0x80, 111, 0, 1]);
    }

    #[tokio::test]
    async fn a_closed_connection_is_opened_again_but_not_at_once() {
        let (listener, address) = sfu().await;
        let mut paths = paths();
        let now = Instant::now();
        paths.send(address, CHECK, false, now).expect("opens");
        drop(listener.accept().await.expect("accept"));
        let deadline = now + Duration::from_secs(5);
        while paths.send(address, CHECK, false, now).is_ok() {
            assert!(Instant::now() < deadline, "the close goes unnoticed");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(paths.send(address, CHECK, false, now + REOPEN_AFTER / 2).is_err());
        paths.send(address, CHECK, false, now + REOPEN_AFTER).expect("opens again");
        listener.accept().await.expect("accept");
    }

    /// Ending the call ends its connections.
    #[tokio::test]
    async fn dropping_the_paths_closes_their_connections() {
        let (listener, address) = sfu().await;
        let mut paths = paths();
        paths.send(address, CHECK, false, Instant::now()).expect("opens");
        let (mut stream, _) = listener.accept().await.expect("accept");
        drop(paths);
        let mut rest = Vec::new();
        let closed = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut rest));
        closed.await.expect("closed in time").ok();
    }

    #[tokio::test]
    async fn a_connection_that_is_stuck_ends_with_the_paths() {
        // Accepts nothing and reads nothing, so what is written piles up.
        let (listener, address) = sfu().await;
        let mut paths = paths();
        let now = Instant::now();
        paths.send(address, CHECK, false, now).expect("opens");
        let task = paths.links.get(&address).expect("a link").task.clone();
        let big = vec![0x80; 60_000];
        let mut taken_at = Instant::now();
        while taken_at.elapsed() < Duration::from_millis(200) {
            if paths.send(address, &big, false, Instant::now()).is_ok() {
                taken_at = Instant::now();
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert!(!task.is_finished());
        drop(paths);
        let ended = async {
            while !task.is_finished() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(2), ended)
            .await
            .expect("it ends");
        drop(listener);
    }

    #[test]
    fn only_rtp_that_is_not_voice_is_video() {
        let voice = Some(111);
        assert!(is_video(&[0x80, 96, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0], voice));
        assert!(!is_video(&[0x80, 111, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0], voice));
        assert!(!is_video(CHECK, voice));
    }

    #[tokio::test]
    async fn tcp_is_not_tried_before_ice_has_begun() {
        let mut pc = create_peer_connection("tcp".to_owned());
        pc.local_address = Some("192.0.2.1:5000".parse().expect("an address"));
        pc.tcp_paths = Some(paths());
        let offered = |pc: &PeerConnectionInner| {
            pc.tcp_paths.as_ref().is_some_and(|paths| !paths.ours.is_empty())
        };
        let start = Instant::now();
        tend(&mut pc, start);
        tend(&mut pc, start + UDP_HEAD_START * 2);
        assert!(!offered(&pc), "no description is known yet");

        pc.dtls_initialized = true;
        tend(&mut pc, start + UDP_HEAD_START * 2);
        assert!(!offered(&pc), "UDP has its head start");
        tend(&mut pc, start + UDP_HEAD_START * 3);
        assert!(offered(&pc));
    }

    #[tokio::test]
    async fn what_comes_over_tcp_counts_as_hearing_the_sfu() {
        let mut pc = create_peer_connection("tcp".to_owned());
        let paths = paths();
        let heard = Heard {
            source: "192.0.2.1:7881".parse().expect("an address"),
            arrived: Instant::now(),
            packet: CHECK.to_vec(),
        };
        assert!(paths.heard_by.try_send(heard).is_ok());
        pc.tcp_paths = Some(paths);
        tend(&mut pc, Instant::now());
        assert_eq!(pc.recv_log_count, 1);
    }

    #[tokio::test]
    async fn another_ice_session_gets_connections_of_its_own() {
        let (_listener, address) = sfu().await;
        let mut pc = create_peer_connection("tcp".to_owned());
        pc.tcp_paths = Some(paths());
        let links = |pc: &mut PeerConnectionInner| {
            let paths = pc.tcp_paths.as_mut().expect("paths");
            paths.send(address, CHECK, false, Instant::now()).expect("sent");
            paths.links.len()
        };
        heed_restart(&mut pc, "v=0\r\na=ice-ufrag:one\r\n");
        assert_eq!(links(&mut pc), 1);
        heed_restart(&mut pc, "v=0\r\na=ice-ufrag:one\r\n");
        let left = |pc: &PeerConnectionInner| pc.tcp_paths.as_ref().expect("paths").links.len();
        assert_eq!(left(&pc), 1, "the same session keeps them");
        heed_restart(&mut pc, "v=0\r\na=ice-ufrag:two\r\n");
        assert_eq!(left(&pc), 0);
    }

    #[tokio::test]
    async fn a_new_address_is_where_tcp_goes_on_from() {
        let mut pc = create_peer_connection("tcp".to_owned());
        pc.local_address = Some("192.0.2.1:5000".parse().expect("an address"));
        pc.tcp_paths = Some(paths());
        let ours = |pc: &PeerConnectionInner| pc.tcp_paths.as_ref().expect("paths").ours.clone();
        follow_addresses(&mut pc);
        assert!(ours(&pc).is_empty(), "TCP was not needed so far");

        pc.tcp_paths.as_mut().expect("paths").ours = vec!["192.0.2.1:9".parse().expect("an address")];
        pc.local_address = Some("192.0.2.2:5000".parse().expect("an address"));
        follow_addresses(&mut pc);
        assert_eq!(ours(&pc), ["192.0.2.2:9".parse().expect("an address")]);
    }

    /// Keeps each write apart.
    #[derive(Clone, Default)]
    struct Writes(Arc<Mutex<Vec<usize>>>);

    impl AsyncWrite for Writes {
        fn poll_write(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            bytes: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            self.0.lock().expect("lock").push(bytes.len());
            Poll::Ready(Ok(bytes.len()))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn packets_that_wait_are_written_together_up_to_a_limit() {
        let (queue, waiting) = mpsc::channel(64);
        for _ in 0..40 {
            let outgoing = Outgoing {
                queued: Instant::now(),
                video: false,
                packet: vec![0x80; 998],
            };
            assert!(queue.try_send(outgoing).is_ok(), "room");
        }
        drop(queue);
        let writes = Writes::default();
        write_packets(writes.clone(), waiting).await.expect("written");
        assert_eq!(*writes.0.lock().expect("lock"), [17_000, 17_000, 6_000]);
    }

    #[cfg(any(target_os = "android", target_os = "linux"))]
    #[tokio::test]
    async fn the_kernel_is_asked_to_hold_little_back() {
        let (_listener, address) = sfu().await;
        let stream = tokio::net::TcpStream::connect(address).await.expect("connects");
        super::keep_little_unsent(&stream);
        let limit = socket2::SockRef::from(&stream).tcp_notsent_lowat();
        assert_eq!(limit.expect("a limit"), super::UNSENT);
    }
}
