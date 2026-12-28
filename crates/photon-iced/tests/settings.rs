//! The settings screen: the core's pages drawn with controls Tab reaches, and the edits they
//! send (spec 016, T069).
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::frontend::SettingsView;
use photon_api::settings::{Control, Edit, Page, PageInfo, Row, SettingsApi, SettingsVm};
use photon_iced::settings::{NOTHING_FOUND, SettingsArea, SettingsMsg};
use photon_iced::shell::Message;
use support::keyboard::{Key, Keyboard};

const GENERAL: PageInfo = PageInfo {
    id: "general",
    title: "General",
    group: photon_api::settings::PageGroup::App,
    order: 0,
};
const NETWORK: PageInfo = PageInfo {
    id: "network",
    title: "Network",
    group: photon_api::settings::PageGroup::App,
    order: 1,
};

/// Two pages; the first has one row of each kind.
fn pages() -> SettingsVm {
    SettingsVm {
        pages: Arc::from([
            Page {
                info: GENERAL,
                rows: vec![
                    Row::toggle("sounds", "Sounds", true),
                    Row::choice("size", "Text size", ["Small", "Medium", "Large"], 1),
                    Row::number("port", "Port", 8080, 1024..=65535),
                    Row::value("server", "Server", "example.org"),
                    Row::note("about", "Read only").action("reset", "Reset"),
                ],
            },
            Page {
                info: NETWORK,
                rows: vec![Row::toggle("proxy", "Use a proxy", false)],
            },
        ]),
    }
}

fn area() -> SettingsArea {
    let mut area = SettingsArea::default();
    area.show_settings(&pages());
    area
}

fn open_area() -> SettingsArea {
    let mut area = area();
    let _ = area.update(SettingsMsg::Toggle);
    area
}

const fn edit(page: &'static str, row: &'static str, edit: Edit) -> Message {
    Message::Settings(SettingsMsg::Edit { page, row, edit })
}

/// Presses Tab `count` times, then `key`, and returns what that last key sent.
fn after_tabs(area: &SettingsArea, count: usize, key: Key) -> Vec<Message> {
    let mut keys = Keyboard::new();
    for _ in 0..count {
        let _ = keys.press(area.view(), Key::Tab);
    }
    keys.press(area.view(), key)
}

#[test]
fn a_closed_screen_is_one_settings_button_tab_reaches() {
    assert_eq!(
        after_tabs(&area(), 1, Key::Enter),
        vec![Message::Settings(SettingsMsg::Toggle)]
    );
}

#[test]
fn the_close_button_comes_first_then_the_search_then_one_tab_stop_per_page() {
    let area = open_area();

    assert_eq!(
        after_tabs(&area, 1, Key::Space),
        vec![Message::Settings(SettingsMsg::Toggle)]
    );
    assert_eq!(
        after_tabs(&area, 4, Key::Enter),
        vec![Message::Settings(SettingsMsg::Page("network"))],
        "the fourth Tab stop is not the second page"
    );
}

#[test]
fn enter_on_a_focused_toggle_sends_the_flipped_state() {
    assert_eq!(
        after_tabs(&open_area(), 5, Key::Enter),
        vec![edit("general", "sounds", Edit::Toggle(false))]
    );
}

#[test]
fn each_option_of_a_choice_is_a_tab_stop_that_space_picks() {
    assert_eq!(
        after_tabs(&open_area(), 6, Key::Space),
        vec![edit("general", "size", Edit::Choose(0))]
    );
    assert_eq!(
        after_tabs(&open_area(), 8, Key::Space),
        vec![edit("general", "size", Edit::Choose(2))]
    );
}

#[test]
fn a_row_button_after_the_number_field_sends_its_action() {
    assert_eq!(
        after_tabs(&open_area(), 10, Key::Enter),
        vec![edit("general", "about", Edit::Action("reset"))],
        "the Tab after the number field is not the row's button"
    );
}

