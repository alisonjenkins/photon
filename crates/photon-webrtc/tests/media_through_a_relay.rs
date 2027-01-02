//! A connection to an SFU that can only be reached through a relay.
//!
//! The SFU here is a bare str0m peer that is deaf to all but the relay, so the publisher
//! connects through the relay or not at all.

#![allow(clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use photon_types::{MediaTrackKey, PeerConnectionState, SdpType, SessionDescription};
use photon_webrtc::EncryptionPolicy;
use photon_webrtc::livekit::{Relays, RemoteVideoRouter, SfuTrust, Transport};
use photon_webrtc::peer_connection::{TransceiverInfo, create_offer};
use photon_webrtc::relay_paths::RelayServer;
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rustls::pki_types::PrivatePkcs8KeyDer;
use str0m::change::SdpOffer;
use str0m::media::{Direction, MediaKind};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Input, Output, Rtc};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::{mpsc, oneshot};
use tokio_rustls::TlsAcceptor;
use turn_server_proto::api::{TurnServerApi, TurnServerPollRet};
use turn_server_proto::server::TurnServer;
use turn_server_proto::stun::Instant as RelayTime;
use turn_server_proto::stun::agent::Transmit;
use turn_server_proto::types::TransportType;
use turn_server_proto::types::transmit::TransmitBuild;

const SOON: Duration = Duration::from_millis(5);

/// The bytes of the relay's one client.
struct Client {
    address: SocketAddr,
    heard: mpsc::Receiver<Vec<u8>>,
    told: mpsc::Sender<Vec<u8>>,
}

/// Give its one client an address, say which, and relay until the client is gone.
async fn relay(way: TransportType, listen: SocketAddr, mut client: Client, tell: oneshot::Sender<SocketAddr>) {
    let started = Instant::now();
    let now = || RelayTime::from_std(started);
    let mut tell = Some(tell);
    let mut server = TurnServer::new(way, listen, "photon.test".to_owned());
    server.add_user("somebody".to_owned(), "secret".to_owned());
    let peers = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
    let relayed = peers.local_addr().expect("address");
    let mut datagram = [0; 2048];
    loop {
        let answer = tokio::select! {
            bytes = client.heard.recv() => {
                let Some(bytes) = bytes else { return };
                server.recv(Transmit::new(bytes, way, client.address, listen), now())
            }
            Ok((len, peer)) = peers.recv_from(&mut datagram) => {
                let packet = datagram.get(..len).expect("in range").to_vec();
                server.recv(Transmit::new(packet, TransportType::Udp, peer, relayed), now())
            }
            () = tokio::time::sleep(SOON) => None,
        };
        let mut out: Vec<_> = answer
            .map(TransmitBuild::build)
            .map(|answer| (answer.from, answer.to, answer.data))
            .into_iter()
            .collect();
        if let TurnServerPollRet::AllocateSocket {
            transport,
            listen_addr,
            client_addr,
            allocation_transport,
            family,
        } = server.poll(now())
        {
            server.allocated_socket(
                transport,
                listen_addr,
                client_addr,
                allocation_transport,
                family,
                Ok(relayed),
                now(),
            );
            if let Some(tell) = tell.take() {
                tell.send(relayed).expect("the SFU waits for it");
            }
        }
        while let Some(more) = server.poll_transmit(now()) {
            out.push((more.from, more.to, more.data));
        }
        for (from, to, data) in out {
            if from == relayed {
                peers.send_to(&data, to).await.expect("sent");
            } else if client.told.send(data).await.is_err() {
                return;
            }
        }
    }
}

/// A client's bytes, read from and written to `stream`.
fn client_of(stream: impl AsyncRead + AsyncWrite + Send + 'static, address: SocketAddr) -> Client {
    let (hear, heard) = mpsc::channel(64);
    let (told, mut tell) = mpsc::channel::<Vec<u8>>(64);
    let (mut read, mut write) = tokio::io::split(stream);
    tokio::spawn(async move {
        let mut bytes = [0; 4096];
        while let Ok(len @ 1..) = read.read(&mut bytes).await {
            let bytes = bytes.get(..len).expect("in range").to_vec();
            if hear.send(bytes).await.is_err() {
                return;
            }
        }
    });
    tokio::spawn(async move {
        while let Some(bytes) = tell.recv().await {
            write.write_all(&bytes).await.expect("written");
            write.flush().await.expect("flushed");
        }
    });
    Client { address, heard, told }
}

/// A client's datagrams, from the first one on.
async fn client_over_udp(socket: UdpSocket) -> Client {
    let (hear, heard) = mpsc::channel(64);
    let (told, mut tell) = mpsc::channel::<Vec<u8>>(64);
    let mut bytes = [0; 2048];
    let (len, address) = socket.recv_from(&mut bytes).await.expect("a request");
    socket.connect(address).await.expect("connected");
    hear.send(bytes.get(..len).expect("in range").to_vec()).await.expect("heard");
    let socket = Arc::new(socket);
    let writes = Arc::clone(&socket);
    tokio::spawn(async move {
        while let Ok(len) = socket.recv(&mut bytes).await {
            let bytes = bytes.get(..len).expect("in range").to_vec();
            if hear.send(bytes).await.is_err() {
                return;
            }
        }
    });
    tokio::spawn(async move {
        while let Some(bytes) = tell.recv().await {
            // The client may be gone by now.
            writes.send(&bytes).await.ok();
        }
    });
    Client { address, heard, told }
}

