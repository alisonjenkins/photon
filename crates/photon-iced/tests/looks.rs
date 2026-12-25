//! The look chosen on the appearance page colours the window.
#![allow(clippy::expect_used)]

mod support;

use photon_api::looks::Look;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_iced::look;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::client;
use support::send;
use support::shell;

#[test]
fn a_chosen_look_colours_the_window_at_once_and_keeps_what_it_shows() {
    for (at, chosen) in Look::ALL.into_iter().enumerate().rev() {
        let mut shell = shell(client());
        shell
            .core()
            .edit_setting("appearance", "look", Edit::Choose(at))
            .expect("it is taken");
        send(&mut shell, Message::CoreChanged);
        let theme = Shell::theme(&shell);
        assert_eq!(look::main(&theme), look::color(chosen.colours().text), "{chosen:?}");
        let mut ui = iced_test::simulator(shell.view());
        let found = ui.find("Settings").expect("the window shows its content");
        assert!(found.visible_bounds().is_some_and(|it| it.width > 0.0), "{chosen:?}");
    }
}
