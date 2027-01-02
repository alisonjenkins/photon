//! Media through a relay (TURN), for networks that let us reach a relay and not the SFU.
//!
//! `LiveKit` may list relays in its answer to a join. They tend to listen where even a strict
//! firewall lets a connection out, such as 443 over TLS. A relay gives us an address of its
//! own, sends what we give it from there, and passes on what arrives. ICE treats that address
//! as one more of ours, worse than any direct path.
//!
//! A relay costs its owner the call's traffic twice over, and us a detour, so none is asked
//! before [`DIRECT_HEAD_START`] has gone by without a path. By then TCP had its chance too
//! ([`crate::tcp_paths`]).
//!
//! What to say to a relay comes from `turn-client-proto`, which does no I/O. Each relay has a task
//! that does it, and what arrives waits in a queue as it does for a TCP connection.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use str0m::net::{Protocol, Receive, Transmit};
use str0m::{Candidate, Input};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;
use tracing::Instrument;
use turn_client_proto::api::{TurnClientApi, TurnConfig, TurnEvent, TurnPollRet, TurnRecvRet};
use turn_client_proto::client::TurnClient;
use turn_client_proto::stun::Instant as RelayTime;
use turn_client_proto::stun::agent::Transmit as RelayTransmit;
use turn_client_proto::tcp::TurnClientTcp;
use turn_client_proto::types::{TransportType, TurnCredentials};
use turn_client_proto::udp::TurnClientUdp;

use crate::livekit::trust::SfuTrust;
use crate::livekit::write_wake::WriteWake;
use crate::peer_connection::PeerConnectionInner;
use crate::tcp_paths::{
    OPEN_WITHIN, Outgoing, VIDEO_KEEPS, WAITING_PACKETS, WithoutPath, has_path, is_video,
    keep_little_unsent,
};

/// How long direct paths, over UDP and then TCP, have to themselves.
pub const DIRECT_HEAD_START: Duration = Duration::from_secs(2);

/// How long after starting with the relays they may be asked again, if all of them ended.
const ASK_AGAIN_AFTER: Duration = Duration::from_secs(5);

/// How long a relay may take to pass packets on to an address it was asked to, before it is
/// asked again.
const BIND_WITHIN: Duration = Duration::from_secs(2);

/// How many relays are used at most. An SFU lists one machine, by one or two ways in.
const MOST_RELAYS: usize = 4;

/// How much may wait to be written to a relay before no more is taken from the queue, where a
/// late packet can still be dropped.
const UNWRITTEN: usize = 16 * 1024;

/// How a relay is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayWay {
    Udp,
    Tcp,
    Tls,
}

/// A relay the SFU listed. Not `Debug`, as it holds a password.
#[derive(Clone, PartialEq, Eq)]
pub struct RelayServer {
    host: String,
    port: u16,
    way: RelayWay,
    username: String,
    password: String,
}

impl RelayServer {
    /// The relays among `servers`, the SFU's list, in its order.
    ///
    /// The others are STUN servers, which tell us our public address. A public SFU learns that
    /// from our first packet, so they are not asked.
    #[must_use]
    pub fn among(servers: &[livekit_protocol::IceServer]) -> Vec<Self> {
        servers
            .iter()
            .flat_map(|server| {
                server.urls.iter().filter_map(|url| {
                    let (host, port, way) = relay_address(url)?;
                    Some(Self {
                        host,
                        port,
                        way,
                        username: server.username.clone(),
                        password: server.credential.clone(),
                    })
                })
            })
            .take(MOST_RELAYS)
            .collect()
    }
}

/// Host, port and way in of a `turn:` or `turns:` address (RFC 7065).
fn relay_address(url: &str) -> Option<(String, u16, RelayWay)> {
    let (scheme, rest) = url.split_once(':')?;
    let (address, query) = rest.split_once('?').unwrap_or((rest, ""));
    let transport = query.split('&').find_map(|part| part.strip_prefix("transport="));
    let (way, usual_port) = match (scheme, transport) {
        ("turn", None | Some("udp")) => (RelayWay::Udp, 3478),
        ("turn", Some("tcp")) => (RelayWay::Tcp, 3478),
        ("turns", None | Some("tcp")) => (RelayWay::Tls, 5349),
        _ => return None,
    };
    let (host, port) = if let Some(rest) = address.strip_prefix('[') {
        let (host, port) = rest.split_once(']')?;
        (host, port.strip_prefix(':'))
    } else {
        address
            .split_once(':')
            .map_or((address, None), |(host, port)| (host, Some(port)))
    };
    if host.is_empty() {
        return None;
    }
    let port = port.map_or(Some(usual_port), |port| port.parse().ok())?;
    Some((host.to_owned(), port, way))
}