/// Answer whatever comes through the relay, and nothing else.
async fn serve(mut rtc: Rtc, socket: UdpSocket, relayed: oneshot::Receiver<SocketAddr>) {
    let address = socket.local_addr().expect("address");
    let relayed = relayed.await.expect("the relay is asked");
    let mut datagram = [0; 2048];
    loop {
        rtc.handle_input(Input::Timeout(Instant::now())).expect("time");
        match rtc.poll_output().expect("output") {
            Output::Transmit(transmit) => {
                socket.send_to(&transmit.contents, transmit.destination).await.expect("sent");
                continue;
            }
            Output::Event(_) => continue,
            Output::Timeout(_) => {}
        }
        let Ok(got) = tokio::time::timeout(SOON, socket.recv_from(&mut datagram)).await else {
            continue;
        };
        let (len, source) = got.expect("read");
        if source != relayed {
            continue;
        }
        let receive = Receive {
            proto: Protocol::Udp,
            source,
            destination: address,
            contents: datagram
                .get(..len)
                .expect("in range")
                .try_into()
                .expect("a known packet"),
        };
        rtc.handle_input(Input::Receive(Instant::now(), receive)).expect("input");
    }
}

/// Publish to an SFU that only the relay at `url` reaches, and wait until connected.
async fn connects_through(
    url: String,
    password: &str,
    trust: SfuTrust,
    relayed: oneshot::Receiver<SocketAddr>,
) -> bool {
    let servers = RelayServer::among(&[livekit_protocol::IceServer {
        urls: vec!["stun:stun.photon.test:3478".to_owned(), url],
        username: "somebody".to_owned(),
        credential: password.to_owned(),
    }]);
    let transport = Transport::new_with_e2ee(
        "relay-only",
        EncryptionPolicy::ExplicitlyUnencrypted,
        Arc::new(RemoteVideoRouter::default()),
        Relays { servers, trust },
    )
    .expect("a transport");
    let microphone = TransceiverInfo {
        kind: MediaKind::Audio,
        direction: Direction::SendOnly,
        track_id: Some("mic".to_owned()),
        key: Some(MediaTrackKey::microphone()),
        in_sizes: false,
    };
    let offer = create_offer(
        &mut transport.publisher.lock().expect("lock"),
        &[],
        &[microphone],
    )
    .expect("an offer");

    let socket = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
    let address = socket.local_addr().expect("address");
    let mut sfu = Rtc::new(Instant::now());
    sfu.add_local_candidate(Candidate::host(address, Protocol::Udp).expect("a candidate"));
    let offer = SdpOffer::from_sdp_string(&offer.sdp).expect("sdp");
    let answer = sfu.sdp_api().accept_offer(offer).expect("accepted");
    let serving = tokio::spawn(serve(sfu, socket, relayed));
    transport
        .set_publisher_answer(&SessionDescription {
            sdp_type: SdpType::Answer,
            sdp: answer.to_sdp_string(),
        })
        .expect("applies");

    let deadline = Instant::now()
        .checked_add(Duration::from_secs(6))
        .expect("soon");
    let connected = || {
        let pc = transport.publisher.lock().expect("lock");
        pc.connection_state == PeerConnectionState::Connected
    };
    while !connected() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let connected = connected();
    let heard = transport.publisher.lock().expect("lock").recv_log_count;
    assert_eq!(connected, heard > 0, "the silence of the SFU is measured by this");
    transport.shutdown().await;
    serving.abort();
    connected
}

async fn over_tcp(password: &str) -> bool {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let listen = listener.local_addr().expect("address");
    let (tell, relayed) = oneshot::channel();
    tokio::spawn(async move {
        let (stream, from) = listener.accept().await.expect("the client connects");
        relay(TransportType::Tcp, listen, client_of(stream, from), tell).await;
    });
    let url = format!("turn:{listen}?transport=tcp");
    connects_through(url, password, SfuTrust::default(), relayed).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sfu_is_reached_through_a_relay_over_tcp() {
    assert!(over_tcp("secret").await, "never connected");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_relay_that_refuses_the_password_is_no_path() {
    assert!(!over_tcp("wrong").await, "connected without the relay");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sfu_is_reached_through_a_relay_over_udp() {
    let socket = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
    let listen = socket.local_addr().expect("address");
    let (tell, relayed) = oneshot::channel();
    tokio::spawn(async move {
        relay(TransportType::Udp, listen, client_over_udp(socket).await, tell).await;
    });
    let url = format!("turn:{listen}?transport=udp");
    let connected = connects_through(url, "secret", SfuTrust::default(), relayed).await;
    assert!(connected, "never connected");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sfu_is_reached_through_a_relay_over_tls() {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let authority = CertifiedIssuer::self_signed(params, KeyPair::generate().expect("a key"))
        .expect("an authority");
    let key = KeyPair::generate().expect("a key");
    let certificate = CertificateParams::new(["localhost".to_owned()])
        .expect("a name")
        .signed_by(&key, &authority)
        .expect("a certificate");
    let trust = SfuTrust::with(&[authority.der().to_vec()]).expect("trusted");
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(
            vec![certificate.der().clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .expect("a server");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let listen = listener.local_addr().expect("address");
    let (tell, relayed) = oneshot::channel();
    tokio::spawn(async move {
        let (stream, from) = listener.accept().await.expect("the client connects");
        let stream = TlsAcceptor::from(Arc::new(config))
            .accept(stream)
            .await
            .expect("TLS");
        relay(TransportType::Tcp, listen, client_of(stream, from), tell).await;
    });
    let url = format!("turns:localhost:{}?transport=tcp", listen.port());
    assert!(connects_through(url, "secret", trust, relayed).await, "never connected");
}
