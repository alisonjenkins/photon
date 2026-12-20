//! The core's one-shot events in the iced GUI: a copy reaches the clipboard, and an event
//! iced cannot serve yet says so on screen instead of vanishing.
#![allow(clippy::expect_used)]

mod support;

use iced::futures::StreamExt;
use iced_test::core::clipboard::Content;
use iced_test::runtime::{Action, Task, clipboard, task};
use photon_api::settings::Edit;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;

const fn edit(page: &'static str, row: &'static str, edit: Edit) -> Message {
    Message::Settings(SettingsMsg::Edit { page, row, edit })
}

/// What `task` would write to the clipboard, run as the iced runtime would: each write is
/// answered, so a task waiting on it finishes.
fn clipboard_writes(task: Task<Message>) -> Vec<String> {
    let Some(stream) = task::into_stream(task) else {
        return Vec::new();
    };
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    runtime.block_on(
        stream
            .filter_map(|action| async move {
                match action {
                    Action::Clipboard(clipboard::Action::Write { content, channel }) => {
                        let _ = channel.send(Ok(()));
                        match content {
                            Content::Text(text) => Some(text),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            })
            .collect(),
    )
}

#[cfg(target_os = "linux")]
#[test]
fn a_copy_the_core_asks_for_reaches_the_clipboard() {
    let mut shell = support::shell(support::client());

    let task = shell.update(edit("obs", "server", Edit::Action("copy_server")));

    let writes = clipboard_writes(task);
    assert!(
        matches!(
            writes.as_slice(),
            [address] if address.starts_with("http://127.0.0.1:") && address.ends_with("/whip")
        ),
        "expected the OBS server address written once, got {writes:?}"
    );
}

#[test]
fn the_account_page_opens_the_sign_out_card() {
    let mut shell = support::shell(support::client());
    support::sign_in(&mut shell);

    support::send(
        &mut shell,
        edit("account", "sign-out", Edit::Action("sign-out")),
    );

    assert!(
        support::shows(&shell, "Sign out of @alice:example.org?"),
        "the card did not open"
    );
}

#[test]
fn the_account_page_opens_the_encryption_panel() {
    let mut shell = support::shell(support::client());
    support::sign_in(&mut shell);

    support::send(
        &mut shell,
        edit("account", "recovery", Edit::Action("open-recovery")),
    );

    assert!(
        support::shows(&shell, "Verification"),
        "the panel did not open"
    );
    assert!(!support::shows(
        &shell,
        "The recovery key screen is not available in iced yet"
    ));
}

#[test]
fn saving_diagnostics_says_it_is_not_available_yet() {
    let mut shell = support::shell(support::client());

    support::send(
        &mut shell,
        edit("telemetry", "diagnostics", Edit::Action("save")),
    );

    assert!(
        support::shows(&shell, "Saving diagnostics is not available in iced yet"),
        "the save request vanished without a word"
    );
}

#[test]
fn the_next_settings_message_clears_the_notice() {
    let mut shell = support::shell(support::client());
    support::send(
        &mut shell,
        edit("telemetry", "diagnostics", Edit::Action("save")),
    );

    assert!(support::shows(
        &shell,
        "Saving diagnostics is not available in iced yet"
    ));

    support::send(&mut shell, Message::Settings(SettingsMsg::Toggle));

    assert!(
        !support::shows(&shell, "Saving diagnostics is not available in iced yet"),
        "the notice outlived the next thing the user did"
    );
}
