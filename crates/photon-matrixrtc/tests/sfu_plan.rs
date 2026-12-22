//! T021 (spec 021): which media servers a call joins, and who is on which.
#![allow(clippy::expect_used, clippy::arithmetic_side_effects)]

use std::collections::BTreeSet;

use photon_matrixrtc::membership::{
    Membership, Parsed, StateEvent, parse_member_event, server_name_of,
};
use photon_matrixrtc::sfu_plan::{HomeSfu, MAX_REMOTE_SFUS, Refusal, Route, SfuKey, SfuPlan};
use photon_platform::call_media::{ParticipantId, SfuAddress};
use serde_json::{Value, json};

fn home() -> HomeSfu {
    HomeSfu {
        service_url: "https://jwt.home.test".to_owned(),
        server_name: "home.test".to_owned(),
        url: "wss://sfu.home.test".to_owned(),
    }
}

fn member(user: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: "DEV".to_owned(),
    }
}

fn at(service_url: Option<&str>, url: Option<&str>, server_name: &str) -> SfuAddress {
    SfuAddress {
        service_url: service_url.map(str::to_owned),
        url: url.map(str::to_owned),
        server_name: server_name.to_owned(),
    }
}

fn service(url: &str, server_name: &str) -> SfuAddress {
    at(Some(url), None, server_name)
}

fn plan(members: &[(ParticipantId, SfuAddress)]) -> SfuPlan {
    SfuPlan::new(&home(), members, &BTreeSet::new())
}

#[test]
fn everyone_on_our_own_server_needs_no_other() {
    let bob = member("@bob:home.test");
    let plan = plan(&[(bob.clone(), service("https://jwt.home.test/", "home.test"))]);
    assert_eq!(plan.route(&bob), &Route::Home);
    assert!(plan.remotes().is_empty());
}

#[test]
fn members_of_one_other_server_share_its_connection() {
    let (carol, dave) = (member("@carol:away.test"), member("@dave:away.test"));
    let away = service("https://jwt.away.test", "away.test");
    let plan = plan(&[
        (carol.clone(), away.clone()),
        // The same service written with a slash is the same LiveKit room.
        (dave.clone(), service("https://jwt.away.test/", "away.test")),
    ]);
    let key = SfuKey::Service("https://jwt.away.test".to_owned());
    assert_eq!(plan.route(&carol), &Route::Remote(key.clone()));
    assert_eq!(plan.route(&dave), &Route::Remote(key.clone()));
    assert_eq!(plan.remotes().len(), 1);
    assert_eq!(plan.remotes().get(&key), Some(&away));
}

#[test]
fn each_other_server_gets_its_own_connection() {
    let plan = plan(&[
        (
            member("@a:one.test"),
            service("https://jwt.one.test", "one.test"),
        ),
        (
            member("@b:two.test"),
            service("https://jwt.two.test", "two.test"),
        ),
    ]);
    assert_eq!(plan.remotes().len(), 2);
}

#[test]
fn a_member_naming_only_the_sfu_is_reached_through_our_homeserver() {
    let carol = member("@carol:away.test");
    let plan = plan(&[(
        carol.clone(),
        at(None, Some("wss://sfu.away.test"), "away.test"),
    )]);
    assert_eq!(
        plan.route(&carol),
        &Route::Remote(SfuKey::Homeserver {
            url: "wss://sfu.away.test".to_owned(),
            server_name: "away.test".to_owned(),
        })
    );
}

#[test]
fn the_token_service_is_preferred_and_an_unsafe_one_is_passed_over() {
    let url = Some("wss://sfu.away.test");
    let (both, fallen_back) = (member("@both:away.test"), member("@plain:away.test"));
    let plan = plan(&[
        (
            both.clone(),
            at(Some("https://jwt.away.test"), url, "away.test"),
        ),
        (
            fallen_back.clone(),
            at(Some("http://jwt.away.test"), url, "away.test"),
        ),
    ]);
    assert!(matches!(
        plan.route(&both),
        Route::Remote(SfuKey::Service(_))
    ));
    assert!(matches!(
        plan.route(&fallen_back),
        Route::Remote(SfuKey::Homeserver { .. })
    ));
}

#[test]
fn our_own_sfu_is_known_by_its_url_too_but_only_for_our_homeserver() {
    let ours = member("@bob:home.test");
    let sharing = member("@carol:away.test");
    let url = Some("wss://sfu.home.test/");
    let plan = plan(&[
        (ours.clone(), at(None, url, "home.test")),
        // Two homeservers on one SFU still use a LiveKit room each.
        (sharing.clone(), at(None, url, "away.test")),
    ]);
    assert_eq!(plan.route(&ours), &Route::Home);
    assert!(matches!(plan.route(&sharing), Route::Remote(_)));
}

