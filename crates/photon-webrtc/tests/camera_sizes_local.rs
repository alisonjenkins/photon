//! A camera sent in several sizes through a real, locally run `LiveKit` server: whoever shows it
//! small receives a small picture, and a size nobody receives is not asked for.
//!
//! Ignored by default, as it needs the server; `livekit_local_roundtrip.rs` says how to start
//! one. Then:
//!
//! ```bash
//! cargo test -p photon-webrtc --test camera_sizes_local -- --ignored --nocapture
//! ```
#![allow(clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use jsonwebtoken::Algorithm;
use jsonwebtoken::EncodingKey;
use jsonwebtoken::Header;
use photon_codec::EncoderConfig;
use photon_codec::NegotiatedEncoder;
use photon_codec::VideoCodec;
use photon_codec::VideoEncoder as _;
use photon_platform::call_media::CameraView;
use photon_platform::call_media::SentSize;
use photon_platform::call_media::TrackKind;
use photon_types::CorrelationId;
use photon_types::I420Frame;
use photon_types::MediaTrackKey;
use photon_types::TrackSource;
use photon_webrtc::E2eeContext;
use photon_webrtc::E2eeOptions;
use photon_webrtc::EncryptionPolicy;
use photon_webrtc::IoCommand;
use photon_webrtc::LiveKitRoom;
use photon_webrtc::peer_connection::SentVideo;
use tokio::time::Instant;

const FULL: (u32, u32) = (640, 360);

fn token(identity: &str, room: &str) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("a clock after 1970")
        .as_secs();
    let claims = serde_json::json!({
        "iss": "devkey",
        "sub": identity,
        "name": identity,
        "nbf": now,
        "exp": now.saturating_add(3600),
        "video": {
            "room": room,
            "roomJoin": true,
            "canPublish": true,
            "canSubscribe": true,
        },
    });
    jsonwebtoken::encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(b"secret").expect("a secret"),
    )
    .expect("a token")
}

async fn join(identity: &str, room: &str) -> LiveKitRoom {
    let keys = E2eeContext::new(E2eeOptions::default());
    keys.set_local_identity(identity);
    keys.set_key(identity, 0, &[7; 32]);
    keys.set_key("alice", 0, &[7; 32]);
    let (joined, _events) = LiveKitRoom::connect(
        "http://127.0.0.1:7880",
        &token(identity, room),
        CorrelationId::new(),
        EncryptionPolicy::Encrypted(keys),
        Arc::new(photon_codec::InProcessDecoders),
    )
    .await
    .expect("the local server answers");
    joined
}

fn see(room: &LiveKitRoom, view: CameraView) {
    let views = HashMap::from([("alice".to_owned(), view)]);
    room.video_router().set_camera_views(views);
    room.share_subscriptions().sync();
}

/// The size of the newest picture of Alice's camera, if one came since the last look.
fn seen(room: &LiveKitRoom) -> Option<(u32, u32)> {
    let slot = room.video_router().slot("alice", TrackSource::Camera);
    let picture = slot.take_picture()?;
    Some((picture.width(), picture.height()))
}

/// Alice's camera: a moving pattern, encoded in the sizes the server wants, as a call does.
struct Camera {
    room: LiveKitRoom,
    encoders: Vec<(SentSize, NegotiatedEncoder, bool)>,
    step: u32,
}

impl Camera {
    fn new(room: LiveKitRoom, codec: VideoCodec) -> Self {
        let encoders = SentSize::ALL
            .into_iter()
            .map(|size| {
                let config = EncoderConfig {
                    width: size.side(FULL.0),
                    height: size.side(FULL.1),
                    bitrate_kbps: 500,
                    max_framerate: 25,
                };
                let encoder = NegotiatedEncoder::new(codec, config).expect("an encoder");
                (size, encoder, false)
            })
            .collect();
        Self {
            room,
            encoders,
            step: 0,
        }
    }

    fn wanted(&self) -> Vec<SentSize> {
        let wanted = self.room.wanted_sizes();
        SentSize::ALL
            .into_iter()
            .filter(|size| wanted.wants(*size))
            .collect()
    }

