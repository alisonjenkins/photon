//! A call over a real, locally-run `LiveKit` server on a network that carries no UDP.
//!
//! The test itself blocks nothing: the same call must work with and without UDP, so it is run
//! once as it is and once with the server's UDP ports blocked. As root, on Linux:
//!
//! ```bash
//! livekit-server --dev --bind 0.0.0.0 --node-ip "$(hostname -I | cut -d' ' -f1)" &
//! cargo test -p photon-webrtc --test blocked_networks -- --ignored --nocapture
//! iptables -I OUTPUT -p udp -m multiport --ports 7882,50000:60000 -j DROP
//! cargo test -p photon-webrtc --test blocked_networks -- --ignored --nocapture
//! iptables -D OUTPUT -p udp -m multiport --ports 7882,50000:60000 -j DROP
//! ```
//!
//! The server needs the machine's own address. Told to call itself `127.0.0.1`, it accepts a TCP
//! connection there and never answers on it.
//!
//! To have only a relay left, give the server one (`--config`, with `turn: {enabled: true,
//! domain: localhost, udp_port: 3478, relay_range_start: 30000, relay_range_end: 30200}`; `--dev`
//! alone has three relay ports, and two people take four). Then run the test as a user who may
//! reach nothing else:
//!
//! ```bash
//! iptables -A OUTPUT -m owner --uid-owner nobody -p udp ! --dport 3478 -j DROP
//! iptables -A OUTPUT -m owner --uid-owner nobody -p tcp --dport 7881 -j DROP
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use photon_media::audio_playback::install_null_shared_sink;
use photon_types::{AudioFrame, CorrelationId, MediaTrackKey};
use photon_webrtc::EncryptionPolicy;
use photon_webrtc::livekit::room::LiveKitRoom;
use photon_webrtc::peer_connection::{PeerConnectionHandle, transport_stats_snapshot};

const SFU_URL: &str = "http://127.0.0.1:7880";

/// How long two people may take to hear each other. `LiveKit` ends a join that has no media
/// path after about 15 s, so a path found later than that is found too late.
const LONGEST_WAIT: Duration = Duration::from_secs(20);

fn token(identity: &str, room: &str) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let claims = serde_json::json!({
        "iss": "devkey", "sub": identity, "jti": identity, "name": identity,
        "nbf": now, "exp": now.saturating_add(3600),
        "video": { "room": room, "roomJoin": true, "canPublish": true, "canSubscribe": true },
    });
    let key = EncodingKey::from_secret(b"secret").expect("a key");
    encode(&Header::new(Algorithm::HS256), &claims, &key).expect("a token")
}

async fn join(identity: &str, room: &str) -> LiveKitRoom {
    let (room, _events) = LiveKitRoom::connect(
        SFU_URL,
        &token(identity, room),
        CorrelationId::new(),
        EncryptionPolicy::ExplicitlyUnencrypted,
        Arc::new(photon_codec::InProcessDecoders),
    )
    .await
    .expect("joins");
    room
}

fn audio_packets(connection: &PeerConnectionHandle) -> u64 {
    let pc = connection.lock().expect("lock");
    transport_stats_snapshot(&pc)
        .inbound
        .iter()
        .filter(|track| track.kind == Some("audio"))
        .map(|track| track.packets_received)
        .sum()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a local livekit-server (see the module docs)"]
async fn two_people_hear_each_other() {
    let _first = install_null_shared_sink();
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();
    let name = format!("blocked-{}", CorrelationId::new());
    let started = Instant::now();
    let mut alice = join("alice", &name).await;
    let mut bob = join("bob", &name).await;
    for room in [&mut alice, &mut bob] {
        room.publish_track(MediaTrackKey::microphone())
            .expect("publishes");
    }

    let mut encoder = photon_codec::OpusEncoder::new(48_000, 2).expect("an encoder");
    let mut heard = [None, None];
    while heard.contains(&None) && started.elapsed() < LONGEST_WAIT {
        let frame = AudioFrame {
            sample_rate: 48_000,
            channels: 2,
            data: vec![0.2; 1920],
            timestamp_us: 0,
        };
        if let Ok(packet) = encoder.encode(&frame) {
            for room in [&alice, &bob] {
                let _ = room
                    .write_audio(MediaTrackKey::microphone(), packet.clone())
                    .await;
            }
        }
        for (room, heard) in [&alice, &bob].into_iter().zip(&mut heard) {
            if heard.is_none() && audio_packets(&room.subscriber_connection()) > 0 {
                *heard = Some(started.elapsed());
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    eprintln!("first voice packets counted after: {heard:?}");
    assert!(
        heard.iter().all(Option::is_some),
        "nobody heard anything in {LONGEST_WAIT:?}"
    );
}
