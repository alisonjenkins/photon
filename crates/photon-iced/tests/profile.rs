//! A person's profile card in the iced window (spec 018), over the real core and its in-memory
//! back-end: clicking a sender's name opens their card, which fills in from their server.
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use iced::Point;
use iced::advanced::widget::operation;
use iced_test::simulator;
use photon_api::profiles::ProfileDraftField;
use photon_api::profiles::ProfileSaveFailure;
use photon_api::status_end::StatusEnd;
use photon_iced::cards::CardsMsg;
use photon_iced::profile::ProfileMsg;
use photon_iced::shell::Message;
use serde_json::{Value, json};
use support::selecting::copied;
use support::selecting::drag;
use support::{click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

fn signed_in_in_general() -> photon_iced::shell::Shell<photon_core::FakeCore> {
    let Value::Object(bob) = json!({
        "displayname": "Bob",
        "com.alisonjenkins.photon.about": "Likes trains",
        "m.tz": "Europe/London",
    }) else {
        panic!("an object")
    };
    let client = client().with_profile("@bob:example.org", bob).with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello there")],
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

#[test]
fn clicking_a_senders_name_opens_their_filled_in_card() {
    let mut shell = signed_in_in_general();
    assert!(!shows(&shell, "Close profile"), "a card is open already");

    click(&mut shell, "Bob");

    for words in [
        "Close profile",
        "@bob:example.org",
        "Likes trains",
        "Local time: 13:34 (Europe/London)",
    ] {
        assert!(shows(&shell, words), "the card does not show {words:?}");
    }
    assert!(
        !shows(&shell, "Loading profile…"),
        "the card still waits after the server answered"
    );
}

#[test]
fn their_username_is_selected_with_the_mouse_and_copied() {
    let mut shell = signed_in_in_general();
    click(&mut shell, "Bob");
    let mut ui = simulator(shell.view());
    let username = ui.find("@bob:example.org").expect("the username").bounds();

    let y = username.center_y();
    let end = Point::new(username.x + username.width - 0.5, y);
    drag(&mut ui, Point::new(username.x + 0.5, y), end);

    assert_eq!(copied(&mut ui), "@bob:example.org");
    assert_eq!(ui.into_messages().count(), 0, "the drag did something else too");
}

#[test]
fn what_the_card_says_of_them_is_selectable_and_its_buttons_are_not() {
    let mut shell = signed_in_in_general();
    click(&mut shell, "Bob");
    let mut ui = simulator(shell.view());
    ui.operate(&mut operation::black_box(&mut operation::text::select_all()));
    assert_eq!(
        copied(&mut ui),
        "Bob\n@bob:example.org\nLikes trains\nLocal time: 13:34 (Europe/London)"
    );
}

#[test]
fn a_press_on_the_card_keeps_it_open_and_one_beside_it_closes_it() {
    let mut shell = signed_in_in_general();
    click(&mut shell, "Bob");
    let pressed = |at: Option<Point>| {
        let mut ui = simulator(shell.view());
        let at = at.unwrap_or_else(|| ui.find("About me").expect("the heading").bounds().center());
        drag(&mut ui, at, at);
        ui.into_messages().collect::<Vec<_>>()
    };
    assert_eq!(pressed(None), []);
    assert_eq!(pressed(Some(Point::new(40.0, 300.0))), [Message::Cards(CardsMsg::Dismiss)]);
}

#[test]
fn the_card_shows_their_presence_and_keeps_it_fresh_while_open() {
    let watcher = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello there")],
    );
    watcher.set_seen_presence("@bob:example.org", photon_client::SeenPresence::Busy);
    let server = watcher.clone();
    let mut shell = shell(watcher);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "Bob");
    assert!(shows(&shell, "● Do not disturb"), "the card has no presence");

    server.set_seen_presence("@bob:example.org", photon_client::SeenPresence::Online);
    send(&mut shell, Message::PresenceRefreshed);
    assert!(
        shows(&shell, "● Online"),
        "a refresh did not fetch their presence again"
    );

    // Not while another window has the keyboard, and again once this one does.
    server.set_seen_presence("@bob:example.org", photon_client::SeenPresence::Unavailable);
    send(&mut shell, Message::WindowFocused(false));
    send(&mut shell, Message::PresenceRefreshed);
    assert!(shows(&shell, "● Online"), "it asked with nobody looking");
    send(&mut shell, Message::WindowFocused(true));
    send(&mut shell, Message::PresenceRefreshed);
    assert!(!shows(&shell, "● Online"), "it did not ask on return");
}

