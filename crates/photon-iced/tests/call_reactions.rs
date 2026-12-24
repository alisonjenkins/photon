//! Raised hands and emoji in the iced call (spec 021 C5): the bar's controls, and what the
//! others' tiles wear.

mod support;

use photon_api::UserId;
use photon_api::calls::ParticipantRow;
use photon_api::frontend::CallReactionsView as _;
use photon_client::CallReaction;
use photon_client::RaisedHand;
use photon_core::FakeCore;
use photon_core::FakePort;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::settle_shows;
use support::shell_with_port;
use support::shows;

const GENERAL: &str = "!general:example.org";
const BOB: &str = "@bob:example.org";
const PARTY: &str = "\u{1f389}";

fn in_a_call() -> (Shell<FakeCore>, FakePort) {
    let busy = photon_client::RoomSummary {
        call: vec![photon_client::CallMember {
            user_id: BOB.to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    };
    let (mut shell, port) = shell_with_port(client().with_room(busy, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    (shell, port)
}

#[test]
fn the_hand_goes_up_and_down_with_the_bars_control() {
    let (mut shell, port) = in_a_call();
    click(&mut shell, "Raise hand");
    settle_shows(&mut shell, "Lower hand");
    assert!(shows(&shell, "In the call. \u{270b} alice"));
    assert_eq!(port.hands().len(), 1);

    click(&mut shell, "Lower hand");
    settle_shows(&mut shell, "Raise hand");
    assert!(shows(&shell, "In the call."));
    assert!(port.hands().is_empty());
}

#[test]
fn react_opens_the_emoji_and_a_pick_sends_it_and_closes_them() {
    let (mut shell, port) = in_a_call();
    assert!(!shows(&shell, PARTY));
    click(&mut shell, "React");
    assert!(shows(&shell, PARTY) && shows(&shell, "\u{1f44d}"));
    click(&mut shell, PARTY);
    assert!(!shows(&shell, "\u{1f44d}"), "the menu stayed open");
    assert_eq!(
        port.sent_call_reactions(),
        [(GENERAL.to_owned(), PARTY.to_owned())]
    );
}

#[test]
fn a_press_that_did_not_reach_the_others_says_so() {
    let (mut shell, port) = in_a_call();
    port.refuse_call_reactions(true);
    click(&mut shell, "Raise hand");
    settle_shows(&mut shell, "Your hand was not raised. Try again.");
    assert!(shows(&shell, "Raise hand"));
}

#[test]
fn someone_elses_hand_shows_beside_the_status() {
    let (mut shell, port) = in_a_call();
    port.deliver_call_reaction(CallReaction::Hand {
        room_id: GENERAL.to_owned(),
        hand: RaisedHand {
            event_id: "$hand".to_owned(),
            user_id: BOB.to_owned(),
            membership: "$bob".to_owned(),
            raised_ms: 1,
        },
    });
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "In the call. \u{270b} bob"));
    assert!(shows(&shell, "Raise hand"), "the user's own is down");
}

#[test]
fn a_tile_wears_the_hand_with_its_place_and_the_emoji() {
    use photon_api::call_reactions::{CallReactionsVm, ShownReaction};
    use photon_api::calls::{CallStatus, CallVm};
    use photon_api::frontend::CallView as _;

    let mut area = photon_iced::call::CallArea::default();
    area.show_call(&CallVm {
        status: CallStatus::Connected,
        participants: [ParticipantRow {
            me: false,
            user: UserId::new(BOB),
            speaking: false,
            microphone_muted: false,
            deafened: false,
            music: false,
            connection: photon_api::calls::LinkQuality::Fine,
        }]
        .into(),
        ..CallVm::default()
    });
    let faces = photon_iced::tile_chrome::Faces::default();
    let find = |area: &photon_iced::call::CallArea, words: &str| {
        iced_test::simulator(area.view(&faces)).find(words).is_ok()
    };
    assert!(!find(&area, "\u{270b} 2"));
    area.show_call_reactions(&CallReactionsVm {
        hands: [UserId::new("@ana:example.org"), UserId::new(BOB)].into(),
        shown: [ShownReaction {
            user: UserId::new(BOB),
            emoji: PARTY.into(),
        }]
        .into(),
        ..CallReactionsVm::default()
    });
    assert!(find(&area, "\u{270b} 2"));
    assert!(find(&area, PARTY));
}