/// What a relay's task tells the connection's I/O loop.
enum Word {
    /// The relay gave us this address. What is sent from it goes to the queue.
    Ours(SocketAddr, mpsc::Sender<Addressed>),
    /// A packet came to our address `ours`.
    Heard {
        ours: SocketAddr,
        source: SocketAddr,
        arrived: Instant,
        packet: Vec<u8>,
    },
}

/// A packet to send, and where to.
type Addressed = (SocketAddr, Outgoing);

/// One relay in use, left when this is dropped.
struct Link {
    outgoing: mpsc::Sender<Addressed>,
    task: AbortHandle,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The relays of one peer connection.
pub struct RelayPaths {
    runtime: tokio::runtime::Handle,
    wake: Option<Arc<WriteWake>>,
    servers: Vec<RelayServer>,
    trust: SfuTrust,
    links: Vec<Link>,
    asked: Option<Instant>,
    /// Which link sends from each address a relay gave us.
    ours: HashMap<SocketAddr, mpsc::Sender<Addressed>>,
    /// The candidates made of those addresses.
    offered: Vec<Candidate>,
    words: mpsc::Receiver<Word>,
    words_by: mpsc::Sender<Word>,
    without_path: WithoutPath,
}

impl RelayPaths {
    /// Relays are used on `runtime`, and `wake` the I/O loop for what arrives. One reached over
    /// TLS has to have a certificate `trust` accepts.
    #[must_use]
    pub fn new(
        runtime: tokio::runtime::Handle,
        wake: Option<Arc<WriteWake>>,
        servers: Vec<RelayServer>,
        trust: SfuTrust,
    ) -> Self {
        let (words_by, words) = mpsc::channel(WAITING_PACKETS);
        Self {
            runtime,
            wake,
            servers,
            trust,
            links: Vec::new(),
            asked: None,
            ours: HashMap::new(),
            offered: Vec::new(),
            words,
            words_by,
            without_path: WithoutPath::default(),
        }
    }

    /// Whether it is time to ask the relays: the connection went [`DIRECT_HEAD_START`] without a
    /// path, and none of them is in use.
    fn due(&mut self, has_path: bool, now: Instant) -> bool {
        let lasted = self.without_path.lasted(has_path, now);
        let long_ago = |asked| now.saturating_duration_since(asked) >= ASK_AGAIN_AFTER;
        lasted >= DIRECT_HEAD_START
            && self.links.iter().all(|link| link.outgoing.is_closed())
            && self.asked.is_none_or(long_ago)
    }

