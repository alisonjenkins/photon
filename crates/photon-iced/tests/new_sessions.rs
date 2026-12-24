//! The line about a new sign-in to the account in the iced window (parity row A1).
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_iced::alerts::Alerts;
use photon_iced::alerts::Notice;
use photon_iced::alerts::Notifier;
use photon_iced::alerts::Pressed;
use photon_iced::new_sessions::CHECK;
use photon_iced::new_sessions::MINE;
use photon_iced::shell::Message;
use support::click;
use support::client;
use support::send;
use support::shell_with_port;
use support::shows;

const QUESTION: &str = "New sign-in to your account: “Phone”. Was this you?";

#[test]
fn the_line_asks_and_goes_once_the_user_says_yes() {
    let client = client();
    let (mut shell, port) = shell_with_port(client.clone());
    support::sign_in(&mut shell);
    client.sign_in_elsewhere("PHONE", Some("Phone"));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, QUESTION));

    click(&mut shell, CHECK);
    assert!(shows(&shell, "Your sessions"));
    click(&mut shell, "Close sessions");

    client.sign_in_elsewhere("PHONE", Some("Phone"));
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, MINE);
    assert!(!shows(&shell, QUESTION));
    assert!(port.requests().contains(&"accept_new_devices"));
}

#[derive(Default)]
struct Desktop(Mutex<Vec<Notice>>);

impl Notifier for Desktop {
    fn show(&self, notice: Notice) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(notice);
    }
}

#[test]
fn a_click_on_the_notice_opens_the_list_of_sessions() {
    let client = client();
    let (shell, _) = shell_with_port(client.clone());
    let desktop = Arc::new(Desktop::default());
    let alerts = Alerts::default();
    let on_click = alerts.on_click();
    let notifier: Arc<Desktop> = Arc::clone(&desktop);
    let mut shell = shell.with_alerts(alerts.with_back_ends(Some(notifier), None));
    support::sign_in(&mut shell);
    client.sign_in_elsewhere("PHONE", Some("Phone"));
    send(&mut shell, Message::CoreChanged);

    let notices = desktop.0.lock().unwrap_or_else(PoisonError::into_inner);
    let notice = notices.first().expect("a notice");
    assert_eq!(notice.body, QUESTION);
    on_click(notice.room_id.clone(), Pressed::Open);
    drop(notices);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Your sessions"));
}
