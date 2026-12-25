//! T095: every legacy and current membership shape is read; only the captured
//! `org.matrix.msc3401.call.member` form is ever sent (research R15).
#![allow(
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

mod common;

use common::{FakePort, entry};
use photon_matrixrtc::membership::{
    MembershipError, Parsed, Slot, StateEvent, parse_member_event, parse_slot_event,
};
use photon_matrixrtc::membership_send::{JoinParams, SENT_EVENT_TYPE, send_join, send_leave};
use serde_json::json;

#[test]
fn msc3401_and_unprefixed_call_member_read_the_same_content() {
    let e = entry("a", 75);
    let d = &e["data"];
    let key = d["state_key"].as_str().unwrap();
    let sender = d["sender"].as_str().unwrap();
    let ts = d["origin_server_ts"].as_u64().unwrap();
    let mut seen = Vec::new();
    for ty in ["org.matrix.msc3401.call.member", "m.call.member"] {
        let ev = StateEvent {
            event_type: ty,
            state_key: key,
            sender,
            origin_server_ts: ts,
            content: &d["content"],
        };
        let Parsed::Joined(m) = parse_member_event(&ev).unwrap() else {
            panic!("{ty}: expected a join");
        };
        assert_eq!(m.device_id, "EUMKNKETTM", "{ty}");
        assert!(m.livekit_transport().is_some(), "{ty}");
        seen.push(m);
    }
    assert_eq!(seen[0].user_id, seen[1].user_id);
    assert_eq!(seen[0].expires_at_ms(), seen[1].expires_at_ms());
    assert_ne!(seen[0].form, seen[1].form);
}

// The msc4143 content shape below follows the MSC text; no capture holds one (contract
// section 3, "[capture] left open"), so it is a synthetic fixture. Decided overnight, review.
#[test]
fn msc4143_rtc_member_forms_are_read_and_never_expire_by_content() {
    let content = json!({
        "slot_id": "m.call#ROOM",
        "application": {"type": "m.call"},
        "member": {"id": "m1", "claimed_user_id": "@u:x", "claimed_device_id": "DEV"},
        "rtc_transports": [{"type": "livekit", "livekit_service_url": "https://sfu.test"}],
        "versions": [],
    });
    for ty in ["org.matrix.msc4143.rtc.member", "m.rtc.member"] {
        let ev = StateEvent {
            event_type: ty,
            state_key: "_@u:x_DEV_m.call",
            sender: "@u:x",
            origin_server_ts: 7,
            content: &content,
        };
        let Parsed::Joined(m) = parse_member_event(&ev).unwrap() else {
            panic!("{ty}: expected a join");
        };
        assert_eq!(m.device_id, "DEV", "{ty}");
        assert_eq!(m.user_id, "@u:x", "{ty}");
        assert_eq!(m.expires_at_ms(), None, "{ty}");
        assert!(!m.is_expired(u64::MAX), "{ty}");
        assert_eq!(
            m.livekit_transport().unwrap().service_url.as_deref(),
            Some("https://sfu.test"),
            "{ty}"
        );
        let empty = json!({});
        let leave = StateEvent {
            content: &empty,
            ..ev
        };
        assert_eq!(parse_member_event(&leave).unwrap(), Parsed::Left, "{ty}");
    }
}

#[test]
fn rtc_slot_state_is_read() {
    let content = json!({"application": {"type": "m.call"}});
    let ev = StateEvent {
        event_type: "org.matrix.msc4143.rtc.slot",
        state_key: "m.call#ROOM",
        sender: "@u:x",
        origin_server_ts: 1,
        content: &content,
    };
    assert_eq!(
        parse_slot_event(&ev).unwrap(),
        Some(Slot {
            slot_id: "m.call#ROOM".into(),
            application: "m.call".into(),
        })
    );
    let empty = json!({});
    let closed = StateEvent {
        content: &empty,
        ..ev
    };
    assert_eq!(parse_slot_event(&closed).unwrap(), None);
}

#[tokio::test]
async fn sending_only_ever_uses_the_captured_msc3401_form() {
    assert_eq!(SENT_EVENT_TYPE, "org.matrix.msc3401.call.member");
    let port = FakePort::new(vec![FakePort::ok_event("$1"), FakePort::ok_event("$2")]);
    let params = JoinParams {
        user_id: "@u:x",
        device_id: "D",
        livekit_service_url: "https://sfu.test",
        livekit_alias: "!r:x",
        intent: "video",
        expires_ms: 14_400_000,
        topic: None,
        music: false,
    };
    send_join(&port, "http://hs.test", "!r:x", &params)
        .await
        .unwrap();
    send_leave(&port, "http://hs.test", "!r:x", "@u:x", "D")
        .await
        .unwrap();
    for req in port.recorded() {
        assert!(
            req.url.contains("/state/org.matrix.msc3401.call.member/"),
            "{}",
            req.url
        );
        assert!(!req.url.contains("/m.call.member/"), "{}", req.url);
        assert!(!req.url.contains("msc4143"), "{}", req.url);
        assert!(!req.url.contains("m.rtc.member"), "{}", req.url);
    }
}

/// The shape matrix-js-sdk sends in its Matrix 2.0 mode, after MSC4143 as merged.
fn matrix_2_member(content: &serde_json::Value) -> Result<Parsed, MembershipError> {
    parse_member_event(&StateEvent {
        event_type: "m.rtc.member",
        state_key: "uuid-1",
        sender: "@u:x",
        origin_server_ts: 7,
        content,
    })
}

#[test]
fn a_matrix_2_membership_is_read_until_it_says_it_left() {
    let joined = json!({
        "slot_id": "m.call#ROOM",
        "application": {"type": "m.call", "intent": "audio"},
        "member": {"id": "uuid-1", "user_id": "@u:x", "device_id": "DEV", "membership": "join"},
        "transports": {
            "published": [{"type": "m.livekit", "livekit_service_url": "https://sfu.test"}],
            "can_subscribe": ["m.livekit"],
        },
        "msc4354_sticky_key": "uuid-1",
    });
    let Parsed::Joined(m) = matrix_2_member(&joined).unwrap() else {
        panic!("expected a join");
    };
    assert_eq!(m.device_id, "DEV");
    assert_eq!(m.member_id.as_deref(), Some("uuid-1"));
    assert_eq!(m.intent.as_deref(), Some("audio"));
    let transport = m.livekit_transport().expect("a transport");
    assert_eq!(transport.service_url.as_deref(), Some("https://sfu.test"));

    let left = json!({
        "slot_id": "m.call#ROOM",
        "member": {"id": "uuid-1", "membership": "leave"},
        "msc4354_sticky_key": "uuid-1",
    });
    assert_eq!(matrix_2_member(&left), Ok(Parsed::Left));
}

#[test]
fn another_application_or_slot_is_not_this_call() {
    let member = json!({"id": "m", "device_id": "DEV"});
    for content in [
        json!({"application": {"type": "org.example.game"}, "member": member}),
        json!({"application": {"type": "m.call"}, "slot_id": "m.call#side", "member": member}),
    ] {
        assert!(matrix_2_member(&content).is_err(), "{content}");
    }
}
