//! A connection straight between two computers, for files that go to nobody else: one str0m
//! `Rtc` with a data channel and no media, on a UDP socket for each address of this computer.
//!
//! No address is trickled: each side looks for its own first, so that one text each way is
//! enough. There is no relay, so two computers that both sit behind strict routers do not find
//! each other.

use std::net::IpAddr;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use photon_platform::BoxFuture;
use photon_platform::direct_link::Answered;
use photon_platform::direct_link::DirectLink;
use photon_platform::direct_link::DirectLinks;
use photon_platform::direct_link::LARGEST_PIECE;
use photon_platform::direct_link::MOST_WAITING;
use photon_platform::direct_link::NoLink;
use photon_platform::direct_link::Piece;
use photon_platform::direct_link::TakeAnswer;
use str0m::Candidate;
use str0m::Event;
use str0m::IceConnectionState;
use str0m::Input;
use str0m::Output;
use str0m::Rtc;
use str0m::RtcConfig;
use str0m::change::SdpAnswer;
use str0m::change::SdpOffer;
use str0m::channel::ChannelId;
use str0m::net::Protocol;
use str0m::net::Receive;
use tokio::net::UdpSocket;
use tokio::sync::Mutex;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::peer_connection::local_host_addresses;
use crate::stun::build_binding_request;
use crate::stun::generate_transaction_id;
use crate::stun::parse_binding_response;

/// The most addresses of this computer that are tried.
const MOST_ADDRESSES: usize = 8;
/// The most addresses of the other computer that are tried, so that its word does not make this
/// one knock at many doors.
const MOST_CANDIDATES: usize = 24;
/// The most servers asked how the internet sees this computer.
const MOST_SERVERS: usize = 3;
/// The longest text of an offer or an answer that is read.
const LONGEST_WORDS: usize = 32 * 1024;
/// How long until a server is asked again.
const ASK_AGAIN: Duration = Duration::from_millis(400);
/// How long a server has to answer.
const SERVER_TIME: Duration = Duration::from_millis(1500);
/// How long the computers have to find each other.
const CONNECT_TIME: Duration = Duration::from_secs(30);
/// How long what was sent last has to arrive once nobody holds the link.
const LAST_TIME: Duration = Duration::from_secs(10);
/// How long the other side has to hear that the link ends.
const GOODBYE_TIME: Duration = Duration::from_secs(1);
/// What may be on its way at once: enough for a fast line with a long way to go.
const ON_THE_WAY: usize = 2 * 1024 * 1024;
/// How long a socket rests that has an error to report.
const REST: Duration = Duration::from_millis(10);
/// The longest the loop sleeps.
const TICK: Duration = Duration::from_millis(100);
/// Datagrams read but not looked at yet, for all sockets.
const DATAGRAMS: usize = 1024;

/// Makes connections over UDP.
#[derive(Debug, Clone, Default)]
pub struct DirectConnections {
    /// The addresses to use in place of this computer's own.
    addresses: Option<Vec<IpAddr>>,
}

impl DirectConnections {
    /// Connections from these `addresses` alone.
    #[must_use]
    pub const fn from_addresses(addresses: Vec<IpAddr>) -> Self {
        Self {
            addresses: Some(addresses),
        }
    }

    async fn gather(&self, servers: &[String]) -> Result<Gathered, NoLink> {
        let addresses = self.addresses.clone().unwrap_or_else(local_host_addresses);
        let sockets = open_sockets(&addresses).await;
        if sockets.is_empty() {
            tracing::warn!("no address to connect from");
            return Err(NoLink);
        }
        let mut rtc = RtcConfig::new()
            .clear_codecs()
            .set_sctp_max_buffered_amount(ON_THE_WAY)
            .set_sctp_max_message_size(u32::try_from(LARGEST_PIECE).unwrap_or(u32::MAX))
            .build(Instant::now());
        rtc.handle_input(Input::Timeout(Instant::now()))
            .map_err(failed)?;
        let seen = seen_from_outside(&sockets, servers).await;
        let hosts = sockets.iter().map(|(at, _)| Candidate::host(*at, "udp"));
        let outside = seen
            .iter()
            .map(|(outside, at)| Candidate::server_reflexive(*outside, *at, "udp"));
        for candidate in hosts.chain(outside).flatten() {
            rtc.add_local_candidate(candidate);
        }
        tracing::info!(own = sockets.len(), outside = seen.len(), "addresses found");
        Ok(Gathered { rtc, sockets })
    }
}