#[test]
fn a_line_of_text_is_sent_with_enter_and_put_back_if_refused() {
    let mut area = SettingsArea::default();
    area.show_settings(&SettingsVm {
        pages: Arc::from([Page {
            info: GENERAL,
            rows: vec![Row::text("zone", "Zone", "UTC", "Europe/London")],
        }]),
    });
    let _ = area.update(SettingsMsg::Toggle);
    // Close, the search, the page, then the field.
    let submit = after_tabs(&area, 4, Key::Enter);
    let page = "general";
    let row = "zone";
    assert_eq!(submit, vec![Message::Settings(SettingsMsg::Submit { page, row })]);
    let submit = || SettingsMsg::Submit { page, row };
    assert_eq!(area.update(submit()), None, "nothing was typed");
    let text = "Asia/Kolkata".to_owned();
    let _ = area.update(SettingsMsg::Draft {
        page,
        row,
        text: text.clone(),
    });
    assert_eq!(area.update(submit()), Some((page, row, Edit::Text(text.clone()))));
    area.refused("no".to_owned());
    assert_eq!(area.update(submit()), Some((page, row, Edit::Text(text))));
}

#[test]
fn picking_another_page_shows_its_rows() {
    let mut area = open_area();
    let _ = area.update(SettingsMsg::Page("network"));

    assert_eq!(
        after_tabs(&area, 5, Key::Enter),
        vec![edit("network", "proxy", Edit::Toggle(true))]
    );
}

#[test]
fn a_phone_shows_the_pages_and_then_the_chosen_one() {
    let mut area = open_area();
    let ui = |area: &SettingsArea, words: &str| {
        iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(350.0, 700.0),
            area.phone_view(),
        )
        .find(words)
        .map(|found| found.bounds().height)
        .ok()
    };
    assert!(ui(&area, "General").is_some() && ui(&area, "Network").is_some());
    assert!(ui(&area, "Port").is_none(), "no page is chosen yet");

    let _ = area.update(SettingsMsg::Page("general"));
    assert!(ui(&area, "Network").is_none());
    let words = ui(&area, "Server").expect("the page's rows");
    assert!(words < 30.0, "{words} tall is more than one line of words");

    let _ = area.update(SettingsMsg::Pages);
    assert!(ui(&area, "Network").is_some(), "the way back");
    let _ = area.update(SettingsMsg::Search("proxy".to_owned()));
    assert!(ui(&area, "Use a proxy").is_some() && ui(&area, "General").is_none());
}

#[test]
fn a_search_shows_the_rows_it_finds_from_every_page() {
    let mut area = open_area();
    let shows = |area: &SettingsArea, words: &str| {
        iced_test::simulator(area.view()).find(words).is_ok()
    };
    assert!(shows(&area, "Port") && !shows(&area, "Use a proxy"));

    let _ = area.update(SettingsMsg::Search("proxy".to_owned()));
    assert!(shows(&area, "Use a proxy") && !shows(&area, "Port"));
    // Close, the search, both pages, then the row found, which works as on its page.
    assert_eq!(
        after_tabs(&area, 5, Key::Enter),
        vec![edit("network", "proxy", Edit::Toggle(true))]
    );

    let _ = area.update(SettingsMsg::Search("nonsense".to_owned()));
    assert!(shows(&area, NOTHING_FOUND));

    let _ = area.update(SettingsMsg::Page("general"));
    assert!(shows(&area, "Port"), "picking a page did not end the search");
}

#[test]
fn a_search_is_gone_when_the_screen_opens_again() {
    let mut area = open_area();
    let _ = area.update(SettingsMsg::Search("proxy".to_owned()));
    let _ = area.update(SettingsMsg::Toggle);
    let _ = area.update(SettingsMsg::Toggle);
    assert!(iced_test::simulator(area.view()).find("Port").is_ok());
}

#[test]
fn a_typed_number_in_range_is_sent_on_submit() {
    let mut area = open_area();
    let _ = area.update(SettingsMsg::Draft {
        page: "general",
        row: "port",
        text: "9090".into(),
    });

    let sent = area.update(SettingsMsg::Submit {
        page: "general",
        row: "port",
    });

    assert_eq!(sent, Some(("general", "port", Edit::Number(9090))));
}

