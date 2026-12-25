//! Messages hidden for a word in them, in the iced timeline, and the button that shows one.

mod support;

use photon_api::RoomId;
use photon_api::hidden_words::COVER;
use photon_api::settings::Edit;
use photon_iced::hidden_words::SHOW;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;
use support::click;
use support::send;
use support::shows;

const ROOM: &str = "!general:example.org";
const SPOILER: &str = "the finale was sad";

#[test]
fn a_message_with_a_hidden_word_shows_on_a_press() {
    let room = support::room(ROOM, "General");
    let said = vec![support::message_from_bob("said", SPOILER)];
    let mut shell = support::shell(support::client().with_room(room, said));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(ROOM)));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, SPOILER) && !shows(&shell, SHOW));

    let hide = SettingsMsg::Edit {
        page: "privacy",
        row: "hidden-words",
        edit: Edit::Text("Finale".to_owned()),
    };
    send(&mut shell, Message::Settings(hide));
    assert!(shows(&shell, COVER) && !shows(&shell, SPOILER));

    click(&mut shell, SHOW);
    assert!(shows(&shell, SPOILER) && !shows(&shell, SHOW));
}
