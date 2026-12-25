//! Searching messages in the iced window: Ctrl+F or the Search button opens the page, typing
//! lists what matches, and choosing a result shows that message in its room.
#![allow(clippy::panic, reason = "a test that panics is a failing test")]

mod support;

use photon_api::room_info::RoomInfoApi as _;
use photon_api::search::SearchApi as _;
use photon_api::search::SearchVm;
use photon_api::settings::Control;
use photon_api::settings::SettingsApi as _;
use photon_client::ItemBody;
use photon_client::Mention;
use photon_client::MentionTarget;
use photon_client::Reaction;
use photon_client::Reactor;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::jump::SHOW_LATEST;
use photon_iced::search::ALL_ROOMS;
use photon_iced::search::CLOSE;
use photon_iced::search::MENTIONS;
use photon_iced::search::MORE;
use photon_iced::search::REACTIONS;
use photon_iced::search::SearchMsg;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::shortcuts::Pressed;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

/// General with twenty old messages and one new one, and Random with one.
fn rooms() -> FakeClient {
    let mut old: Vec<_> = (0..20)
        .map(|at| message_from_bob(&format!("m{at}"), &format!("old {at}")))
        .collect();
    old.insert(4, message_from_bob("lunch", "a big lunch"));
    client()
        .with_room(room(GENERAL, "General"), vec![message_from_bob("n", "newest")])
        .with_history(GENERAL, old)
        .with_room(
            room(RANDOM, "Random"),
            vec![message_from_bob("r", "no lunch here")],
        )
}

