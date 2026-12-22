//! T022 (spec 021): the call tells its media where each member publishes, before it
//! subscribes to them.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, wait_for};

use photon_api::UserId;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_platform::call_media::{
    MissingSfu, MissingSfuReason, ParticipantId, SfuAddress, TrackKind,
};

fn carol() -> ParticipantId {
    ParticipantId {
        user_id: "@carol:away.test".to_owned(),
        device_id: "DEV".to_owned(),
    }
}

fn at(server: &str) -> SfuAddress {
    SfuAddress {
        service_url: Some(format!("https://jwt.{server}")),
        url: None,
        server_name: server.to_owned(),
    }
}

fn camera_subscribes(harness: &FakeCallHarness) -> usize {
    harness
        .subscribed()
        .iter()
        .filter(|(who, kind)| *who == carol() && *kind == TrackKind::Camera)
        .count()
}

#[test]
fn the_media_hears_where_members_publish_and_hears_it_again_after_a_reconnect() {
    let harness = FakeCallHarness::new(Vec::new());
    harness.set_sfu(&carol(), at("away.test"));
    let call = Call::connected(&harness);
    assert!(harness.told_sfus().is_empty());
    harness.set_participants(vec![carol()]);
    assert!(wait_for(|| camera_subscribes(&harness) == 1));
    assert_eq!(harness.told_sfus(), vec![(carol(), at("away.test"))]);

    harness.forget_told_sfus();
    harness.drop_transport();
    assert!(wait_for(|| harness.connects() == 2));
    assert!(wait_for(|| {
        harness.told_sfus() == vec![(carol(), at("away.test"))]
    }));
    drop(call);
}

#[test]
fn someone_who_moves_to_another_server_is_subscribed_to_again() {
    let harness = FakeCallHarness::new(vec![carol()]);
    harness.set_sfu(&carol(), at("away.test"));
    let _call = Call::connected(&harness);
    assert!(wait_for(|| camera_subscribes(&harness) == 1));
    harness.set_sfu(&carol(), at("far.test"));
    assert!(wait_for(|| camera_subscribes(&harness) == 2));
    assert_eq!(harness.told_sfus(), vec![(carol(), at("far.test"))]);
}

#[test]
fn a_call_says_which_servers_it_cannot_join_and_when_it_can_again() {
    let harness = FakeCallHarness::new(vec![carol()]);
    let call = Call::connected(&harness);
    let told = || call.shared.vm().snapshot().missing_servers.to_vec();
    assert_eq!(told(), []);
    harness.set_missing_sfus(vec![MissingSfu {
        server_name: "away.test".to_owned(),
        reason: MissingSfuReason::Unreachable,
        participants: vec![carol()],
    }]);
    assert!(wait_for(|| !told().is_empty()));
    let servers = told();
    let named: Vec<_> = servers
        .iter()
        .map(|server| {
            (
                &*server.server,
                server.people.iter().map(UserId::as_str).collect(),
            )
        })
        .collect::<Vec<(&str, Vec<&str>)>>();
    assert_eq!(named, [("away.test", vec!["@carol:away.test"])]);

    harness.set_missing_sfus(Vec::new());
    assert!(wait_for(|| told().is_empty()));
}

#[test]
fn someone_who_moves_to_another_server_disturbs_nobody_else() {
    let bob = ParticipantId {
        user_id: "@bob:home.test".to_owned(),
        device_id: "DEV".to_owned(),
    };
    let harness = FakeCallHarness::new(vec![bob.clone(), carol()]);
    harness.set_sfu(&carol(), at("away.test"));
    let _call = Call::connected(&harness);
    assert!(wait_for(|| camera_subscribes(&harness) == 1));
    harness.set_sfu(&carol(), at("far.test"));
    assert!(wait_for(|| camera_subscribes(&harness) == 2));
    let bobs = harness
        .subscribed()
        .iter()
        .filter(|(who, kind)| *who == bob && *kind == TrackKind::Camera)
        .count();
    assert_eq!(bobs, 1);
}
