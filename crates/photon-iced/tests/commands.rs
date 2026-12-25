//! Commands typed in the iced composer (spec 021 M15).

mod support;

use std::sync::Arc;

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::drafts::DraftsApi;
use photon_api::join::JoinApi;
use photon_api::leave::LeaveApi;
use photon_api::moderation::ModerationApi;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::RoomMember;
use photon_client::RoomPowers;
use photon_core::FakeCore;
use photon_iced::commands::SEND_ANYWAY;
use photon_iced::composer::ComposerMsg;
use photon_iced::composer::FIELD_ID;
use photon_iced::shell::COMPOSER_IN_USE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::TimelineMsg;
use photon_platform::BoxFuture;
use photon_platform::games::Game;
use photon_platform::games::GameSink;
use photon_platform::games::GameWatch;
use photon_platform::games::Watching;
use support::USER;
use support::click;
use support::client;
use support::keyboard::Key;
use support::keyboard::Keyboard;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// General, where a bot named two commands, with `text` typed in its composer.
fn typing(text: &str) -> Shell<FakeCore> {
    let mut general = room(GENERAL, "General");
    general.powers = RoomPowers {
        moderate: true,
        ..RoomPowers::default()
    };
    let person = |user_id: &str, power_level| RoomMember {
        user_id: user_id.to_owned(),
        display_name: None,
        avatar: None,
        power_level,
    };
    let mut helper = message_from_bob("bot", "Write !help or !roll");
    if let ItemBody::Event(event) = &mut helper.body {
        event.content = ItemContent::Notice {
            body: "Write !help or !roll".to_owned(),
        };
    }
    let client = client()
        .with_room(general, vec![helper])
        .with_members(GENERAL, vec![person(USER, 100), person("@bob:example.org", 0)]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    write(&mut shell, text);
    shell
}

fn write(shell: &mut Shell<FakeCore>, text: &str) {
    for c in text.chars() {
        let edit = Action::Edit(Edit::Insert(c));
        send(shell, Message::Composer(ComposerMsg::Edit(edit)));
    }
}

fn enter(shell: &mut Shell<FakeCore>) {
    send(shell, Message::Composer(ComposerMsg::Send));
}

fn written(shell: &Shell<FakeCore>) -> String {
    let draft = DraftId::Composer(RoomId::new(GENERAL));
    shell.core().draft(&draft).text.to_string()
}

#[test]
fn a_slash_opens_the_list_and_the_keys_pick_from_it() {
    let mut shell = typing("/");
    assert!(shows(&shell, "/me action") && shows(&shell, "Leave this room"));
    write(&mut shell, "le");
    assert!(!shows(&shell, "/me action") && shows(&shell, "/leave"));

    let mut keys = Keyboard::new();
    keys.focus(shell.view(), FIELD_ID);
    for message in keys.press(shell.view(), Key::Tab) {
        send(&mut shell, message);
    }
    assert_eq!(written(&shell), "/leave ");
    assert!(!shows(&shell, "Leave this room"), "the list stayed open");
}

#[test]
fn escape_leaves_the_text_and_the_list_shut() {
    let mut shell = typing("/le");
    let mut keys = Keyboard::new();
    keys.focus(shell.view(), FIELD_ID);
    for message in keys.press(shell.view(), Key::Escape) {
        send(&mut shell, message);
    }
    write(&mut shell, "a");
    assert_eq!(written(&shell), "/lea");
    assert!(!shows(&shell, "Leave this room"));
}

#[test]
fn an_unknown_command_waits_for_the_user_to_send_it() {
    let mut shell = typing("/dance now");
    enter(&mut shell);
    assert!(shows(&shell, "/dance is not a command."));
    assert_eq!(written(&shell), "/dance now");
    assert!(shell.core().port().sent_messages().is_empty());

    click(&mut shell, SEND_ANYWAY);
    let sent = shell.core().port().sent_messages();
    assert_eq!(sent.len(), 1);
    assert!(sent.iter().all(|message| message.body == "/dance now"));
    assert!(!shows(&shell, SEND_ANYWAY));
    assert_eq!(written(&shell), "");
}

#[test]
fn a_command_that_says_too_little_says_how_it_is_written() {
    let mut shell = typing("/ban");
    enter(&mut shell);
    assert!(shows(&shell, "Write it as /ban @person"));
    write(&mut shell, " ");
    assert!(!shows(&shell, "Write it as /ban @person"));
}

#[test]
fn leave_and_join_open_the_card_that_asks() {
    let mut shell = typing("/leave");
    enter(&mut shell);
    assert_eq!(written(&shell), "");
    assert!(shell.core().leaving().snapshot().is_some());

    let mut shell = typing("/join #books:example.org");
    enter(&mut shell);
    assert!(shell.core().joining().snapshot().is_some());
}

#[test]
fn an_invite_goes_through_the_room_panel() {
    let mut shell = typing("/invite @bob:example.org");
    shell.core().port().take_requests();
    enter(&mut shell);
    let asked = shell.core().port().take_requests();
    assert!(asked.contains(&"invite_user"), "{asked:?}");
}

#[test]
fn a_ban_is_asked_about_on_the_persons_card() {
    let mut shell = typing("/ban @bob:example.org");
    shell.core().port().take_requests();
    enter(&mut shell);
    let place = shell.core().moderation().snapshot();
    let place = place.as_ref().as_ref();
    assert!(
        place.is_some_and(|place| place.asking.is_some()),
        "{place:?}"
    );
    let asked = shell.core().port().take_requests();
    assert!(!asked.contains(&"moderate"), "it was done unasked");
}

fn press_help(shell: &mut Shell<FakeCore>) {
    let open = TimelineMsg::OpenLink("command:!help".into());
    send(shell, Message::Timeline(open));
}

#[test]
fn a_bots_command_is_picked_and_waits_to_be_sent() {
    let mut shell = typing("!");
    assert!(shows(&shell, "!roll") && shows(&shell, "Named by Bob"));
    write(&mut shell, "r");
    assert!(!shows(&shell, "!help"));
    click(&mut shell, "!roll");
    assert_eq!(written(&shell), "!roll ");
    assert!(shell.core().port().sent_messages().is_empty());
}

#[test]
fn pressing_a_bots_command_writes_it_but_never_over_a_message() {
    let mut shell = typing("");
    press_help(&mut shell);
    assert_eq!(written(&shell), "!help ");
    assert!(shell.core().port().sent_messages().is_empty());

    let mut shell = typing("!roll 20");
    press_help(&mut shell);
    assert_eq!(written(&shell), "!help ", "it takes another command's place");

    let mut shell = typing("a letter");
    press_help(&mut shell);
    assert_eq!(written(&shell), "a letter");
    assert!(shows(&shell, COMPOSER_IN_USE));
}

/// Steam, with this game running.
struct Steam(Option<Game>);

impl GameWatch for Steam {
    fn watch(&self, _: GameSink) -> Watching {
        Box::new(())
    }

    fn now(&self) -> BoxFuture<'static, Option<Game>> {
        Box::pin(std::future::ready(self.0.clone()))
    }
}

