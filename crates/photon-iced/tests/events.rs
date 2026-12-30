//! The core's one-shot events in the iced GUI: a copy reaches the clipboard, a page opens its
//! card, and a diagnostics save writes its file and says where.
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use iced::futures::StreamExt;
use iced_test::core::clipboard::Content;
use iced_test::runtime::{Action, Task, clipboard, task};
use photon_native::diagnostics_buffer::DiagnosticsBuffer;
use photon_native::diagnostics_export::CallDiagnosticsLines;
use photon_api::settings::Edit;
use photon_iced::diagnostics::{Diagnostics, NOTHING_KEPT};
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

#[cfg(not(target_arch = "wasm32"))]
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
fn the_telemetry_page_saves_diagnostics_and_says_where() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let (log, calls) = (DiagnosticsBuffer::new(8), CallDiagnosticsLines::new(8));
    let mut shell = support::shell(support::client()).with_diagnostics(Diagnostics::new(
        log,
        calls,
        Some(dir.path().to_path_buf()),
    ));

    support::send(
        &mut shell,
        edit("telemetry", "diagnostics", Edit::Action("save")),
    );

    let saved: Vec<_> = std::fs::read_dir(dir.path())
        .expect("the folder reads")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    let [file] = saved.as_slice() else {
        panic!("expected one diagnostics file, found {saved:?}");
    };
    assert!(
        support::shows(&shell, &format!("Diagnostics saved to {}", file.display())),
        "the save did not say where the file went"
    );
}

#[test]
fn a_run_that_keeps_no_lines_says_so_instead_of_saving() {
    let mut shell = support::shell(support::client());

    support::send(
        &mut shell,
        edit("telemetry", "diagnostics", Edit::Action("save")),
    );

    assert!(
        support::shows(&shell, NOTHING_KEPT),
        "the save request vanished without a word"
    );
}

#[test]
fn its_shortcut_saves_diagnostics_too() {
    let mut shell = support::shell(support::client());

    support::send(&mut shell, Message::SaveDiagnostics);

    assert!(support::shows(&shell, NOTHING_KEPT));
}