impl DirectLinks for DirectConnections {
    fn offer(&self, servers: Vec<String>) -> BoxFuture<'_, Result<(String, TakeAnswer), NoLink>> {
        Box::pin(async move {
            let mut gathered = self.gather(&servers).await?;
            let mut change = gathered.rtc.sdp_api();
            change.add_channel("file".to_owned());
            let (offer, pending) = change.apply().ok_or(NoLink)?;
            let take: TakeAnswer = Box::new(move |answer| {
                let answer = SdpAnswer::from_sdp_string(&careful(&answer)?).map_err(failed)?;
                gathered
                    .rtc
                    .sdp_api()
                    .accept_answer(pending, answer)
                    .map_err(failed)?;
                Ok(gathered.start())
            });
            Ok((offer.to_sdp_string(), take))
        })
    }

    fn answer(
        &self,
        offer: String,
        servers: Vec<String>,
    ) -> BoxFuture<'_, Result<Answered, NoLink>> {
        Box::pin(async move {
            let offer = SdpOffer::from_sdp_string(&careful(&offer)?).map_err(failed)?;
            let mut gathered = self.gather(&servers).await?;
            let answer = gathered
                .rtc
                .sdp_api()
                .accept_offer(offer)
                .map_err(failed)?;
            Ok((answer.to_sdp_string(), gathered.start()))
        })
    }
}

fn failed(error: impl std::fmt::Display) -> NoLink {
    // It may name an address, so it is only for whoever looks for a fault.
    tracing::debug!(%error, "no direct connection");
    NoLink
}

/// The other side's words without the addresses this computer should not knock at: its own,
/// everybody's, and more than a few.
fn careful(words: &str) -> Result<String, NoLink> {
    if words.len() > LONGEST_WORDS {
        return Err(NoLink);
    }
    let mut candidates = 0_usize;
    let mut kept = String::with_capacity(words.len());
    for line in words.lines() {
        if line.starts_with("a=candidate:") {
            if candidates >= MOST_CANDIDATES || !may_be_tried(line) {
                continue;
            }
            candidates = candidates.saturating_add(1);
        }
        kept.push_str(line);
        kept.push_str("\r\n");
    }
    Ok(kept)
}

fn may_be_tried(candidate: &str) -> bool {
    // a=candidate:<foundation> <component> <transport> <priority> <address> <port> typ <type>
    let mut fields = candidate.split_whitespace();
    let udp = fields
        .nth(2)
        .is_some_and(|transport| transport.eq_ignore_ascii_case("udp"));
    let address = fields.nth(1).and_then(|address| address.parse().ok());
    udp && address.is_some_and(|address: IpAddr| {
        let address = address.to_canonical();
        let to_all = matches!(address, IpAddr::V4(address) if address.is_broadcast());
        !(address.is_unspecified() || address.is_multicast() || to_all)
            && (cfg!(test) || !address.is_loopback())
    })
}

type Socket = (SocketAddr, Arc<UdpSocket>);

async fn open_sockets(addresses: &[IpAddr]) -> Vec<Socket> {
    let mut sockets = Vec::new();
    for address in addresses.iter().take(MOST_ADDRESSES) {
        let Ok(socket) = UdpSocket::bind(SocketAddr::new(*address, 0)).await else {
            continue;
        };
        if let Ok(at) = socket.local_addr() {
            sockets.push((at, Arc::new(socket)));
        }
    }
    sockets
}

/// How the internet sees each of `sockets`, as (address there, address here).
async fn seen_from_outside(
    sockets: &[Socket],
    servers: &[String],
) -> Vec<(SocketAddr, SocketAddr)> {
    let mut asked = Vec::new();
    for server in servers.iter().filter_map(|server| host_of(server)) {
        if asked.len() >= MOST_SERVERS {
            break;
        }
        let found = tokio::time::timeout(SERVER_TIME, tokio::net::lookup_host(server)).await;
        if let Ok(Ok(found)) = found {
            asked.extend(found);
        }
    }
    asked.dedup();
    let asking = sockets.iter().map(|(at, socket)| {
        let servers: Vec<_> = asked
            .iter()
            .filter(|server| server.is_ipv4() == at.is_ipv4())
            .take(MOST_SERVERS)
            .collect();
        async move {
            if servers.is_empty() {
                return None;
            }
            let seen = tokio::time::timeout(SERVER_TIME, ask(socket, &servers)).await;
            let seen = seen.ok().flatten()?;
            (seen != *at).then_some((seen, *at))
        }
    });
    let seen = futures_util::future::join_all(asking).await;
    seen.into_iter().flatten().collect()
}