#[test]
fn my_card_picks_my_presence_and_sends_it() {
    let server = client()
        .with_busy_presence(true)
        .with_room(
            room(GENERAL, "General"),
            vec![message_from_bob("m1", "hello there")],
        );
    let mut shell = shell(server.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(
        &mut shell,
        Message::OpenProfile(photon_api::UserId::new(support::USER)),
    );
    assert!(shows(&shell, "✓ Online"), "online is not the starting choice");

    click(&mut shell, "Do not disturb");

    assert!(
        shows(&shell, "✓ Do not disturb"),
        "the picker does not mark the new choice"
    );
    assert_eq!(
        server.own_presence(),
        Some(photon_client::OwnPresence::Busy),
        "the choice never reached the server"
    );
}

#[test]
fn a_server_without_do_not_disturb_is_named_on_the_picker() {
    let server = client().with_busy_presence(false);
    let mut shell = shell(server.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(
        &mut shell,
        Message::OpenProfile(photon_api::UserId::new(support::USER)),
    );

    click(&mut shell, "Do not disturb");

    assert!(
        shows(
            &shell,
            "Your server has no Do Not Disturb, so others see you online. Photon stays quiet."
        ),
        "the picker hides that others still see online"
    );
    assert_eq!(
        server.own_presence(),
        Some(photon_client::OwnPresence::Online)
    );
}

#[test]
fn someone_elses_card_has_no_presence_picker() {
    let mut shell = signed_in_in_general();
    click(&mut shell, "Bob");
    assert!(!shows(&shell, "Your presence"), "Bob's card offers my picker");
}

#[test]
fn the_close_button_and_escape_each_close_the_card() {
    let mut shell = signed_in_in_general();

    click(&mut shell, "Bob");
    click(&mut shell, "Close profile");
    assert!(!shows(&shell, "Close profile"), "the button left it open");

    click(&mut shell, "Bob");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "Close profile"), "Escape left it open");
}

#[test]
fn editing_my_profile_saves_it_and_my_card_shows_it() {
    use photon_api::profiles::ProfileDraftField;
    use photon_iced::profile::ProfileMsg;

    let mut shell = signed_in_in_general();
    send(
        &mut shell,
        Message::OpenProfile(photon_api::UserId::new(support::USER)),
    );
    click(&mut shell, "Edit profile");
    send(
        &mut shell,
        Message::Profile(ProfileMsg::Field(ProfileDraftField::Name, "Alice".into())),
    );
    send(
        &mut shell,
        Message::Profile(ProfileMsg::Field(
            ProfileDraftField::About,
            "Builds Photon".into(),
        )),
    );
    send(
        &mut shell,
        Message::Profile(ProfileMsg::Field(
            ProfileDraftField::Pronouns,
            "she/her".into(),
        )),
    );
    let accounts = |typed: &str| {
        Message::Profile(ProfileMsg::Field(
            ProfileDraftField::GameAccounts,
            typed.into(),
        ))
    };
    send(&mut shell, accounts("Ali99"));
    click(&mut shell, "Save");
    let refused = ProfileSaveFailure::NotGameAccounts.to_string();
    assert!(shows(&shell, &refused), "it says how to write one");
    send(&mut shell, accounts("Steam: Ali99"));
    click(&mut shell, "Save");

    assert!(!shows(&shell, "Save"), "the editor stayed open");
    assert!(shows(&shell, "Steam: Ali99"), "the game account is missing");
    assert!(
        shows(&shell, "Alice"),
        "the card does not show the new name"
    );
    assert!(
        shows(&shell, "Builds Photon"),
        "the card does not show the new about"
    );
    assert!(
        shows(&shell, "she/her"),
        "the card does not show the new pronouns"
    );
}