    /// Ask every relay for an address.
    fn ask(&mut self, now: Instant) {
        self.asked = Some(now);
        self.links.clear();
        self.ours.clear();
        // What the relays used until now still had to say is lost with them.
        (self.words_by, self.words) = mpsc::channel(WAITING_PACKETS);
        for server in &self.servers {
            let (outgoing, queue) = mpsc::channel(WAITING_PACKETS);
            let task = self.runtime.spawn(
                use_relay(
                    server.clone(),
                    self.trust.clone(),
                    queue,
                    Ears {
                        words: self.words_by.clone(),
                        outgoing: outgoing.downgrade(),
                        wake: self.wake.clone(),
                    },
                )
                .instrument(tracing::Span::current()),
            );
            self.links.push(Link {
                outgoing,
                task: task.abort_handle(),
            });
        }
    }
}

/// What passes a relay's words on to the I/O loop.
struct Ears {
    words: mpsc::Sender<Word>,
    outgoing: mpsc::WeakSender<Addressed>,
    wake: Option<Arc<WriteWake>>,
}

impl Ears {
    /// A word there is no room for is lost, as a datagram would be.
    fn tell(&self, word: Word) {
        if self.words.try_send(word).is_ok()
            && let Some(wake) = &self.wake
        {
            wake.ring();
        }
    }
}

/// Use `server` until it, or the connection, ends. Its name is logged and its password is not.
async fn use_relay(
    server: RelayServer,
    trust: SfuTrust,
    queue: mpsc::Receiver<Addressed>,
    ears: Ears,
) {
    let (host, port, way) = (server.host.clone(), server.port, server.way);
    tracing::info!(%host, port, ?way, "asking a relay for an address");
    match reach_and_carry(server, trust, queue, ears).await {
        Ok(()) => tracing::info!(%host, port, ?way, "a relay ended the connection"),
        Err(error) => tracing::warn!(%host, port, ?way, %error, "a relay cannot be used"),
    }
}

async fn reach_and_carry(
    server: RelayServer,
    trust: SfuTrust,
    queue: mpsc::Receiver<Addressed>,
    ears: Ears,
) -> std::io::Result<()> {
    let config = TurnConfig::new(TurnCredentials::new(&server.username, &server.password));
    let address = (server.host.as_str(), server.port);
    if server.way == RelayWay::Udp {
        let to = first_address(address).await?;
        let socket = UdpSocket::bind(if to.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).await?;
        socket.connect(to).await?;
        let client = TurnClientUdp::allocate(socket.local_addr()?, to, config);
        let socket = Arc::new(socket);
        let wire = (Reader::<TcpStream>::Datagrams(Arc::clone(&socket)), Writer::<TcpStream>::Datagrams(socket));
        return carry(Relay::new(client.into(), ears), wire, queue).await;
    }

    let stream = tokio::time::timeout(OPEN_WITHIN, TcpStream::connect(address)).await??;
    stream.set_nodelay(true)?;
    keep_little_unsent(&stream);
    let client = TurnClientTcp::allocate(stream.local_addr()?, stream.peer_addr()?, config);
    let relay = Relay::new(client.into(), ears);
    if server.way == RelayWay::Tls {
        let name = ServerName::try_from(server.host).map_err(std::io::Error::other)?;
        let config = trust.tls().map_err(std::io::Error::other)?;
        let connecting = tokio_rustls::TlsConnector::from(config).connect(name, stream);
        let stream = tokio::time::timeout(OPEN_WITHIN, connecting).await??;
        let (read, write) = tokio::io::split(stream);
        carry(relay, (Reader::Stream(read), Writer::Stream(write)), queue).await
    } else {
        let (read, write) = stream.into_split();
        carry(relay, (Reader::Stream(read), Writer::Stream(write)), queue).await
    }
}

async fn first_address(address: (&str, u16)) -> std::io::Result<SocketAddr> {
    let mut found = tokio::time::timeout(OPEN_WITHIN, tokio::net::lookup_host(address)).await??;
    found
        .next()
        .ok_or_else(|| std::io::ErrorKind::AddrNotAvailable.into())
}

enum Reader<R> {
    Datagrams(Arc<UdpSocket>),
    Stream(R),
}

impl<R: AsyncRead + Unpin> Reader<R> {
    /// Nothing read is the end, of a stream.
    async fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<Option<usize>> {
        match self {
            Self::Datagrams(socket) => socket.recv(buffer).await.map(Some),
            Self::Stream(stream) => Ok(Some(stream.read(buffer).await?).filter(|read| *read > 0)),
        }
    }
}

enum Writer<W> {
    Datagrams(Arc<UdpSocket>),
    Stream(W),
}

/// What is to be written to a relay.
#[derive(Default)]
struct Unwritten {
    packets: VecDeque<Vec<u8>>,
    /// How much of the first is written.
    written: usize,
    bytes: usize,
    /// Whether a stream may hold back what was written to it.
    held_back: bool,
}

impl Unwritten {
    fn push(&mut self, packet: Vec<u8>) {
        self.bytes = self.bytes.saturating_add(packet.len());
        self.packets.push_back(packet);
    }

    fn wrote(&mut self, len: usize) {
        self.held_back = true;
        self.bytes = self.bytes.saturating_sub(len);
        self.written = self.written.saturating_add(len);
        if self.packets.front().is_some_and(|packet| self.written >= packet.len()) {
            self.packets.pop_front();
            self.written = 0;
        }
    }