/// `host:port` of a `stun:` or `turn:` address that is reached over UDP.
fn host_of(server: &str) -> Option<String> {
    let rest = server
        .strip_prefix("stun:")
        .or_else(|| server.strip_prefix("turn:"))?;
    let (host, how) = rest.split_once('?').unwrap_or((rest, ""));
    if how.contains("transport=tcp") {
        return None;
    }
    let has_port = host
        .rsplit_once(':')
        .is_some_and(|(_, port)| port.parse::<u16>().is_ok());
    Some(if has_port {
        host.to_owned()
    } else {
        format!("{host}:3478")
    })
}

/// Asks `servers` until one says from where the question came.
async fn ask(socket: &UdpSocket, servers: &[&SocketAddr]) -> Option<SocketAddr> {
    let id = generate_transaction_id();
    let question = build_binding_request(&id);
    let mut answer = [0_u8; 512];
    loop {
        for server in servers {
            // One that cannot be reached does not answer either.
            let _ = socket.send_to(&question, server).await;
        }
        let wait = tokio::time::timeout(ASK_AGAIN, async {
            loop {
                let (len, _) = socket.recv_from(&mut answer).await.ok()?;
                let seen = parse_binding_response(answer.get(..len)?, &id);
                if seen.is_some() {
                    return seen;
                }
            }
        });
        if let Ok(seen) = wait.await {
            return seen;
        }
    }
}

struct Gathered {
    rtc: Rtc,
    sockets: Vec<Socket>,
}

impl Gathered {
    fn start(self) -> Arc<dyn DirectLink> {
        let (out, to_send) = mpsc::channel(8);
        let (arrived, incoming) = mpsc::channel(MOST_WAITING);
        let running = Running {
            rtc: self.rtc,
            sockets: self.sockets,
            channel: None,
            waiting: None,
            to_send,
            arrived,
            since: Instant::now(),
            ending: false,
        };
        tokio::spawn(running.run());
        Arc::new(Link {
            out,
            incoming: Mutex::new(incoming),
        })
    }
}

struct Link {
    out: mpsc::Sender<Piece>,
    incoming: Mutex<mpsc::Receiver<Piece>>,
}

impl DirectLink for Link {
    fn send(&self, piece: Piece) -> BoxFuture<'_, Result<(), NoLink>> {
        Box::pin(async move { self.out.send(piece).await.map_err(|_| NoLink) })
    }

    fn next(&self) -> BoxFuture<'_, Option<Piece>> {
        Box::pin(async move { self.incoming.lock().await.recv().await })
    }
}

struct Datagram {
    data: Vec<u8>,
    from: SocketAddr,
    at: SocketAddr,
}

struct Running {
    rtc: Rtc,
    sockets: Vec<Socket>,
    channel: Option<ChannelId>,
    /// A piece the connection had no room for yet.
    waiting: Option<Piece>,
    to_send: mpsc::Receiver<Piece>,
    arrived: mpsc::Sender<Piece>,
    since: Instant,
    /// This side is ending it.
    ending: bool,
}

/// Why the loop ended, for the log.
type End = &'static str;

impl Running {
    async fn run(mut self) {
        let (read, mut datagrams) = mpsc::channel(DATAGRAMS);
        let readers: Vec<_> = self
            .sockets
            .iter()
            .map(|(at, socket)| read_socket(*at, Arc::clone(socket), read.clone()))
            .collect();
        drop(read);
        let mut dropped_at = None;
        let why = loop {
            let deadline = match self.pump().await {
                Ok(deadline) => deadline,
                Err(why) => break why,
            };
            let now = Instant::now();
            if self.channel.is_none() && now.duration_since(self.since) > CONNECT_TIME {
                break "the computers did not find each other";
            }
            if let Some(dropped_at) = dropped_at
                && (self.is_empty() || now.duration_since(dropped_at) > LAST_TIME)
            {
                break "done";
            }
            let wait = deadline.saturating_duration_since(now).min(TICK);
            let may_send = self.channel.is_some() && self.waiting.is_none() && dropped_at.is_none();
            tokio::select! {
                Some(datagram) = datagrams.recv() => self.receive(&datagram),
                piece = self.to_send.recv(), if may_send => match piece {
                    Some(piece) => self.waiting = Some(piece),
                    None => dropped_at = Some(Instant::now()),
                },
                () = tokio::time::sleep(wait) => {
                    if self.channel.is_none() && self.arrived.is_closed() {
                        break "given up";
                    }
                }
            }
        };
        tracing::info!(why, "direct connection ended");
        self.say_goodbye(&mut datagrams).await;
        for reader in readers {
            reader.abort();
        }
    }