    async fn send_until(&mut self, codec: VideoCodec, mut done: impl FnMut(&Self) -> bool) {
        let began = Instant::now();
        let mut tick = tokio::time::interval(Duration::from_millis(40));
        while !done(self) {
            assert!(
                began.elapsed() < Duration::from_secs(20),
                "it never came to that; the server wants {:?}",
                self.wanted()
            );
            tick.tick().await;
            self.send(codec).await;
        }
        eprintln!(
            "  after {} ms; the server wants {:?}",
            began.elapsed().as_millis(),
            self.wanted()
        );
    }

    async fn send(&mut self, codec: VideoCodec) {
        self.step = self.step.wrapping_add(4);
        let wanted = self.wanted();
        let asks = self.room.keyframe_requests();
        for (size, encoder, sending) in &mut self.encoders {
            if !wanted.contains(size) {
                *sending = false;
                continue;
            }
            if asks.take_size(TrackKind::Camera, *size) || !*sending {
                encoder.request_keyframe();
                *sending = true;
            }
            let frame = pattern(*size, self.step);
            for packet in encoder.encode(&frame).expect("a picture encodes") {
                let video = SentVideo { codec, size: *size };
                let write = IoCommand::WriteVideo(MediaTrackKey::camera(), packet.data, video);
                self.room.media_sender().send(write).await.expect("a room");
            }
        }
    }
}

fn pattern(size: SentSize, step: u32) -> I420Frame {
    let (width, height) = (size.side(FULL.0), size.side(FULL.1));
    let scale = FULL.0.checked_div(width).expect("a width");
    let bar = |x: u32, y: u32| {
        let at = x.wrapping_mul(scale).wrapping_add(step) >> 4;
        let row = y.wrapping_mul(scale) >> 4;
        if at.wrapping_add(row).is_multiple_of(2) {
            30
        } else {
            210
        }
    };
    let luma: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).map(move |x| bar(x, y)))
        .collect();
    let chroma = vec![120; luma.len().div_ceil(4)];
    I420Frame::from_planes(width, height, &luma, &chroma, &chroma, 0).expect("a picture")
}

async fn sizes_follow_who_looks(codec: VideoCodec) {
    let _first = photon_media::audio_playback::install_null_shared_sink();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("a clock");
    let room = format!("photon-sizes-{}", now.as_nanos());
    let mut alice = join("alice", &room).await;
    alice
        .publish_video_in_sizes(MediaTrackKey::camera(), codec, FULL.0, FULL.1)
        .expect("the camera is published");
    let (bob, mut carol) = (join("bob", &room).await, join("carol", &room).await);
    let mut camera = Camera::new(alice, codec);
    let small = CameraView::Within {
        width: 160,
        height: 90,
    };

    eprintln!("bob sees it large, carol small");
    see(&bob, CameraView::Full);
    see(&carol, small);
    let (mut large, mut little) = (false, false);
    camera
        .send_until(codec, |_| {
            large |= seen(&bob) == Some(FULL);
            little |= seen(&carol) == Some((160, 90));
            large && little
        })
        .await;

    eprintln!("both see it small: only the smallest is wanted");
    see(&bob, small);
    camera
        .send_until(codec, |camera| {
            camera.wanted() == [SentSize::Quarter] && seen(&bob) == Some((160, 90))
        })
        .await;

    eprintln!("bob sees it large again");
    see(&bob, CameraView::Full);
    camera.send_until(codec, |_| seen(&bob) == Some(FULL)).await;

    eprintln!("nobody sees it: nothing is wanted");
    see(&bob, CameraView::Hidden);
    see(&carol, CameraView::Hidden);
    camera
        .send_until(codec, |camera| camera.wanted().is_empty())
        .await;

    eprintln!("bob alone sees it: the others would be made for nobody");
    carol.disconnect().await;
    see(&bob, CameraView::Full);
    camera
        .send_until(codec, |camera| {
            camera.wanted() == [SentSize::Full] && seen(&bob) == Some(FULL)
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a local livekit-server"]
async fn a_vp8_camera_is_sent_in_the_sizes_it_is_seen_in() {
    sizes_follow_who_looks(VideoCodec::Vp8).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a local livekit-server"]
async fn an_h264_camera_is_sent_in_the_sizes_it_is_seen_in() {
    sizes_follow_who_looks(VideoCodec::H264).await;
}