    const fn is_done(&self) -> bool {
        self.packets.is_empty() && !self.held_back
    }
}

impl<W: AsyncWrite + Unpin> Writer<W> {
    /// Write some of `unwritten`. Nothing is lost if this is given up half way.
    async fn write(&mut self, unwritten: &mut Unwritten) -> std::io::Result<()> {
        let next = unwritten
            .packets
            .front()
            .and_then(|packet| packet.get(unwritten.written..));
        match (self, next) {
            (Self::Datagrams(socket), Some(packet)) => {
                // One datagram that cannot be sent is a lost one.
                if let Err(error) = socket.send(packet).await {
                    tracing::debug!(%error, "not sent to a relay");
                }
                let len = packet.len();
                unwritten.wrote(len);
            }
            (Self::Stream(stream), Some(packet)) => {
                let len = stream.write(packet).await?;
                if len == 0 {
                    return Err(std::io::ErrorKind::WriteZero.into());
                }
                unwritten.wrote(len);
            }
            (Self::Datagrams(_), None) => unwritten.held_back = false,
            (Self::Stream(stream), None) => {
                stream.flush().await?;
                unwritten.held_back = false;
            }
        }
        Ok(())
    }
}

/// Carry packets to and from `relay`, until either end is gone.
async fn carry<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    mut relay: Relay,
    (mut reader, mut writer): (Reader<R>, Writer<W>),
    mut queue: mpsc::Receiver<Addressed>,
) -> std::io::Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    let mut unwritten = Unwritten::default();
    loop {
        let Some(next) = relay.turn(&mut unwritten) else {
            return Err(std::io::Error::other("it refused, or stopped answering"));
        };
        tokio::select! {
            read = reader.read(&mut buffer) => {
                let Some(packet) = read?.and_then(|len| buffer.get(..len)) else {
                    return Ok(());
                };
                relay.hear(packet);
            }
            wrote = writer.write(&mut unwritten), if !unwritten.is_done() => wrote?,
            outgoing = queue.recv(), if unwritten.bytes < UNWRITTEN => {
                let Some((to, outgoing)) = outgoing else {
                    return Ok(());
                };
                if !(outgoing.video && outgoing.queued.elapsed() > VIDEO_KEEPS) {
                    relay.pass_on(to, &outgoing.packet, &mut unwritten);
                }
            }
            () = tokio::time::sleep_until(next.into()) => {}
        }
    }
}

/// What is said to one relay and heard from it, without the I/O.
struct Relay {
    client: TurnClient,
    /// What the client's clock counts from.
    started: Instant,
    ours: Option<SocketAddr>,
    /// When the relay was asked to pass packets on to each address.
    bound: HashMap<SocketAddr, Instant>,
    ears: Ears,
}

impl Relay {
    fn new(client: TurnClient, ears: Ears) -> Self {
        Self {
            client,
            started: Instant::now(),
            ours: None,
            bound: HashMap::new(),
            ears,
        }
    }

    fn now(&self) -> RelayTime {
        RelayTime::from_std(self.started)
    }

    /// Queue what the client has to say, and return when to ask it again. `None` is the end.
    fn turn(&mut self, unwritten: &mut Unwritten) -> Option<Instant> {
        let next = match self.client.poll(self.now()) {
            TurnPollRet::WaitUntil(next) => next.to_std(self.started),
            TurnPollRet::Closed => return None,
            // Of connections from the relay to others over TCP, which are not asked for.
            TurnPollRet::AllocateTcpSocket { .. } | TurnPollRet::TcpClose { .. } => Instant::now(),
        };
        while let Some(event) = self.client.poll_event() {
            match event {
                TurnEvent::AllocationCreated(_, ours) => {
                    tracing::info!(%ours, "a relay gave us an address");
                    self.ours = Some(ours);
                    if let Some(queue) = self.ears.outgoing.upgrade() {
                        self.ears.tell(Word::Ours(ours, queue));
                    }
                }
                TurnEvent::AllocationCreateFailed(_) => return None,
                TurnEvent::ChannelCreateFailed(_, to) => {
                    tracing::warn!(%to, "a relay does not pass packets on to the SFU");
                }
                _ => {}
            }
        }
        while let Some(transmit) = self.client.poll_transmit(self.now()) {
            unwritten.push(transmit.data.to_vec());
        }
        Some(next)
    }

