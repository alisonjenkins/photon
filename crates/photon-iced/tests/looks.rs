//! The look chosen on the appearance page colours the window.
#![allow(clippy::expect_used)]

mod support;

use iced::theme::Mode;
use photon_api::looks::Look;
use photon_api::looks::LookChoice;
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
    for (at, chosen) in LookChoice::ALL.into_iter().enumerate().rev() {
        let mut shell = shell(client());
        shell
            .core()
            .edit_setting("appearance", "look", Edit::Choose(at))
            .expect("it is taken");
        send(&mut shell, Message::CoreChanged);
        let theme = Shell::theme(&shell);
        assert_eq!(look::main(&theme), look::color(chosen.on(false).colours().text), "{chosen:?}");
        let mut ui = iced_test::simulator(shell.view());
        let found = ui.find("Settings").expect("the window shows its content");
        assert!(found.visible_bounds().is_some_and(|it| it.width > 0.0), "{chosen:?}");
    }
}

#[test]
fn a_look_that_follows_the_computer_changes_with_it_and_another_does_not() {
    let mut shell = shell(client());
    let text = |shell: &_| look::main(&Shell::theme(shell));
    let of = |look: Look| look::color(look.colours().text);

    send(&mut shell, Message::SystemTheme(Mode::Light));
    assert_eq!(text(&shell), of(Look::Dark), "dark is what is chosen");

    let follow = LookChoice::ALL.iter().position(|choice| *choice == LookChoice::Follow);
    shell
        .core()
        .edit_setting("appearance", "look", Edit::Choose(follow.expect("it is offered")))
        .expect("it is taken");
    send(&mut shell, Message::CoreChanged);
    assert_eq!(text(&shell), of(Look::Light), "what the computer said before counts");
    send(&mut shell, Message::SystemTheme(Mode::Dark));
    assert_eq!(text(&shell), of(Look::Dark));
}

#[test]
fn own_messages_stand_out_once_asked() {
    let mut shell = shell(client());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    let own = |shell: &mut Shell<_>| shell.gui().timeline_area().own().map(ToString::to_string);
    assert_eq!(own(&mut shell), None);

    shell
        .core()
        .edit_setting("appearance", "own-messages", Edit::Toggle(true))
        .expect("it is taken");
    send(&mut shell, Message::CoreChanged);

    assert_eq!(own(&mut shell).as_deref(), Some(support::USER));
}