#[test]
fn an_insecure_or_empty_address_is_refused() {
    for sfu in [
        service("http://jwt.away.test", "away.test"),
        service("file:///etc/passwd", "away.test"),
        service("https://", "away.test"),
        at(None, Some("ws://sfu.away.test"), "away.test"),
        at(None, None, "away.test"),
    ] {
        let who = member("@carol:away.test");
        let plan = plan(&[(who.clone(), sfu.clone())]);
        assert_eq!(
            plan.route(&who),
            &Route::Refused(Refusal::Insecure),
            "{sfu:?}"
        );
        assert!(plan.remotes().is_empty(), "{sfu:?}");
    }
}

#[test]
fn an_sfu_named_by_its_web_address_is_dialled_too() {
    let carol = member("@carol:away.test");
    let secure = at(None, Some("https://sfu.away.test"), "away.test");
    let plain = at(None, Some("http://sfu.away.test"), "away.test");
    let key = SfuKey::Homeserver {
        url: "https://sfu.away.test".to_owned(),
        server_name: "away.test".to_owned(),
    };
    assert_eq!(
        plan(&[(carol.clone(), secure)]).route(&carol),
        &Route::Remote(key)
    );
    assert_eq!(
        plan(&[(carol.clone(), plain)]).route(&carol),
        &Route::Refused(Refusal::Insecure)
    );
}

#[test]
fn a_plain_text_test_stack_may_use_plain_text_servers() {
    let home = HomeSfu {
        service_url: "http://localhost:8090".to_owned(),
        ..home()
    };
    let who = member("@carol:away.test");
    let sfu = service("http://localhost:8091", "away.test");
    let plan = SfuPlan::new(&home, &[(who.clone(), sfu)], &BTreeSet::new());
    assert!(matches!(plan.route(&who), Route::Remote(_)));
}

#[test]
fn someone_with_no_address_is_looked_for_at_home() {
    assert_eq!(plan(&[]).route(&member("@who:away.test")), &Route::Home);
}

#[test]
fn a_flood_of_servers_is_cut_off_without_dropping_the_ones_in_use() {
    // Sorts after every flooding address, so only being in use can save it.
    let friend = member("@friend:zz.test");
    let friends_sfu = service("https://zz.test", "zz.test");
    let mut members = vec![(friend.clone(), friends_sfu)];
    for n in 0..MAX_REMOTE_SFUS {
        members.push((
            member(&format!("@flood{n}:a{n}.test")),
            service(&format!("https://a{n}.test"), &format!("a{n}.test")),
        ));
    }
    let friends_key = SfuKey::Service("https://zz.test".to_owned());

    let unknown = SfuPlan::new(&home(), &members, &BTreeSet::new());
    assert_eq!(unknown.remotes().len(), MAX_REMOTE_SFUS);
    assert_eq!(unknown.route(&friend), &Route::Refused(Refusal::TooMany));

    let in_use = SfuPlan::new(&home(), &members, &BTreeSet::from([friends_key.clone()]));
    assert_eq!(in_use.remotes().len(), MAX_REMOTE_SFUS);
    assert_eq!(in_use.route(&friend), &Route::Remote(friends_key));
}

fn membership_with(foci: &Value) -> Option<Membership> {
    let content = json!({"application": "m.call", "device_id": "DEV", "foci_preferred": foci});
    let event = StateEvent {
        event_type: "org.matrix.msc3401.call.member",
        state_key: "_@carol:away.test:8448_DEV_m.call",
        sender: "@carol:away.test:8448",
        origin_server_ts: 1,
        content: &content,
    };
    match parse_member_event(&event).expect("a membership") {
        Parsed::Joined(member) => Some(member),
        Parsed::Left => None,
    }
}

fn address_in(foci: &Value) -> Option<SfuAddress> {
    membership_with(foci)?.sfu_address()
}

#[test]
fn a_transport_that_is_not_livekit_is_passed_over() {
    let mesh = json!({"type": "full_mesh", "url": "wss://mesh.away.test"});
    assert_eq!(address_in(&json!([mesh])), None);
    let member = membership_with(&json!([mesh])).expect("still a member");
    assert_eq!(member.backend_identities(), Vec::<String>::new());
    assert_eq!(
        address_in(&json!([
            mesh,
            {"type": "livekit", "livekit_service_url": "https://jwt.away.test"},
        ])),
        Some(service("https://jwt.away.test", "away.test:8448"))
    );
}

#[test]
fn a_membership_names_its_sfu_and_the_server_that_runs_it() {
    assert_eq!(
        address_in(&json!([{"type": "livekit", "livekit_service_url": "https://jwt.away.test"}])),
        Some(service("https://jwt.away.test", "away.test:8448"))
    );
    assert_eq!(
        address_in(&json!([
            {"type": "livekit", "livekit_service_url": "https://old.test"},
            {"type": "m.livekit", "url": "wss://sfu.other.test", "server_name": "other.test"},
        ])),
        Some(at(None, Some("wss://sfu.other.test"), "other.test")),
        "the accepted transport type wins, and may name another server"
    );
    assert_eq!(address_in(&json!([{"type": "livekit"}])), None);
}

#[test]
fn the_server_name_keeps_its_port() {
    assert_eq!(server_name_of("@a:x.test:8448"), "x.test:8448");
    assert_eq!(server_name_of("nonsense"), "");
}