    fn hear(&mut self, packet: &[u8]) {
        let (relay, here) = (self.client.remote_addr(), self.client.local_addr());
        let transmit = RelayTransmit::new(packet, self.client.transport(), relay, here);
        if let TurnRecvRet::PeerData(data) = self.client.recv(transmit, self.now()) {
            self.tell_heard(data.peer, data.data().to_vec());
        }
        while let Some(data) = self.client.poll_recv(self.now()) {
            self.tell_heard(data.peer, data.data().to_vec());
        }
    }

    fn tell_heard(&self, source: SocketAddr, packet: Vec<u8>) {
        if let Some(ours) = self.ours {
            self.ears.tell(Word::Heard {
                ours,
                source,
                arrived: Instant::now(),
                packet,
            });
        }
    }

    /// Have the relay send `packet` to `to`. The first ones, until the relay agreed to, are
    /// lost; they are ICE checks, which are repeated.
    fn pass_on(&mut self, to: SocketAddr, packet: &[u8], unwritten: &mut Unwritten) {
        let now = self.now();
        if self.client.have_permission(TransportType::Udp, to.ip()) {
            match self.client.send_to(TransportType::Udp, to, packet, now) {
                Ok(Some(transmit)) => unwritten.push(transmit.build().data),
                Ok(None) => {}
                Err(error) => tracing::debug!(%to, %error, "not sent through a relay"),
            }
        }
        let asked = self.bound.get(&to);
        if asked.is_none_or(|asked| asked.elapsed() > BIND_WITHIN) {
            self.bound.insert(to, Instant::now());
            // Refused when the channel is there already, which is what was wanted.
            if let Err(error) = self.client.bind_channel(TransportType::Udp, to, now) {
                tracing::trace!(%to, %error, "no new channel");
            }
        }
    }
}

/// Carry `transmit` if it is from an address a relay gave us. Returns whether it is.
pub(crate) fn send(pc: &PeerConnectionInner, transmit: &Transmit) -> bool {
    let video = is_video(&transmit.contents, pc.audio_pt);
    let Some(link) = pc
        .relay_paths
        .as_ref()
        .and_then(|paths| paths.ours.get(&transmit.source))
    else {
        return false;
    };
    let outgoing = Outgoing {
        queued: Instant::now(),
        video,
        packet: transmit.contents.to_vec(),
    };
    // What there is no room for is lost, as a datagram would be.
    if link.try_send((transmit.destination, outgoing)).is_err() {
        tracing::debug!(pc_id = %pc.id, to = %transmit.destination, "no room for a packet to a relay");
    }
    true
}

/// Look after the connection's relays, once for each turn of its I/O loop: hand over what
/// arrived through them, and ask them for an address if the direct paths had their chance.
pub(crate) fn tend(pc: &mut PeerConnectionInner, now: Instant) {
    let Some(mut paths) = pc.relay_paths.take() else {
        return;
    };
    while let Ok(word) = paths.words.try_recv() {
        match word {
            Word::Ours(ours, queue) => {
                paths.offered.extend(offer_candidate(pc, ours));
                paths.ours.insert(ours, queue);
            }
            Word::Heard { ours, source, arrived, packet } => {
                hand_over(pc, ours, source, arrived, &packet);
            }
        }
    }
    if paths.due(has_path(pc), now) {
        ask_anew(pc, &mut paths, now);
    }
    pc.relay_paths = Some(paths);
}

/// Go on from the addresses this machine has now. A relay knows us by the one it was asked from,
/// so those in use are asked again.
pub(crate) fn follow_addresses(pc: &mut PeerConnectionInner, now: Instant) {
    let Some(mut paths) = pc.relay_paths.take() else {
        return;
    };
    if !paths.links.is_empty() {
        ask_anew(pc, &mut paths, now);
    }
    pc.relay_paths = Some(paths);
}

/// Ask every relay for an address, in place of those they gave us before.
fn ask_anew(pc: &mut PeerConnectionInner, paths: &mut RelayPaths, now: Instant) {
    for gone in paths.offered.drain(..) {
        pc.rtc.direct_api().invalidate_candidate(&gone);
    }
    paths.ask(now);
}

