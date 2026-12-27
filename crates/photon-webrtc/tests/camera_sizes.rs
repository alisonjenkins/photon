//! The camera is offered in several sizes, and each goes out as a stream of its own.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use photon_platform::call_media::SentSize;
use photon_types::MediaTrackKey;
use photon_types::WireMedia;
use photon_types::media::SessionDescription;
use photon_webrtc::peer_connection::PeerConnectionInner;
use photon_webrtc::peer_connection::SentVideo;
use photon_webrtc::peer_connection::TransceiverInfo;
use photon_webrtc::peer_connection::create_offer;
use photon_webrtc::peer_connection::create_peer_connection;
use photon_webrtc::peer_connection::set_remote_description;
use photon_webrtc::peer_connection::write_video;
use str0m::media::Direction;
use str0m::media::MediaKind;

const CAMERA: MediaTrackKey = MediaTrackKey::camera();

fn offer(pc: &mut PeerConnectionInner) -> SessionDescription {
    let camera = TransceiverInfo {
        kind: MediaKind::Video,
        direction: Direction::SendRecv,
        track_id: Some("sid-video-camera".to_owned()),
        key: Some(CAMERA),
        in_sizes: true,
    };
    create_offer(pc, &[], &[camera]).expect("an offer")
}

fn write(pc: &mut PeerConnectionInner, size: SentSize) -> bool {
    let video = SentVideo {
        codec: photon_codec::VideoCodec::Vp8,
        size,
    };
    write_video(pc, CAMERA, &WireMedia::from_encrypted(vec![0; 16]), video).is_ok()
}

#[test]
fn every_size_is_offered_by_the_name_livekit_knows_and_can_be_written() {
    let mut pc = create_peer_connection("sender".to_owned());
    let mut sfu = create_peer_connection("sfu".to_owned());
    let offer = offer(&mut pc);
    assert!(
        offer.sdp.contains("a=simulcast:send q;h;f\r\n"),
        "{}",
        offer.sdp
    );
    let answer = set_remote_description(&mut sfu, &offer)
        .expect("the far end takes the offer")
        .expect("and answers it");
    set_remote_description(&mut pc, &answer).expect("the answer applies");

    for size in SentSize::ALL {
        assert!(write(&mut pc, size), "{size:?} cannot be written");
    }
}

#[test]
fn a_far_end_that_turns_the_smaller_sizes_down_still_gets_the_full_one() {
    let mut pc = create_peer_connection("sender".to_owned());
    let mut sfu = create_peer_connection("sfu".to_owned());
    let offer = offer(&mut pc);
    let mut answer = set_remote_description(&mut sfu, &offer)
        .expect("the far end takes the offer")
        .expect("and answers it");
    answer.sdp = answer
        .sdp
        .split_inclusive("\r\n")
        .filter(|line| !line.starts_with("a=simulcast:") && !line.starts_with("a=rid:"))
        .collect();
    set_remote_description(&mut pc, &answer).expect("the answer applies");

    assert!(write(&mut pc, SentSize::Full));
    assert!(!write(&mut pc, SentSize::Half));
}
