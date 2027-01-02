//! A connection to an SFU that can only be reached over TCP.
//!
//! The SFU here is a bare str0m peer that names a TCP address and no other, so the publisher
//! connects over TCP or not at all. `blocked_networks.rs` does the same with a real `LiveKit`.

#![allow(clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use photon_types::{MediaTrackKey, PeerConnectionState, SdpType, SessionDescription};
use photon_webrtc::EncryptionPolicy;
use photon_webrtc::livekit::{Relays, RemoteVideoRouter, Transport};
use photon_webrtc::peer_connection::{TransceiverInfo, create_offer};
use str0m::change::SdpOffer;
use str0m::media::{Direction, MediaKind};
use str0m::net::{Protocol, Receive, TcpType};
use str0m::{Candidate, Input, Output, Rtc};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Answer the one client that connects, for as long as it stays.
async fn serve(mut rtc: Rtc, listener: TcpListener, address: SocketAddr) {
    let (mut stream, source) = listener.accept().await.expect("the client connects");
    let mut waiting = Vec::new();
    loop {
        rtc.handle_input(Input::Timeout(Instant::now())).expect("time");
        match rtc.poll_output().expect("output") {
            Output::Transmit(transmit) => {
                assert_eq!(transmit.proto, Protocol::Tcp);
                let len = u16::try_from(transmit.contents.len()).expect("a packet");
                let sent = [&len.to_be_bytes()[..], &transmit.contents[..]].concat();
                stream.write_all(&sent).await.expect("write");
                continue;
            }
            Output::Event(_) => continue,
            Output::Timeout(_) => {}
        }
        let mut read = [0; 4096];
        let soon = Duration::from_millis(5);
        if let Ok(got) = tokio::time::timeout(soon, stream.read(&mut read)).await {
            let got = got.expect("read");
            if got == 0 {
                return;
            }
            waiting.extend_from_slice(read.get(..got).expect("in range"));
        }
        while let Some((len, rest)) = waiting.split_first_chunk::<2>() {
            let Some((packet, rest)) = rest.split_at_checked(u16::from_be_bytes(*len).into())
            else {
                break;
            };
            let receive = Receive {
                proto: Protocol::Tcp,
                source,
                destination: address,
                contents: packet.try_into().expect("a known packet"),
            };
            rtc.handle_input(Input::Receive(Instant::now(), receive)).expect("input");
            waiting = rest.to_vec();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sfu_that_only_tcp_reaches_is_reached() {
    let transport = Transport::new_with_e2ee(
        "tcp-only",
        EncryptionPolicy::ExplicitlyUnencrypted,
        Arc::new(RemoteVideoRouter::default()),
        Relays::default(),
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

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    let mut sfu = Rtc::new(Instant::now());
    let passive = Candidate::builder()
        .tcp()
        .host(address)
        .tcptype(TcpType::Passive)
        .build()
        .expect("a candidate");
    sfu.add_local_candidate(passive);
    let offer = SdpOffer::from_sdp_string(&offer.sdp).expect("sdp");
    let answer = sfu.sdp_api().accept_offer(offer).expect("accepted");
    let serving = tokio::spawn(serve(sfu, listener, address));
    transport
        .set_publisher_answer(&SessionDescription {
            sdp_type: SdpType::Answer,
            sdp: answer.to_sdp_string(),
        })
        .expect("applies");

    let deadline = Instant::now()
        .checked_add(Duration::from_secs(10))
        .expect("soon");
    let connected = || {
        let pc = transport.publisher.lock().expect("lock");
        pc.connection_state == PeerConnectionState::Connected
    };
    while !connected() {
        assert!(Instant::now() < deadline, "never connected over TCP");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    transport.shutdown().await;
    drop(transport);
    tokio::time::timeout(Duration::from_secs(5), serving)
        .await
        .expect("the connection ends with the transport")
        .expect("served");
}