    /// Tells the other side, which would else notice only some seconds later.
    async fn say_goodbye(&mut self, datagrams: &mut mpsc::Receiver<Datagram>) {
        self.waiting = None;
        self.ending = true;
        if let Some(channel) = self.channel {
            self.rtc.direct_api().close_data_channel(channel);
            let last = async {
                while self.pump().await.is_ok() {
                    let Some(datagram) = datagrams.recv().await else {
                        return;
                    };
                    self.receive(&datagram);
                }
            };
            // It is over after that whether they heard it or not.
            let _ = tokio::time::timeout(GOODBYE_TIME, last).await;
        }
        self.rtc.disconnect();
    }

    /// Whether everything sent has arrived.
    fn is_empty(&mut self) -> bool {
        let sent = self
            .channel
            .and_then(|channel| self.rtc.channel(channel))
            .is_none_or(|mut channel| channel.buffered_amount() == 0);
        self.waiting.is_none() && sent
    }

    fn receive(&mut self, datagram: &Datagram) {
        let Ok(contents) = datagram.data.as_slice().try_into() else {
            return;
        };
        let input = Input::Receive(
            Instant::now(),
            Receive {
                proto: Protocol::Udp,
                source: datagram.from,
                destination: datagram.at,
                contents,
            },
        );
        if let Err(error) = self.rtc.handle_input(input) {
            tracing::debug!(%error, "datagram refused");
        }
    }

    /// Writes the piece that waits, if there is room for it.
    fn write(&mut self) -> Result<(), End> {
        let Some(mut channel) = self.channel.and_then(|channel| self.rtc.channel(channel)) else {
            return Ok(());
        };
        let Some(piece) = self.waiting.take() else {
            return Ok(());
        };
        let (binary, bytes) = match &piece {
            Piece::Bytes(bytes) => (true, bytes.as_slice()),
            Piece::Note(note) => (false, note.as_bytes()),
        };
        if bytes.len() > LARGEST_PIECE {
            return Err("a piece is too large");
        }
        let written = channel
            .write(binary, bytes)
            .map_err(|_| "it could not be written to")?;
        if !written {
            self.waiting = Some(piece);
        }
        Ok(())
    }

    /// Sends what is to be sent and hears what happened, until there is nothing to do before
    /// the time it gives.
    async fn pump(&mut self) -> Result<Instant, End> {
        self.write()?;
        self.rtc
            .handle_input(Input::Timeout(Instant::now()))
            .map_err(|_| "it broke")?;
        loop {
            match self.rtc.poll_output().map_err(|_| "it broke")? {
                Output::Timeout(deadline) => return Ok(deadline),
                Output::Transmit(datagram) => {
                    let socket = self.sockets.iter().find(|(at, _)| *at == datagram.source);
                    let Some((_, socket)) = socket else {
                        continue;
                    };
                    let sent = socket.send_to(&datagram.contents, datagram.destination);
                    if let Err(error) = sent.await {
                        tracing::debug!(%error, "datagram not sent");
                    }
                }
                Output::Event(event) => self.hear(event)?,
            }
        }
    }

    fn hear(&mut self, event: Event) -> Result<(), End> {
        match event {
            Event::ChannelOpen(channel, _) => {
                self.channel.get_or_insert(channel);
                tracing::info!("the computers are connected");
                Ok(())
            }
            // With many of these waiting, the other side would decide how much memory they take.
            Event::ChannelData(data) if data.data.len() > LARGEST_PIECE => {
                Err("the other side sent too large a piece")
            }
            Event::ChannelData(data) => {
                let piece = if data.binary {
                    Piece::Bytes(data.data)
                } else {
                    Piece::Note(String::from_utf8_lossy(&data.data).into_owned())
                };
                match self.arrived.try_send(piece) {
                    Err(mpsc::error::TrySendError::Full(_)) => Err("the other side sent too much"),
                    // Nobody listens any more, but what was sent may still be on its way.
                    Ok(()) | Err(mpsc::error::TrySendError::Closed(_)) => Ok(()),
                }
            }
            Event::ChannelClose(_) if !self.ending => Err("the other side ended it"),
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                Err("it was lost")
            }
            _ => Ok(()),
        }
    }
}

