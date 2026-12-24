//! The accent chosen on the appearance page colours the window.
#![allow(clippy::expect_used)]

mod support;

use photon_api::accent::Accent;
use photon_api::settings::{Edit, SettingsApi};
use photon_iced::look;
use photon_iced::shell::Message;
use support::{client, send, shell};

#[test]
fn a_chosen_accent_colours_the_window_at_once() {
    let mut shell = shell(client());
    send(&mut shell, Message::CoreChanged);
    let accent = |shell: &_| look::accent(&photon_iced::shell::Shell::theme(shell));
    assert_eq!(accent(&shell), look::color(Accent::Blue.light()));

    let core = shell.core();
    core.edit_setting("appearance", "accent", Edit::Choose(4))
        .expect("it is taken");
    send(&mut shell, Message::CoreChanged);
    assert_eq!(accent(&shell), look::color(Accent::Green.light()));
}
