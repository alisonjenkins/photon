//! Several accounts on this device (backlog row B125): the card that lists them, a switch that
//! signs nobody out, and the way back from adding one.
#![allow(clippy::expect_used)]

mod support;

use photon_api::accounts::AccountsApi;
use photon_api::ids::RoomId;
use photon_client::CallMember;
use photon_core::FakeCore;
use photon_core::FakePort;
use photon_iced::accounts::ADD;
use photon_iced::accounts::AccountsMsg;
use photon_iced::composer::ComposerMsg;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell_with_port;
use support::shows;

const GENERAL: &str = "!general:example.org";
const WORK: &str = "Use @work:example.org";
const ALICE: &str = "Use @alice:example.org";

fn two_accounts() -> (Shell<FakeCore>, FakePort) {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_other_account("@work:example.org");
    let (mut shell, port) = shell_with_port(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

/// Write `text` in the open room's composer.
fn write(shell: &mut Shell<FakeCore>, text: &str) {
    for letter in text.chars() {
        let edit = iced::widget::text_editor::Edit::Insert(letter);
        let edit = iced::widget::text_editor::Action::Edit(edit);
        send(shell, Message::Composer(ComposerMsg::Edit(edit)));
    }
}

fn open_card(shell: &mut Shell<FakeCore>) {
    send(shell, Message::Accounts(AccountsMsg::Open));
}

fn user(shell: &Shell<FakeCore>) -> Option<String> {
    use photon_api::session::SessionApi;
    let session = shell.core().session().snapshot();
    Some(session.user.as_ref()?.user_id.to_string())
}

#[test]
fn the_card_says_which_account_is_in_use_and_uses_another() {
    let (mut shell, port) = two_accounts();
    open_card(&mut shell);
    assert!(shows(&shell, "In use"));
    assert!(!shows(&shell, ALICE), "the account in use can be picked");

    click(&mut shell, WORK);

    assert_eq!(user(&shell).as_deref(), Some("@work:example.org"));
    assert!(!shows(&shell, "Your accounts"), "the card is still open");
    assert!(
        !port.take_requests().contains(&"sign_out"),
        "a switch signed the account out"
    );
    open_card(&mut shell);
    click(&mut shell, ALICE);
    assert_eq!(user(&shell).as_deref(), Some("@alice:example.org"));
}

#[test]
fn the_open_room_goes_with_its_account_and_its_draft_waits_there() {
    let (mut shell, _port) = two_accounts();
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    write(&mut shell, "half a thought");
    open_card(&mut shell);

    click(&mut shell, WORK);

    assert!(!shows(&shell, "half a thought"), "a draft came along");
    open_card(&mut shell);
    click(&mut shell, ALICE);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    assert!(shows(&shell, "half a thought"), "the draft is gone");
}

/// Alice reads "for alice only" in General, with the members beside it.
fn reading() -> Shell<FakeCore> {
    let messages = vec![message_from_bob("$1", "for alice only")];
    let client = client()
        .with_room(room(GENERAL, "General"), messages)
        .with_other_account("@work:example.org");
    let (mut shell, _port) = shell_with_port(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Members");
    assert!(shows(&shell, "for alice only") && shows(&shell, "Voice call"));
    assert!(shows(&shell, "Close members"));
    shell
}

/// Nothing of the room Alice was reading is on screen, nor a way to write or call there.
fn shows_no_room(shell: &mut Shell<FakeCore>) {
    assert!(!shows(shell, "for alice only"), "the messages stayed");
    assert!(!shows(shell, "Voice call"), "the room can still be called");
    assert!(!shows(shell, "Close members"), "the members stayed");
    assert!(shell.gui().open_room_id().is_none());
}

#[test]
fn nothing_of_the_open_room_stays_when_another_account_is_used() {
    let mut shell = reading();
    open_card(&mut shell);

    click(&mut shell, WORK);

    assert_eq!(user(&shell).as_deref(), Some("@work:example.org"));
    shows_no_room(&mut shell);
}

#[test]
fn nothing_of_the_open_room_stays_beside_the_form_for_another_account() {
    let mut shell = reading();
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    assert!(shows(&shell, "Close settings"));
    open_card(&mut shell);

    click(&mut shell, ADD);

    shows_no_room(&mut shell);
    assert!(!shows(&shell, "Close settings"), "the settings cover the form");
}

#[test]
fn nothing_of_the_open_room_stays_after_signing_out() {
    let mut shell = reading();
    send(
        &mut shell,
        Message::SignOut(photon_iced::sign_out::SignOutMsg::Toggle),
    );

    click(&mut shell, "Sign out");

    assert_eq!(user(&shell), None);
    shows_no_room(&mut shell);
}

#[test]
fn a_refused_switch_leaves_the_open_room() {
    let mut shell = reading();
    click(&mut shell, "Voice call");
    send(&mut shell, Message::CoreChanged);
    open_card(&mut shell);

    click(&mut shell, WORK);

    assert_eq!(user(&shell).as_deref(), Some("@alice:example.org"));
    assert!(shell.gui().open_room_id().is_some());
}

#[test]
fn adding_an_account_shows_the_form_with_a_way_back() {
    let (mut shell, _port) = two_accounts();
    open_card(&mut shell);

    click(&mut shell, ADD);

    assert_eq!(user(&shell), None);
    assert!(shows(&shell, "Sign in"));
    click(&mut shell, ALICE);
    assert_eq!(user(&shell).as_deref(), Some("@alice:example.org"));
    assert!(!shows(&shell, "Sign in"));
}

#[test]
fn signing_out_offers_the_other_account() {
    let (mut shell, _port) = two_accounts();
    shell.core().read_accounts();
    send(
        &mut shell,
        Message::SignOut(photon_iced::sign_out::SignOutMsg::Toggle),
    );
    click(&mut shell, "Sign out");

    assert!(
        !shows(&shell, ALICE),
        "the account that signed out is offered"
    );
    click(&mut shell, WORK);

    assert_eq!(user(&shell).as_deref(), Some("@work:example.org"));
}

#[test]
fn one_account_sees_nothing_of_others_on_the_form() {
    let shell = support::shell(client());
    assert!(shows(&shell, "Sign in"));
    assert!(!shows(
        &shell,
        "Or go on with an account you are signed in to"
    ));
}

#[test]
fn a_call_is_not_ended_by_a_switch() {
    let busy = photon_client::RoomSummary {
        call: vec![CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    };
    let client = client()
        .with_room(busy, Vec::new())
        .with_other_account("@work:example.org");
    let (mut shell, _port) = shell_with_port(client);
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Join call");
    send(&mut shell, Message::CoreChanged);
    open_card(&mut shell);

    click(&mut shell, WORK);

    assert_eq!(user(&shell).as_deref(), Some("@alice:example.org"));
    let why = photon_api::accounts::SwitchRefused::InCall.to_string();
    assert!(shows(&shell, &why), "nothing says why it did not switch");
}