fn opened(client: FakeClient) -> Shell<FakeCore> {
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

fn typed(shell: &mut Shell<FakeCore>, text: &str) {
    send(shell, Message::Search(SearchMsg::Typed(text.to_owned())));
}

fn search(shell: &Shell<FakeCore>) -> SearchVm {
    let search = shell.core().search().snapshot().as_ref().clone();
    search.unwrap_or_else(|| panic!("the search is closed"))
}

/// The number of results shown.
fn results(shell: &Shell<FakeCore>) -> usize {
    search(shell).hits.len()
}

#[test]
fn a_result_opens_the_timeline_at_an_old_message() {
    let mut shell = opened(rooms());
    assert!(!shows(&shell, "a big lunch"), "the message was loaded already");
    click(&mut shell, "Search");
    typed(&mut shell, "lun");
    assert_eq!(results(&shell), 1, "only this room is searched");

    let first = chosen(&shell, 0);
    send(&mut shell, first);

    assert!(shows(&shell, "a big lunch"), "the message is not on screen");
    assert!(shows(&shell, SHOW_LATEST));
    assert!(shows(&shell, CLOSE), "the results went away");
}

/// Choosing the result at `at`.
fn chosen(shell: &Shell<FakeCore>, at: usize) -> Message {
    let search = search(shell);
    let Some(hit) = search.hits.get(at) else {
        panic!("there is no result {at}");
    };
    Message::Search(SearchMsg::Chosen(hit.room.clone(), hit.event.clone()))
}

#[test]
fn every_room_can_be_searched_and_a_result_opens_its_room() {
    let mut shell = opened(rooms());
    click(&mut shell, "Search");
    typed(&mut shell, "lunch");
    click(&mut shell, ALL_ROOMS);
    assert_eq!(results(&shell), 2);
    assert!(shows(&shell, "in Random"));

    let here = (0..2)
        .map(|at| chosen(&shell, at))
        .find(|message| matches!(message, Message::Search(SearchMsg::Chosen(room, _)) if room.as_str() == RANDOM));
    let Some(here) = here else {
        panic!("Random's message is not listed");
    };
    send(&mut shell, here);
    assert!(shows(&shell, "no lunch here"), "Random did not open");
}

#[test]
fn ctrl_f_opens_the_search_and_escape_closes_it() {
    let mut shell = opened(rooms());
    let ctrl_f = Pressed {
        key: photon_api::keymap::Key::F,
        modifiers: iced::keyboard::Modifiers::CTRL,
    };
    send(&mut shell, Message::Pressed(ctrl_f));
    assert!(shows(&shell, CLOSE));

    send(&mut shell, Message::Escape(iced::window::Id::unique()));
    assert!(!shows(&shell, CLOSE));
}

#[test]
fn the_search_and_the_other_pages_take_each_others_place() {
    let mut shell = opened(rooms());
    click(&mut shell, "Members");
    click(&mut shell, "Search");
    assert!(shows(&shell, CLOSE) && !shows(&shell, "Close members"));
    click(&mut shell, "Members");
    assert!(!shows(&shell, CLOSE) && shows(&shell, "Close members"));

    click(&mut shell, "Room info");
    click(&mut shell, "Search");
    assert!(shows(&shell, CLOSE));
    let panel = shell.core().room_info().snapshot();
    assert!(panel.is_none(), "the room panel is still open");
    click(&mut shell, "Room info");
    assert!(!shows(&shell, CLOSE) && shows(&shell, "Close room info"));
}

#[test]
fn a_suggested_filter_goes_in_the_field() {
    let mut shell = opened(rooms());
    click(&mut shell, "Search");
    click(&mut shell, "has:");
    assert!(shows(&shell, "has:link"), "what it takes is not offered");
    typed(&mut shell, "is:odd");
    assert!(shows(
        &shell,
        "“is:odd” is not something Photon can search by."
    ));
}

#[test]
fn older_results_are_added_to_the_first() {
    let mut shell = opened(rooms());
    click(&mut shell, "Search");
    typed(&mut shell, "old");
    assert_eq!(results(&shell), 3);
    click(&mut shell, MORE);
    assert_eq!(results(&shell), 6);
}

#[test]
fn mentions_are_listed_with_no_room_open_and_lead_to_their_message() {
    let mut to_me = message_from_bob("me", "are you coming?");
    if let ItemBody::Event(event) = &mut to_me.body {
        event.mentions = vec![Mention {
            target: MentionTarget::User(support::USER.to_owned()),
            start: 0,
            end: 0,
        }];
    }
    let client = client()
        .with_room(room(GENERAL, "General"), vec![message_from_bob("n", "newest")])
        .with_room(room(RANDOM, "Random"), vec![to_me]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, MENTIONS);

    assert_eq!(results(&shell), 1);
    assert!(shows(&shell, "in Random"));
    let mention = chosen(&shell, 0);
    send(&mut shell, mention);
    assert!(shows(&shell, "are you coming?"), "Random did not open");
    assert!(shows(&shell, CLOSE), "the list of mentions went away");
}

#[test]
fn reactions_to_my_messages_are_listed_beside_the_mentions() {
    let mut mine = message_from_bob("mine", "I made a cake");
    if let ItemBody::Event(event) = &mut mine.body {
        support::USER.clone_into(&mut event.sender.user_id);
        event.reactions = vec![Reaction {
            key: "🎂".to_owned(),
            count: 1,
            mine: false,
            others: vec![Reactor {
                user_id: "@ann:example.org".to_owned(),
                display_name: Some("Ann".to_owned()),
            }],
        }];
    }
    let client = client()
        .with_room(room(GENERAL, "General"), vec![message_from_bob("n", "newest")])
        .with_room(room(RANDOM, "Random"), vec![mine]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, MENTIONS);
    assert_eq!(results(&shell), 0);

    click(&mut shell, REACTIONS);

    assert_eq!(results(&shell), 1);
    assert!(shows(&shell, "Ann reacted with 🎂"));
    let reaction = chosen(&shell, 0);
    send(&mut shell, reaction);
    assert!(shows(&shell, "I made a cake"), "Random did not open");
}

#[test]
fn a_search_that_fails_says_so() {
    let client = rooms();
    client.fail_next(Operation::SearchMessages, "no");
    let mut shell = opened(client);
    click(&mut shell, "Search");
    typed(&mut shell, "old");
    assert!(shows(
        &shell,
        "Searching messages failed. The log has details."
    ));
    typed(&mut shell, "old ");
    assert_eq!(results(&shell), 3, "the next search does not work");
}

#[test]
fn choosing_to_keep_more_history_reads_it_at_once() {
    let client = rooms();
    let mut shell = opened(client);
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    click(&mut shell, "Message search");
    assert!(shows(&shell, "Keep messages on this device"));
    shell.core().port().take_requests();
    let choose = photon_api::settings::Edit::Choose(1);
    send(
        &mut shell,
        Message::Settings(SettingsMsg::Edit {
            page: "search",
            row: "keep",
            edit: choose,
        }),
    );
    send(&mut shell, Message::CoreChanged);
    let settings = shell.core().settings().snapshot();
    let chosen = settings.pages.iter().flat_map(|page| &page.rows).any(|row| {
        row.id == "keep" && matches!(row.control, Control::Choice { selected: 1, .. })
    });
    assert!(chosen, "a year is not the choice shown");
    let asked = shell.core().port().take_requests();
    assert!(asked.contains(&"index_messages year"), "asked for {asked:?}");
}

#[test]
fn the_settings_show_the_index_and_clear_it() {
    let mut shell = opened(rooms());
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    click(&mut shell, "Message search");
    assert!(shows(&shell, "3.5 MB"));
    click(&mut shell, "Clear");
    assert!(shows(&shell, "Nothing yet"));
}