fn read_socket(
    at: SocketAddr,
    socket: Arc<UdpSocket>,
    into: mpsc::Sender<Datagram>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut buffer = vec![0_u8; 2000];
        loop {
            // An address nobody listens at is reported here on some systems, and ends nothing.
            let Ok((len, from)) = socket.recv_from(&mut buffer).await else {
                tokio::time::sleep(REST).await;
                continue;
            };
            let data = buffer.get(..len).unwrap_or_default().to_vec();
            if into.send(Datagram { data, from, at }).await.is_err() {
                return;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

    use std::net::Ipv4Addr;

    use str0m::channel::ChannelData;

    use super::*;

    fn here() -> DirectConnections {
        DirectConnections::from_addresses(vec![Ipv4Addr::LOCALHOST.into()])
    }

    async fn connected() -> (Arc<dyn DirectLink>, Arc<dyn DirectLink>) {
        let (offer, take) = here().offer(Vec::new()).await.unwrap();
        let (answer, bob) = here().answer(offer, Vec::new()).await.unwrap();
        (take(answer).unwrap(), bob)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_is_sent_arrives_whole_and_in_order() {
        let (amy, bob) = connected().await;
        let pieces: u32 = 600;
        let sending = tokio::spawn(async move {
            for number in 0..pieces {
                let mut bytes = vec![0_u8; LARGEST_PIECE];
                bytes[..4].copy_from_slice(&number.to_le_bytes());
                amy.send(Piece::Bytes(bytes)).await.unwrap();
            }
            amy.send(Piece::Note("end".to_owned())).await.unwrap();
            amy.next().await
        });
        for number in 0..pieces {
            let Some(Piece::Bytes(bytes)) = bob.next().await else {
                panic!("piece {number} did not arrive");
            };
            assert_eq!(bytes.len(), LARGEST_PIECE);
            assert_eq!(bytes[..4], number.to_le_bytes());
        }
        assert_eq!(bob.next().await, Some(Piece::Note("end".to_owned())));
        bob.send(Piece::Note("got it".to_owned())).await.unwrap();
        drop(bob);
        let last = sending.await.unwrap();
        assert_eq!(last, Some(Piece::Note("got it".to_owned())), "it arrives");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_ends_for_both_when_one_lets_go() {
        let (amy, bob) = connected().await;
        amy.send(Piece::Note("hello".to_owned())).await.unwrap();
        assert!(bob.next().await.is_some());
        drop(amy);
        assert_eq!(bob.next().await, None);
    }

    #[tokio::test]
    async fn a_piece_larger_than_agreed_ends_it() {
        let Gathered { mut rtc, sockets } = here().gather(&[]).await.unwrap();
        let id = rtc.sdp_api().add_channel("file".to_owned());
        let (_out, to_send) = mpsc::channel(1);
        let (arrived, mut incoming) = mpsc::channel(MOST_WAITING);
        let mut running = Running {
            rtc,
            sockets,
            channel: None,
            waiting: None,
            to_send,
            arrived,
            since: Instant::now(),
            ending: false,
        };
        let mut hear = |len: usize| {
            running.hear(Event::ChannelData(ChannelData {
                id,
                binary: true,
                data: vec![0; len],
            }))
        };
        assert!(hear(LARGEST_PIECE).is_ok());
        assert!(hear(LARGEST_PIECE + 1).is_err());
        assert!(incoming.recv().await.is_some());
        assert!(incoming.try_recv().is_err(), "it is not kept");
    }

    #[test]
    fn it_does_not_knock_at_doors_it_should_not() {
        let line = |kind: &str, address: &str| {
            format!("a=candidate:1 1 {kind} 2130706175 {address} 5000 typ host")
        };
        for address in ["192.168.1.5", "2001:db8::1", "203.0.113.9"] {
            assert!(may_be_tried(&line("udp", address)), "{address}");
        }
        for address in ["0.0.0.0", "::", "224.0.0.1", "255.255.255.255", "example.org"] {
            assert!(!may_be_tried(&line("udp", address)), "{address}");
        }
        assert!(!may_be_tried(&line("tcp", "192.168.1.5")));
        let many = vec![line("udp", "192.168.1.5"); 100].join("\r\n");
        let kept = careful(&format!("v=0\r\n{many}")).unwrap();
        assert_eq!(kept.matches("a=candidate:").count(), MOST_CANDIDATES);
        assert!(careful(&"v".repeat(LONGEST_WORDS + 1)).is_err());
    }

    #[test]
    fn a_server_is_asked_at_its_own_port_or_the_usual_one() {
        let host = |server| host_of(server);
        assert_eq!(host("turn:t.example.org?transport=udp").unwrap(), "t.example.org:3478");
        assert_eq!(host("stun:t.example.org:19302").unwrap(), "t.example.org:19302");
        assert_eq!(host("turn:t.example.org:443?transport=tcp"), None);
        assert_eq!(host("turns:t.example.org:5349"), None);
    }
}