fn hand_over(
    pc: &mut PeerConnectionInner,
    destination: SocketAddr,
    source: SocketAddr,
    arrived: Instant,
    packet: &[u8],
) {
    // The SFU is there as much as if it had sent a datagram (livekit/media_silence.rs).
    pc.recv_log_count = pc.recv_log_count.saturating_add(1);
    let contents = match packet.try_into() {
        Ok(contents) => contents,
        Err(error) => {
            tracing::debug!(pc_id = %pc.id, ?error, "dropped an unknown packet from a relay");
            return;
        }
    };
    let receive = Receive {
        proto: Protocol::Udp,
        source,
        destination,
        contents,
    };
    if let Err(error) = pc.rtc.handle_input(Input::Receive(arrived, receive)) {
        tracing::debug!(pc_id = %pc.id, %error, "the connection refused a packet from a relay");
    }
}

/// Let ICE use `ours`. The SFU need not be told: it learns the address from our first check.
fn offer_candidate(pc: &mut PeerConnectionInner, ours: SocketAddr) -> Option<Candidate> {
    let here = pc.local_address.unwrap_or(ours);
    match Candidate::relayed(ours, here, Protocol::Udp) {
        Ok(candidate) => pc.rtc.add_local_candidate(candidate).cloned(),
        Err(error) => {
            tracing::warn!(pc_id = %pc.id, %ours, %error, "a relay's address is of no use");
            None
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::arithmetic_side_effects)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        ASK_AGAIN_AFTER, DIRECT_HEAD_START, MOST_RELAYS, RelayPaths, RelayServer, RelayWay,
        Unwritten, Word, follow_addresses, relay_address, tend,
    };
    use crate::livekit::SfuTrust;
    use crate::peer_connection::create_peer_connection;

    fn just_before(time: Duration) -> Duration {
        time.saturating_sub(Duration::from_millis(1))
    }

    fn listed(urls: &[&str]) -> Vec<RelayServer> {
        RelayServer::among(&[livekit_protocol::IceServer {
            urls: urls.iter().map(|url| (*url).to_owned()).collect(),
            username: "somebody".to_owned(),
            credential: "secret".to_owned(),
        }])
    }

    #[test]
    fn relays_are_read_from_their_addresses() {
        let read = |url| relay_address(url).expect(url);
        for (url, host, port, way) in [
            ("turn:192.0.2.1:3479?transport=udp", "192.0.2.1", 3479, RelayWay::Udp),
            ("turns:turn.photon.test:443?transport=tcp", "turn.photon.test", 443, RelayWay::Tls),
            ("turn:turn.photon.test:80?transport=tcp", "turn.photon.test", 80, RelayWay::Tcp),
            ("turn:[2001:db8::1]:3479?transport=udp", "2001:db8::1", 3479, RelayWay::Udp),
            ("turn:[2001:db8::1]", "2001:db8::1", 3478, RelayWay::Udp),
            ("turn:turn.photon.test", "turn.photon.test", 3478, RelayWay::Udp),
            ("turns:turn.photon.test", "turn.photon.test", 5349, RelayWay::Tls),
        ] {
            assert_eq!(read(url), (host.to_owned(), port, way), "{url}");
        }
    }

    #[test]
    fn what_is_no_relay_we_can_use_is_left_out() {
        for url in [
            "stun:stun.photon.test:19302",
            "turns:turn.photon.test:443?transport=udp",
            "turn:turn.photon.test:no",
            "turn::3478",
            "turn:[2001:db8::1",
            "",
        ] {
            assert_eq!(relay_address(url), None, "{url}");
        }
        assert!(listed(&["stun:stun.photon.test:19302"]).is_empty());
    }

    #[test]
    fn a_long_list_is_not_used_whole() {
        assert_eq!(listed(&["turn:turn.photon.test"; MOST_RELAYS + 3]).len(), MOST_RELAYS);
    }

    #[tokio::test]
    async fn relays_wait_for_the_direct_paths_and_are_not_asked_twice() {
        let runtime = tokio::runtime::Handle::current();
        // Nothing listens there, so the relay ends at once.
        let servers = listed(&["turn:127.0.0.1:1?transport=tcp"]);
        let mut paths = RelayPaths::new(runtime, None, servers, SfuTrust::default());
        let start = Instant::now();
        assert!(!paths.due(false, start));
        assert!(!paths.due(false, start + just_before(DIRECT_HEAD_START)));
        assert!(!paths.due(true, start + DIRECT_HEAD_START));
        assert!(!paths.due(false, start + DIRECT_HEAD_START));
        let now = start + DIRECT_HEAD_START * 2;
        assert!(paths.due(false, now));

        paths.ask(now);
        assert!(!paths.due(false, now + ASK_AGAIN_AFTER), "it is in use");
        for link in &paths.links {
            link.outgoing.closed().await;
        }
        assert!(!paths.due(false, now + just_before(ASK_AGAIN_AFTER)));
        assert!(paths.due(false, now + ASK_AGAIN_AFTER));
        assert!(!paths.due(true, now + ASK_AGAIN_AFTER));
    }

    async fn a_silent_relay(way: &str) -> (tokio::net::TcpListener, RelayPaths) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("address");
        let servers = listed(&[&format!("{way}:{address}?transport=tcp")]);
        let runtime = tokio::runtime::Handle::current();
        let mut paths = RelayPaths::new(runtime, None, servers, SfuTrust::default());
        paths.ask(Instant::now());
        (listener, paths)
    }

    #[tokio::test]
    async fn a_relay_that_hangs_up_is_no_longer_used() {
        let (listener, paths) = a_silent_relay("turn").await;
        drop(listener.accept().await.expect("it connects"));
        let link = paths.links.first().expect("a link");
        tokio::time::timeout(Duration::from_secs(2), link.outgoing.closed())
            .await
            .expect("it ends");
    }

    #[tokio::test]
    async fn a_relay_that_never_answers_is_left_with_the_paths() {
        let (listener, paths) = a_silent_relay("turns").await;
        let _stream = listener.accept().await.expect("it connects");
        let task = paths.links.first().expect("a link").task.clone();
        assert!(!task.is_finished());
        drop(paths);
        let ended = async {
            while !task.is_finished() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(2), ended)
            .await
            .expect("it does not wait for the relay");
    }

    #[tokio::test]
    async fn relays_in_use_are_asked_again_from_a_new_address() {
        let (listener, paths) = a_silent_relay("turn").await;
        let _old = listener.accept().await.expect("it connects");
        let mut pc = create_peer_connection("relay".to_owned());
        let given = "198.51.100.9:50000".parse().expect("address");
        let queue = paths.links.first().expect("a link").outgoing.clone();
        paths.words_by.try_send(Word::Ours(given, queue)).expect("room");
        pc.relay_paths = Some(paths);
        tend(&mut pc, Instant::now());
        let offered = pc.relay_paths.as_ref().expect("paths").offered.clone();
        let old = offered.first().expect("a candidate");

        pc.local_address = "192.0.2.1:5000".parse().ok();
        let moved = crate::peer_connection::follow_addresses(&mut pc, "192.0.2.2".parse().ok(), None);
        assert!(moved);
        tokio::time::timeout(Duration::from_secs(2), listener.accept())
            .await
            .expect("it is asked again")
            .expect("it connects");
        let paths = pc.relay_paths.as_ref().expect("paths");
        assert!(paths.ours.is_empty() && paths.offered.is_empty());
        assert!(!pc.rtc.direct_api().invalidate_candidate(old), "ICE has let go of it already");
    }

    #[tokio::test]
    async fn a_new_address_is_no_reason_to_start_using_relays() {
        let servers = listed(&["turn:127.0.0.1:1?transport=tcp"]);
        let runtime = tokio::runtime::Handle::current();
        let mut pc = create_peer_connection("relay".to_owned());
        pc.relay_paths = Some(RelayPaths::new(runtime, None, servers, SfuTrust::default()));
        follow_addresses(&mut pc, Instant::now());
        assert!(pc.relay_paths.as_ref().expect("paths").links.is_empty());
    }

    #[test]
    fn what_was_half_written_is_written_on_from_there() {
        let mut unwritten = Unwritten::default();
        assert!(unwritten.is_done());
        unwritten.push(vec![1; 10]);
        unwritten.push(vec![2; 5]);
        assert!(!unwritten.is_done());
        assert_eq!(unwritten.bytes, 15);
        unwritten.wrote(4);
        assert_eq!((unwritten.packets.len(), unwritten.written, unwritten.bytes), (2, 4, 11));
        unwritten.wrote(6);
        assert_eq!((unwritten.packets.len(), unwritten.written, unwritten.bytes), (1, 0, 5));
        unwritten.wrote(5);
        assert!(unwritten.packets.is_empty());
        assert!(!unwritten.is_done(), "a stream may hold it back until it is flushed");
    }
}
