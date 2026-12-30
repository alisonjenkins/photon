//! News for the accounts that are signed in here and not in use (backlog row B125): the notice,
//! and the click that uses its account and opens its room.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::accounts::AccountId;
use photon_api::session::SessionApi;
use photon_client::AccountNews;
use photon_client::CallMember;
use photon_client::NewsKind;
use photon_core::FakeCore;
use photon_core::FakePort;
use photon_iced::accounts::AccountsMsg;
use photon_iced::accounts::HAS_NEWS;
use photon_iced::alerts::Alerts;
use photon_iced::alerts::Notice;
use photon_iced::alerts::Notifier;
use photon_iced::alerts::OnClick;
use photon_iced::alerts::Pressed;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shell_with_port;
use support::shows;

const GENERAL: &str = "!general:example.org";
const WORK: &str = "@work:example.org";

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

impl Desktop {
    /// What stands for the room in the last notice.
    fn last(&self) -> String {
        let notices = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        notices.last().expect("a notice").room_id.clone()
    }
}

struct World {
    shell: Shell<FakeCore>,
    port: FakePort,
    desktop: Arc<Desktop>,
    on_click: OnClick,
}

/// Alice's account is in use, with `general` in its list, and the work account is not.
fn world(general: photon_client::RoomSummary) -> World {
    let client = client()
        .with_room(general, Vec::new())
        .with_other_account(WORK);
    let (shell, port) = shell_with_port(client);
    let desktop = Arc::new(Desktop::default());
    let alerts = Alerts::default();
    let on_click = alerts.on_click();
    let notifier: Arc<Desktop> = Arc::clone(&desktop);
    let mut shell = shell.with_alerts(alerts.with_back_ends(Some(notifier), None));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    World {
        shell,
        port,
        desktop,
        on_click,
    }
}

impl World {
    fn mentioned_at_work(&mut self) {
        let news = AccountNews {
            room_id: GENERAL.to_owned(),
            room_name: "General".to_owned(),
            kind: NewsKind::Mention,
            age_ms: Some(0),
            said: None,
        };
        self.port.deliver_other_news(AccountId::new(2), news);
        send(&mut self.shell, Message::CoreChanged);
    }

    fn click_notice(&mut self) {
        (self.on_click)(self.desktop.last(), Pressed::Open);
        send(&mut self.shell, Message::CoreChanged);
    }

    fn user(&self) -> Option<String> {
        let session = self.shell.core().session().snapshot();
        Some(session.user.as_ref()?.user_id.to_string())
    }
}

#[test]
fn a_click_uses_the_account_and_opens_the_room() {
    let mut world = world(room(GENERAL, "General"));
    world.mentioned_at_work();
    assert_ne!(world.desktop.last(), GENERAL, "mistaken for a room of Alice's");

    world.click_notice();

    assert_eq!(world.user().as_deref(), Some(WORK));
    assert!(world.port.requests().contains(&"open_room"));
    assert!(!shows(&world.shell, "Your accounts"));
}

#[test]
fn the_card_marks_the_account_until_it_is_used() {
    let mut world = world(room(GENERAL, "General"));
    world.mentioned_at_work();
    send(&mut world.shell, Message::Accounts(AccountsMsg::Open));
    assert!(shows(&world.shell, HAS_NEWS));

    click(&mut world.shell, "Use @work:example.org");
    send(&mut world.shell, Message::Accounts(AccountsMsg::Open));

    assert!(!shows(&world.shell, HAS_NEWS));
}

#[test]
fn a_click_during_a_call_says_why_the_account_stays() {
    let busy = photon_client::RoomSummary {
        call: vec![CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    };
    let mut world = world(busy);
    click(&mut world.shell, "General");
    send(&mut world.shell, Message::CoreChanged);
    click(&mut world.shell, "Join call");
    send(&mut world.shell, Message::CoreChanged);
    world.mentioned_at_work();

    world.click_notice();

    assert_eq!(world.user().as_deref(), Some("@alice:example.org"));
    let why = photon_api::accounts::SwitchRefused::InCall.to_string();
    assert!(shows(&world.shell, &why), "nothing says why");
}
