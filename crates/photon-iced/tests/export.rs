//! Exporting a chat in the iced window (spec 021 S8.2), over the real core and its in-memory
//! back-end.
#![allow(clippy::panic)]

mod support;

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use photon_api::export::ExportFormat;
use photon_api::export::ExportRange;
use photon_api::export::ExportState;
use photon_api::export::ExportVm;
use photon_api::export::NOT_ENCRYPTED;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::export::ExportArea;
use photon_iced::export::ExportMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// The card is open for General, whose one message is from long ago.
fn exporting(test: &str) -> (Shell<FakeCore>, PathBuf) {
    let messages = vec![message_from_bob("1", "hello")];
    let mut shell = shell(client().with_room(room(GENERAL, "General"), messages));
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("iced-export-{test}"));
    // Left by an earlier run, or not there.
    let _ = std::fs::remove_dir_all(&folder);
    let opener = Arc::new(|_: &Path| Ok(()));
    shell.core().use_downloads(Some(folder.clone()), opener);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Room info");
    click(&mut shell, "Export chat");
    (shell, folder)
}

#[test]
fn a_chat_is_exported_with_the_range_and_format_chosen() {
    let (mut shell, folder) = exporting("saves");
    assert!(shows(&shell, "Export General"), "the card did not open");
    assert!(shows(&shell, NOT_ENCRYPTED), "no warning");
    click(&mut shell, "Everything");
    click(&mut shell, "Plain text");
    click(&mut shell, "Export");
    let line = "Saved 1 message to Chat with General.txt in Downloads.";
    support::settle_shows(&mut shell, line);
    let file = std::fs::read_to_string(folder.join("Chat with General.txt"));
    assert!(file.is_ok_and(|text| text.contains("hello")));
    click(&mut shell, "Done");
    assert!(!shows(&shell, "Export General"), "the card stayed open");
}

#[test]
fn a_time_without_messages_is_said_and_escape_closes_the_card() {
    let (mut shell, _) = exporting("empty");
    click(&mut shell, "Last 7 days");
    click(&mut shell, "Export");
    support::settle_shows(&mut shell, "Nobody wrote anything here in that time.");
    assert!(shows(&shell, "Last 7 days"), "it cannot be tried again");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "Export General"), "Escape left the card");
}

#[test]
fn a_running_export_counts_and_offers_only_to_stop() {
    let card = ExportVm {
        room: photon_api::RoomId::new(GENERAL),
        name: "General".into(),
        range: ExportRange::default(),
        format: ExportFormat::default(),
        state: ExportState::Reading(300),
    };
    let mut area = ExportArea::default();
    area.show(Some(&card));
    let drawn = area.card().unwrap_or_else(|| panic!("no card"));
    let mut ui = iced_test::simulator(drawn);
    assert!(ui.find("Reading the chat… 300 messages so far").is_ok());
    assert!(ui.find("Export").is_err(), "it can be started twice");
    assert!(ui.click("Stop").is_ok(), "it cannot be stopped");
    let sent: Vec<_> = ui.into_messages().collect();
    assert!(matches!(sent[..], [Message::Export(ExportMsg::Close)]));
}
