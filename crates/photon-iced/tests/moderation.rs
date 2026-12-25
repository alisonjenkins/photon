//! Moderating people from their profile card in the iced window (spec 015 US13), over the real
//! core and its in-memory back-end.
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use iced::futures::executor::block_on;
use photon_client::fake::{FakeClient, Operation};
use photon_client::{Moderation, RoomMember, RoomPowers, RoomSummary};
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::moderation::ModerationMsg;
use photon_iced::shell::{Message, Shell};
use support::{USER, click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const BOB: &str = "@bob:example.org";

fn member(user_id: &str, name: &str, power_level: i64) -> RoomMember {
    RoomMember {
        user_id: user_id.to_owned(),
        display_name: Some(name.to_owned()),
        avatar: None,
        power_level,
    }
}

/// General's member list is open; the user has `own_level` there.
fn in_general(own_level: i64) -> (Shell<FakeCore>, FakeClient) {
    let general = RoomSummary {
        powers: RoomPowers {
            moderate: own_level >= 50,
            ..RoomPowers::default()
        },
        ..room(GENERAL, "General")
    };
    let client = client().with_room(general, Vec::new()).with_members(
        GENERAL,
        vec![member(USER, "Alice", own_level), member(BOB, "Bob", 0)],
    );
    let server = client.clone();
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Members");
    (shell, server)
}

#[test]
fn an_admin_bans_someone_and_lets_them_back_in() {
    let (mut shell, server) = in_general(100);
    click(&mut shell, "Bob");
    assert!(shows(&shell, "In General"), "the card has no room section");
    click(&mut shell, "Ban from room");
    assert!(server.moderated().is_empty(), "banned without asking");
    let reason = ModerationMsg::Reason("spam".to_owned());
    send(&mut shell, Message::Moderation(reason));
    click(&mut shell, "Ban");

    let reason = Some("spam".to_owned());
    let ban = Moderation::Ban { reason };
    let done = |what| (GENERAL.to_owned(), BOB.to_owned(), what);
    assert_eq!(server.moderated(), [done(ban.clone())]);
    assert!(shows(&shell, "Banned"), "the card does not say so");

    click(&mut shell, "Lift ban");
    click(&mut shell, "Unban");
    assert_eq!(server.moderated(), [done(ban), done(Moderation::Unban)]);
    assert!(shows(&shell, "Not in the room"));
}

#[test]
fn an_ordinary_member_sees_a_role_and_no_buttons() {
    let (mut shell, _) = in_general(0);
    click(&mut shell, "Bob");
    assert!(shows(&shell, "Member"), "the role is not shown");
    for words in ["Remove from room", "Ban from room", "Make moderator"] {
        assert!(!shows(&shell, words), "{words:?} is offered");
    }
}

#[test]
fn lowering_ones_own_role_warns_first_and_escape_only_closes_the_question() {
    let (mut shell, server) = in_general(100);
    click(&mut shell, "Alice (you)");
    click(&mut shell, "Make moderator");
    assert!(shows(
        &shell,
        photon_api::moderation::ModerationWarning::OwnRole.text()
    ));
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(shows(&shell, "Close profile"), "Escape closed the card too");
    assert!(server.moderated().is_empty());
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "Close profile"), "the card stayed open");
}

#[test]
fn a_refused_removal_says_why_and_can_be_tried_again() {
    let (mut shell, server) = in_general(100);
    server.fail_next(Operation::Moderate, "the server is down");
    click(&mut shell, "Bob");
    click(&mut shell, "Remove from room");
    click(&mut shell, "Remove");
    let why = "Changing their place in the room failed. The log has details.";
    assert!(shows(&shell, why), "the question does not say why");
    click(&mut shell, "Remove");
    assert!(shows(&shell, "Not in the room"), "the second try failed");
}

#[test]
fn an_invited_person_is_listed_and_the_invite_taken_back_from_their_card() {
    const ZOE: &str = "@zoe:example.org";
    let (mut shell, server) = in_general(100);
    server.set_invited(GENERAL, ZOE);
    send(&mut shell, Message::CloseMembers);
    click(&mut shell, "Members");
    assert!(shows(&shell, "Members — 2"), "someone invited is counted");
    assert!(shows(&shell, "Invited — 1"));
    click(&mut shell, ZOE);
    click(&mut shell, "Take back invite");
    click(&mut shell, "Take back");
    let removed = Moderation::Remove { reason: None };
    let done = (GENERAL.to_owned(), ZOE.to_owned(), removed);
    assert_eq!(server.moderated(), [done]);
    assert!(!shows(&shell, "Invited — 1"));
}

#[test]
fn someone_is_timed_out_for_a_day_and_let_back_early() {
    let (mut shell, server) = in_general(100);
    click(&mut shell, "Bob");
    click(&mut shell, "Time out…");
    assert!(shows(&shell, "Time Bob out of General for 1 hour?"));
    click(&mut shell, "1 day");
    assert!(shows(&shell, "Time Bob out of General for 1 day?"));
    click(&mut shell, "Time out");
    let timeouts = block_on(server.timeouts()).expect("read");
    assert_eq!(timeouts.len(), 1);
    assert!(!shows(&shell, "Make moderator"));

    click(&mut shell, "End timeout");
    click(&mut shell, "End timeout");
    assert!(block_on(server.timeouts()).expect("read").is_empty());
    assert!(shows(&shell, "Make moderator"));
}