#[test]
fn a_card_rings_its_person_into_the_call_that_is_running() {
    let mut shell = signed_in_in_general();
    click(&mut shell, "Bob");
    let offer = photon_api::ring_in::RingIn::Offered.label();
    assert!(!shows(&shell, offer), "no call is up");
    send(&mut shell, Message::CloseProfile);
    click(&mut shell, "Video call");
    support::settle_shows(&mut shell, "In the call.");
    click(&mut shell, "Bob");
    assert!(shows(&shell, offer));

    // The ringing is not run: it lasts for half a minute.
    let bob = photon_api::UserId::new("@bob:example.org");
    let _ringing = shell.update(Message::RingPerson(bob));
    assert!(shows(&shell, photon_api::ring_in::RingIn::Ringing.label()));
}

#[test]
fn waiting_for_someone_to_come_online_starts_and_stops_on_their_card() {
    let mut shell = signed_in_in_general();
    click(&mut shell, "Bob");
    assert!(shows(&shell, "● Offline"));
    let ask = |on| Message::TellWhenOnline {
        user: photon_api::UserId::new("@bob:example.org"),
        on,
    };

    // The wait is not run: it lasts until they are online, and a test runs a task to its end.
    let _wait = shell.update(ask(true));
    assert!(
        shows(&shell, "Waiting for them to come online. Stop?"),
        "the card does not say it waits"
    );

    send(&mut shell, ask(false));
    assert!(shows(&shell, "Tell me when they come online"));
}

/// What `task` answers with, without the tasks that answer starts.
fn answer(task: iced::Task<Message>) -> Message {
    use iced::futures::StreamExt as _;
    use iced_test::runtime::{Action, task as tasks};
    let stream = tasks::into_stream(task).unwrap_or_else(|| panic!("a task"));
    let messages = stream.filter_map(|action| async move {
        match action {
            Action::Output(message) => Some(message),
            _ => None,
        }
    });
    let runtime = tokio::runtime::Runtime::new().unwrap_or_else(|error| panic!("{error}"));
    runtime
        .block_on(async { std::pin::pin!(messages).next().await })
        .unwrap_or_else(|| panic!("no answer"))
}

#[test]
fn a_status_is_saved_with_the_day_it_goes_away() {
    let mut shell = shell(client());
    support::sign_in(&mut shell);
    send(
        &mut shell,
        Message::OpenProfile(photon_api::UserId::new(support::USER)),
    );
    click(&mut shell, "Edit profile");
    assert!(shows(&shell, "✓ When I change it"));
    let words = "On holiday".to_owned();
    let typed = ProfileMsg::Field(ProfileDraftField::StatusText, words.clone());
    send(&mut shell, Message::Profile(typed));
    click(&mut shell, "On the day I'm back");
    click(&mut shell, "Save");
    assert!(
        shows(&shell, &ProfileSaveFailure::NotADayAhead.to_string()),
        "no day was typed, and nothing says so"
    );

    let back = StatusEnd::BackOn("2199-01-04".to_owned());
    send(&mut shell, Message::Profile(ProfileMsg::StatusEnds(back)));
    let saved = answer(shell.update(Message::Profile(ProfileMsg::Save)));
    // The wait is not run: it lasts until that day, and a test runs a task to its end.
    let _wait = shell.update(saved);
    let _ = shell.update(Message::CoreChanged);

    assert!(shows(&shell, &words), "the card does not show the status");
    assert!(
        shows(&shell, "Clears Friday 4 January 2199, 00:00"),
        "the card does not say when the status goes"
    );
}
