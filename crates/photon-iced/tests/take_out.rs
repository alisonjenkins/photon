//! Taking somebody out of a call, and being taken out (spec 021 B9), through the shell over the
//! fakes.

mod support;

use photon_api::UserId;
use photon_client::RoomMember;
use photon_core::call::members::CallMembers;
use photon_core::{FakeCallCommand, FakeCore, FakePort};
use photon_iced::shell::{Message, Shell};
use photon_iced::stage::StageMsg;
use photon_platform::call_media::ParticipantId;
use support::{click, client, room, send, settle_shows, shell_with_port, shows};

const ROOM: &str = "!general:example.org";
const AMY: &str = "@amy:example.org";
const OFFER: &str = "Take out of the call";
const TAKEN: &str = "A moderator took you out of the call.";

/// In a call with Amy, whose level in the room is `level`; `moderates` says whether this user
/// moderates it.
fn in_call(moderates: bool, level: i64) -> (Shell<FakeCore>, FakePort) {
    let mut general = room(ROOM, "General");
    general.powers.moderate = moderates;
    let amy = RoomMember {
        user_id: AMY.to_owned(),
        power_level: level,
        display_name: None,
        avatar: None,
    };
    let (mut shell, port) = shell_with_port(
        client()
            .with_room(general, Vec::new())
            .with_members(ROOM, vec![amy]),
    );
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    settle_shows(&mut shell, "Voice call");
    click(&mut shell, "Voice call");
    settle_shows(&mut shell, "In the call.");
    told_to_leave(&shell, None);
    support::settle_until(&mut shell, "Amy", |shell| shows(shell, "amy"));
    (shell, port)
}

fn told_to_leave(shell: &Shell<FakeCore>, by: Option<&str>) {
    let calls = shell.core().calls();
    let mut detail = calls.detail().1;
    detail.told_to_leave = by.map(str::to_owned);
    detail.members = CallMembers {
        own: None,
        others: vec![ParticipantId {
            user_id: AMY.to_owned(),
            device_id: "AMY".to_owned(),
        }],
    };
    calls.publish_detail(detail);
}

fn open_menu(shell: &mut Shell<FakeCore>) {
    let amy = UserId::new(AMY);
    send(shell, Message::Stage(StageMsg::ToggleMenu(amy)));
}

#[test]
fn a_moderator_takes_somebody_out_with_two_presses() {
    let (mut shell, port) = in_call(true, 0);
    let asked = FakeCallCommand::TakeOut {
        user_id: AMY.to_owned(),
    };
    open_menu(&mut shell);
    click(&mut shell, OFFER);
    assert!(!port.call_commands().contains(&asked));
    click(&mut shell, "Press again to take them out");
    support::settle_until(&mut shell, "the word", |_| {
        port.call_commands().contains(&asked)
    });
    assert!(shows(
        &shell,
        "Asked. They leave if they use Photon and you may remove them."
    ));
}

#[test]
fn nobody_else_is_offered_it() {
    let (mut shell, _port) = in_call(false, 0);
    open_menu(&mut shell);
    assert!(shows(&shell, "Mute for me"));
    assert!(!shows(&shell, OFFER));
}

#[test]
fn a_moderators_word_ends_the_call_here_and_says_why() {
    let (mut shell, port) = in_call(false, 50);
    told_to_leave(&shell, Some(AMY));
    settle_shows(&mut shell, TAKEN);
    assert!(port.call_commands().contains(&FakeCallCommand::Leave));
}

#[test]
fn the_word_of_somebody_without_the_right_changes_nothing() {
    let (mut shell, port) = in_call(false, 0);
    told_to_leave(&shell, Some(AMY));
    for _ in 0..20 {
        send(&mut shell, Message::CoreChanged);
    }
    assert!(!port.call_commands().contains(&FakeCallCommand::Leave));
    assert!(!shows(&shell, TAKEN));
}
