//! The account's notification rules on the settings screen of the iced window (spec 021 R7),
//! over the real core and its in-memory back-end.

mod support;

use photon_api::room_notify::NotifyMode;
use photon_api::settings::Edit;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;
use support::{click, client, send, shell, shows};

#[test]
fn a_choice_on_the_notifications_page_reaches_the_homeserver() {
    let client = client();
    let server = client.clone();
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    click(&mut shell, "Notifications");
    for shown in ["Chats with one person", "Larger rooms", "Keywords"] {
        assert!(shows(&shell, shown), "{shown} is not on the page");
    }

    let edit = |row, edit| {
        Message::Settings(SettingsMsg::Edit {
            page: "notifications",
            row,
            edit,
        })
    };
    send(&mut shell, edit("account-direct", Edit::Choose(1)));
    let words = Edit::Text("photon".to_owned());
    send(&mut shell, edit("account-keywords", words));
    send(&mut shell, Message::CoreChanged);
    let kept = server.account_notify();
    assert_eq!(kept.direct, Some(NotifyMode::Mentions));
    assert_eq!(kept.keywords, ["photon"]);
}
