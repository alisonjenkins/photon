//! The breakout rooms of a call (spec 021 B25), through the shell over the fakes.

mod support;

use std::collections::BTreeSet;

use photon_api::UserId;
use photon_client::CallGroups;
use photon_client::CallStage;
use photon_core::call::members::CallMembers;
use photon_core::{FakeCore, FakePort};
use photon_iced::breakout::{END, OPEN, SPLIT};
use photon_iced::shell::{Message, Shell};
use photon_iced::stage::StageMsg;
use photon_platform::call_media::ParticipantId;
use support::{
    USER, call_offers, click, client, pick_in_call, room, send, settle_shows, settle_until, shell_with_port, shows,
};

const ROOM: &str = "!general:example.org";
const AMY: &str = "@amy:example.org";
const BOB: &str = "@bob:example.org";

fn people(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// In a call with Amy and Bob, `host` being the one who may change its stage.
fn in_call(host: &str) -> (Shell<FakeCore>, FakePort) {
    let general = room(ROOM, "General");
    let (mut shell, port) = shell_with_port(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    port.set_stage(CallStage {
        on: false,
        invited: BTreeSet::new(),
        hosts: people(&[host]),
    });
    click(&mut shell, "General");
    settle_shows(&mut shell, "Voice call");
    click(&mut shell, "Voice call");
    settle_shows(&mut shell, "In the call.");
    let calls = shell.core().calls();
    let mut detail = calls.detail().1;
    detail.members = CallMembers {
        own: Some(ParticipantId {
            user_id: USER.to_owned(),
            device_id: "ME".to_owned(),
        }),
        others: [(AMY, "AMY"), (BOB, "BOB")]
            .map(|(user, device)| ParticipantId {
                user_id: user.to_owned(),
                device_id: device.to_owned(),
            })
            .to_vec(),
    };
    calls.publish_detail(detail);
    settle_until(&mut shell, "Amy", |shell| shows(shell, "amy"));
    (shell, port)
}

#[test]
fn a_host_splits_the_call_moves_somebody_and_brings_everybody_back() {
    let (mut shell, port) = in_call(USER);
    pick_in_call(&mut shell, OPEN);
    click(&mut shell, "No time limit");
    assert!(shows(&shell, "For 5 min"));
    click(&mut shell, SPLIT);
    settle_until(&mut shell, "the rooms", |_| port.groups().groups.len() == 2);
    let split = port.groups();
    assert!(split.ends_ms.is_some());
    assert!(
        split.groups.iter().all(|group| group.len() == 1),
        "{split:?}"
    );
    settle_shows(&mut shell, "5 min left");
    assert!(shows(&shell, "Main room") && shows(&shell, "Group 2 (1)"));

    let amy = UserId::new(AMY);
    send(
        &mut shell,
        Message::Stage(StageMsg::ToggleMenu(amy.clone())),
    );
    send(&mut shell, Message::Stage(StageMsg::MoveTo(amy, None)));
    settle_until(&mut shell, "Amy in the main room", |_| {
        port.groups().groups.concat() == [BOB]
    });
    click(&mut shell, END);
    settle_until(&mut shell, "everybody back", |_| {
        port.groups() == CallGroups::default()
    });
    assert!(call_offers(&mut shell, OPEN));
}

#[test]
fn somebody_in_a_room_sees_its_people_alone() {
    let (mut shell, port) = in_call(AMY);
    assert!(!call_offers(&mut shell, OPEN));
    assert!(shows(&shell, "bob"));
    port.set_groups(CallGroups {
        groups: vec![vec![USER.to_owned(), AMY.to_owned()], vec![BOB.to_owned()]],
        ends_ms: None,
    });
    settle_shows(&mut shell, "Group 1");
    settle_shows(
        &mut shell,
        "You are in a breakout room now. Those who use another app than Photon can still hear you.",
    );
    assert!(shows(&shell, "amy") && !shows(&shell, "bob"));
    assert!(!shows(&shell, END));
}
