//! A stage in a call (spec 021 B24), through the shell over the fakes.

mod support;

use std::collections::BTreeSet;

use photon_api::UserId;
use photon_client::CallStage;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::members::CallMembers;
use photon_core::call::stage::Speakers;
use photon_core::{FakeCallCommand, FakeCore, FakePort};
use photon_iced::call_stage::{END, HAVE_LISTEN, LET_SPEAK, LISTENING, SET_UP, SPEAKING};
use photon_iced::shell::{Message, Shell};
use photon_iced::stage::StageMsg;
use photon_platform::call_media::ParticipantId;
use support::{
    USER, call_offers, click, client, pick_in_call, room, send, settle_shows, settle_until, shell_with_port, shows,
};

const ROOM: &str = "!general:example.org";
const AMY: &str = "@amy:example.org";
const NOT_CHANGED: &str = "Who may speak in the call could not be changed.";

fn people(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// In a call with Amy, `host` being the one who may change its stage.
fn in_call(host: &str, on: bool) -> (Shell<FakeCore>, FakePort) {
    let general = room(ROOM, "General");
    let (mut shell, port) = shell_with_port(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    port.set_stage(CallStage {
        on,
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
        own: None,
        others: vec![ParticipantId {
            user_id: AMY.to_owned(),
            device_id: "AMY".to_owned(),
        }],
    };
    calls.publish_detail(detail);
    settle_until(&mut shell, "Amy", |shell| shows(shell, "amy"));
    (shell, port)
}

#[test]
fn a_host_sets_up_a_stage_and_lets_somebody_speak() {
    let (mut shell, port) = in_call(USER, false);
    pick_in_call(&mut shell, SET_UP);
    settle_until(&mut shell, "the stage", |_| port.stage().on);

    send(
        &mut shell,
        Message::Stage(StageMsg::ToggleMenu(UserId::new(AMY))),
    );
    click(&mut shell, LET_SPEAK);
    settle_until(&mut shell, "Amy may speak", |_| {
        port.stage().invited == people(&[AMY])
    });
    let heard = FakeCallCommand::Speakers(Speakers::only(people(&[AMY, USER])));
    settle_until(&mut shell, "Amy is heard", |_| {
        port.call_commands().contains(&heard)
    });

    click(&mut shell, HAVE_LISTEN);
    settle_until(&mut shell, "Amy listens", |_| {
        port.stage().invited.is_empty()
    });
    pick_in_call(&mut shell, END);
    settle_until(&mut shell, "no stage", |_| !port.stage().on);
}

#[test]
fn a_change_the_room_refuses_is_taken_back() {
    let (mut shell, port) = in_call(USER, false);
    assert!(call_offers(&mut shell, SET_UP));
    port.refuse_call_reactions(true);
    pick_in_call(&mut shell, SET_UP);
    settle_shows(&mut shell, NOT_CHANGED);
    assert!(call_offers(&mut shell, SET_UP));
}

#[test]
fn a_listener_sends_nothing_until_a_host_lets_them_speak() {
    let (mut shell, port) = in_call(AMY, true);
    settle_shows(&mut shell, LISTENING);
    assert!(!call_offers(&mut shell, END) && !call_offers(&mut shell, SET_UP));
    let unmute = || {
        let mut sent = port.call_commands();
        sent.retain(|sent| *sent == FakeCallCommand::Microphone { muted: false });
        sent.len()
    };
    shell
        .core()
        .calls()
        .send(CallControlRequest::SetMuted(false));
    settle_shows(
        &mut shell,
        "This call has a stage and you are listening. Raise your hand to ask to speak.",
    );
    assert_eq!(unmute(), 0);

    port.set_stage(CallStage {
        invited: people(&[USER]),
        ..port.stage()
    });
    settle_shows(&mut shell, SPEAKING);
    settle_shows(
        &mut shell,
        "You can speak on the stage now. Your microphone is still off.",
    );
    shell
        .core()
        .calls()
        .send(CallControlRequest::SetMuted(false));
    settle_until(&mut shell, "the microphone", |_| unmute() == 1);
}