#[test]
fn a_typed_number_the_core_refuses_is_kept() {
    let mut area = open_area();
    let _ = area.update(SettingsMsg::Draft {
        page: "general",
        row: "port",
        text: "9090".into(),
    });
    let sent = area.update(SettingsMsg::Submit {
        page: "general",
        row: "port",
    });
    assert_eq!(sent, Some(("general", "port", Edit::Number(9090))));

    area.refused("port 9090 is taken".into());

    let mut ui = iced_test::simulator(area.view());
    assert!(ui.find("9090").is_ok(), "the refused text was thrown away");
    assert!(
        ui.find("port 9090 is taken").is_ok(),
        "the screen does not say why"
    );
}

#[test]
fn closing_the_screen_clears_the_last_refusal() {
    let mut area = open_area();
    area.refused("port 9090 is taken".into());

    let _ = area.update(SettingsMsg::Toggle);
    let _ = area.update(SettingsMsg::Toggle);

    let mut ui = iced_test::simulator(area.view());
    assert!(
        ui.find("port 9090 is taken").is_err(),
        "a reopened screen still shows the old refusal"
    );
}

#[test]
fn a_typed_number_out_of_range_is_kept_and_explained() {
    let mut area = open_area();
    let _ = area.update(SettingsMsg::Draft {
        page: "general",
        row: "port",
        text: "80".into(),
    });

    let sent = area.update(SettingsMsg::Submit {
        page: "general",
        row: "port",
    });

    assert_eq!(sent, None);
    let mut ui = iced_test::simulator(area.view());
    assert!(ui.find("80").is_ok(), "the typed text was thrown away");
    assert!(
        ui.find("Port: enter a whole number from 1024 to 65535")
            .is_ok(),
        "the screen does not say why"
    );
}

#[test]
fn the_shell_applies_an_edit_through_the_core() {
    let mut shell = support::shell(support::client());
    let desktop = |shell: &photon_iced::shell::Shell<photon_core::FakeCore>| {
        shell
            .core()
            .settings()
            .snapshot()
            .pages
            .iter()
            .find(|page| page.info.id == "notifications")
            .and_then(|page| page.rows.iter().find(|row| row.id == "desktop"))
            .map(|row| row.control.clone())
            .expect("the notifications page has a desktop row")
    };
    let shown = desktop(&shell);
    assert!(
        matches!(shown, Control::Toggle(_)),
        "the desktop row is not a toggle: {shown:?}"
    );
    let before = shown == Control::Toggle(true);

    support::send(
        &mut shell,
        edit("notifications", "desktop", Edit::Toggle(!before)),
    );

    assert_eq!(desktop(&shell), Control::Toggle(!before));
}

#[test]
fn the_shell_shows_an_edit_the_core_refused() {
    let mut shell = support::shell(support::client());
    support::send(&mut shell, Message::Settings(SettingsMsg::Toggle));

    support::send(
        &mut shell,
        edit("notifications", "nope", Edit::Toggle(true)),
    );

    assert!(
        support::shows(
            &shell,
            "settings page `notifications` has no row `nope` for this edit"
        ),
        "the refusal is not on screen"
    );
}

#[test]
fn every_choice_is_drawn_whole_when_they_do_not_fit_on_one_line() {
    let options = ["Choice 1", "Choice 2", "Choice 3", "Choice 4", "Choice 5", "Choice 6"];
    let mut area = SettingsArea::default();
    area.show_settings(&SettingsVm {
        pages: Arc::from([Page {
            info: GENERAL,
            rows: vec![Row::choice("size", "Size", options, 0)],
        }]),
    });
    let _ = area.update(SettingsMsg::Toggle);
    let mut sim = iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(680.0, 500.0),
        area.view(),
    );
    // Press all over the window: a choice cut short takes fewer presses than a whole one.
    for y in (0..500_u16).step_by(7) {
        for x in (200..680_u16).step_by(8) {
            sim.point_at(iced::Point::new(f32::from(x), f32::from(y)));
            let _ = sim.simulate(iced_test::simulator::click());
        }
    }
    let sent: Vec<Message> = sim.into_messages().collect();
    let presses = |index| {
        sent.iter()
            .filter(|sent| **sent == edit("general", "size", Edit::Choose(index)))
            .count()
    };
    let first = presses(0);
    assert!(first > 5, "the first choice took {first} presses");
    for index in 1..options.len() {
        let taken = presses(index);
        assert!(
            taken * 3 >= first * 2,
            "choice {index} took {taken} presses, and the first {first}"
        );
    }
}