/// `/play` typed while `game` runs.
fn asking(game: Option<Game>) -> Shell<FakeCore> {
    let shell = typing("/play at nine?");
    shell.core().use_games(Arc::new(Steam(game)), Arc::new(drop));
    shell
}

#[test]
fn play_writes_an_invitation_to_the_game_and_leaves_sending_to_the_user() {
    let celeste = Game {
        name: "Celeste".to_owned(),
        app: 504_230,
    };
    let mut shell = asking(Some(celeste));
    enter(&mut shell);
    let invitation =
        "Come and play Celeste with me! at nine? https://store.steampowered.com/app/504230";
    assert_eq!(written(&shell), invitation);
    assert!(shell.core().port().sent_messages().is_empty());
    enter(&mut shell);
    assert_eq!(shell.core().port().sent_messages().len(), 1);
}

#[test]
fn play_says_when_no_game_runs_and_keeps_what_was_typed() {
    let mut shell = asking(None);
    enter(&mut shell);
    assert!(shows(
        &shell,
        "No game started with Steam is running on this computer."
    ));
    assert_eq!(written(&shell), "/play at nine?");
    assert!(shell.core().port().sent_messages().is_empty());
}

#[test]
fn an_invitation_that_comes_late_does_not_go_over_another_message() {
    let mut shell = typing("a letter");
    let draft = DraftId::Composer(RoomId::new(GENERAL));
    send(
        &mut shell,
        Message::PlayInvite(draft, Some("Come and play".to_owned())),
    );
    assert_eq!(written(&shell), "a letter");
}
