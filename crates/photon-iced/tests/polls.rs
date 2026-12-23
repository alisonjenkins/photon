//! Voting in, starting and ending polls in the iced window, over the real core and its in-memory
//! back-end.

mod support;

use photon_api::RoomId;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::polls::END_NOW;
use photon_iced::polls::END_POLL;
use photon_iced::polls::POLL;
use photon_iced::polls::PollsMsg;
use photon_iced::polls::START;
use photon_iced::polls::TITLE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::own_poll;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// General open, with one poll of this account's in it.
fn opened() -> (Shell<FakeCore>, FakeClient) {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![own_poll("poll", "Lunch?", &["Noodles", "Soup"])],
    );
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    (shell, client)
}

#[test]
fn a_press_votes_another_moves_the_vote_and_ending_shows_the_winner() {
    let (mut shell, _) = opened();
    assert!(shows(&shell, "Lunch?") && shows(&shell, "1 vote."));

    click(&mut shell, "Soup");
    assert!(shows(&shell, "Your vote") && shows(&shell, "2 votes."));
    click(&mut shell, "Noodles");
    assert!(shows(&shell, "100%"), "the vote did not move");

    click(&mut shell, END_POLL);
    click(&mut shell, END_NOW);
    assert!(shows(&shell, "Poll ended. 2 votes."));
    assert!(shows(&shell, "Most votes, 100%"));
    assert!(!shows(&shell, END_POLL));
}

#[test]
fn a_poll_is_written_on_its_card_and_shows_in_the_room() {
    let (mut shell, client) = opened();
    click(&mut shell, POLL);
    assert!(shows(&shell, TITLE));
    assert!(!shows(&shell, START), "an empty poll can be started");
    for message in [
        PollsMsg::Question("Dinner?".to_owned()),
        PollsMsg::Answer(0, "Curry".to_owned()),
        PollsMsg::Answer(1, "Pie".to_owned()),
    ] {
        send(&mut shell, Message::Polls(message));
    }

    client.fail_next(Operation::CreatePoll, "no");
    click(&mut shell, START);
    assert!(shows(&shell, "The poll could not be started."));

    click(&mut shell, START);
    assert!(!shows(&shell, TITLE), "the card stays open");
    assert!(shows(&shell, "Dinner?") && shows(&shell, "Pie"));
}
