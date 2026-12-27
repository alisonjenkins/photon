//! Files and pictures sent from the window of a thread, while the main window shows another room.

#![allow(clippy::expect_used)]

mod support;

use std::path::PathBuf;

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use iced::window;
use iced_test::simulator;
use photon_api::thread_window::ThreadWindowApi;
use photon_client::ItemBody;
use photon_core::FakeCore;
use photon_iced::attach::Attachments;
use photon_iced::composer::ATTACH;
use photon_iced::composer::ComposerMsg;
use photon_iced::composer::REMOVE;
use photon_iced::send_files::ROOM_CHANGED;
use photon_iced::send_files::SEND_FILES;
use photon_iced::send_files::SendFilesMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::thread_window::OPEN;
use photon_iced::thread_window::ThreadWindowMsg;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const GAMES: &str = "!games:example.org";

/// A chooser that answers `files`, and a picture on the clipboard.
fn desk(files: Vec<PathBuf>) -> Attachments {
    let picture = photon_native::clipboard::from_rgba(4, 2, [9, 9, 9, 255].repeat(8), 1 << 20)
        .expect("a PNG");
    Attachments::new(
        move || {
            let picture = picture.clone();
            Box::pin(async move { Ok(Some(picture)) })
        },
        || Box::pin(async { Ok(None) }),
    )
    .with_files(
        move || {
            let files = files.clone();
            Box::pin(async move { Ok(files) })
        },
        || Box::pin(async { Ok(Vec::new()) }),
    )
}

/// The thread of "plans?" in its window, with Games open in the main one.
fn moved(files: Vec<PathBuf>) -> (Shell<FakeCore>, window::Id) {
    let root = |id: &str, body: &str| {
        let mut root = message_from_bob(id, body);
        if let ItemBody::Event(event) = &mut root.body {
            event.thread_replies = 1;
        }
        root
    };
    let client = client()
        .with_room(room(GENERAL, "General"), vec![root("m1", "plans?")])
        .with_room(room(GAMES, "Games"), vec![root("g1", "chess")]);
    let mut shell = shell(client).with_attachments(desk(files));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    let id = move_thread(&mut shell, "General");
    click(&mut shell, "Games");
    send(&mut shell, Message::CoreChanged);
    (shell, id)
}

fn move_thread(shell: &mut Shell<FakeCore>, room: &str) -> window::Id {
    for press in [room, "1 reply", OPEN] {
        click(shell, press);
        send(shell, Message::CoreChanged);
    }
    shell.gui().thread_window().id().expect("a window")
}

fn window_shows(shell: &Shell<FakeCore>, id: window::Id, text: &str) -> bool {
    simulator(shell.view_of(id)).find(text).is_ok()
}

fn press(shell: &mut Shell<FakeCore>, id: window::Id, text: &str) {
    let button = support::named_button(shell.view_of(id), text);
    let messages: Vec<_> = {
        let mut ui = simulator(shell.view_of(id));
        if ui.click(text).is_err() {
            ui.point_at(button.expect("it is in the window"));
            ui.simulate(iced_test::simulator::click());
        }
        ui.into_messages().collect()
    };
    for message in messages {
        send(shell, message);
    }
    send(shell, Message::CoreChanged);
}

fn compose(shell: &mut Shell<FakeCore>, message: ComposerMsg) {
    send(
        shell,
        Message::ThreadWindow(ThreadWindowMsg::Composer(message)),
    );
    send(shell, Message::CoreChanged);
}

fn drop_file(shell: &mut Shell<FakeCore>, path: PathBuf) {
    let dropped = ThreadWindowMsg::SendFiles(SendFilesMsg::Dropped(path));
    send(shell, Message::ThreadWindow(dropped));
}

fn file(folder: &tempfile::TempDir, name: &str) -> PathBuf {
    let path = folder.path().join(name);
    std::fs::write(&path, name).expect("the file is written");
    path
}

#[test]
fn chosen_files_go_to_the_thread_and_not_to_the_open_room() {
    let folder = tempfile::tempdir().expect("a folder");
    let files = vec![file(&folder, "one.txt"), file(&folder, "two.txt")];
    let (mut shell, id) = moved(files);

    press(&mut shell, id, ATTACH);
    assert!(window_shows(&shell, id, "Send these 2 files?"));
    assert!(
        !shows(&shell, "Send these 2 files?"),
        "the main window asks too"
    );

    press(&mut shell, id, SEND_FILES);

    assert!(!window_shows(&shell, id, SEND_FILES), "the card stays");
    assert!(window_shows(&shell, id, "one.txt") && window_shows(&shell, id, "two.txt"));
    assert!(!shows(&shell, "one.txt"), "it went to the open room");
}

#[test]
fn a_pasted_picture_waits_on_the_answer_and_goes_with_it() {
    let (mut shell, id) = moved(Vec::new());
    compose(
        &mut shell,
        ComposerMsg::Edit(Action::Edit(Edit::Insert('x'))),
    );

    compose(&mut shell, ComposerMsg::Paste);
    assert!(window_shows(&shell, id, REMOVE), "the picture is not shown");

    compose(&mut shell, ComposerMsg::Send);

    let composer = &shell.gui().thread_window().composer;
    assert!(
        composer.attachment().is_none(),
        "the picture stays on the draft"
    );
    assert_eq!(composer.text(), "");
    assert!(window_shows(&shell, id, "x"));
    let thread = shell.core().kept_thread().snapshot();
    assert_eq!(thread.rows.len(), 3, "a picture and its words");
}

#[test]
fn a_picture_is_taken_off_the_answer() {
    let (mut shell, id) = moved(Vec::new());
    compose(&mut shell, ComposerMsg::Paste);

    press(&mut shell, id, REMOVE);

    assert!(shell.gui().thread_window().composer.attachment().is_none());
}

#[test]
fn a_long_paste_becomes_a_file_in_the_window_too() {
    let (mut shell, _) = moved(Vec::new());
    let long = "word ".repeat(2000);

    let paste = Action::Edit(Edit::Paste(std::sync::Arc::new(long)));
    compose(&mut shell, ComposerMsg::Edit(paste));

    let composer = &shell.gui().thread_window().composer;
    assert_eq!(composer.text(), "");
    assert!(composer.attachment().is_some());
}

#[test]
fn escape_in_the_window_closes_its_card() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut shell, id) = moved(Vec::new());
    drop_file(&mut shell, file(&folder, "one.txt"));
    assert!(window_shows(&shell, id, SEND_FILES));

    send(&mut shell, Message::Escape(id));

    assert!(!window_shows(&shell, id, SEND_FILES));
}

#[test]
fn files_for_one_thread_do_not_go_to_the_next_one_in_the_window() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut shell, id) = moved(Vec::new());
    drop_file(&mut shell, file(&folder, "one.txt"));

    assert_eq!(move_thread(&mut shell, "Games"), id);

    if window_shows(&shell, id, SEND_FILES) {
        press(&mut shell, id, SEND_FILES);
        assert!(window_shows(&shell, id, ROOM_CHANGED));
    }
    let thread = shell.core().kept_thread().snapshot();
    assert_eq!(thread.rows.len(), 1, "the file is in the wrong thread");
}
