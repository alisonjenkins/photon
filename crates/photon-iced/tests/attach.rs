//! Attaching a file through the chooser, and pasting a picture with a preview (017 T043, rows
//! 52 and 53).
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use photon_client::fake::{FakeClient, Operation};
use photon_client::{ItemBody, ItemContent, TimelineItem};
use iced::futures::executor::block_on;
use iced::widget::text_editor::{Action, Edit};
use photon_api::EventId;
use photon_api::drafts::DraftAttachment;
use photon_api::drafts::DraftsApi;
use photon_api::drafts::LONG_PASTE_CHARS;
use photon_api::drafts::MOST_MESSAGE_BYTES;
use photon_api::drafts::PASTED_TEXT_NAME;
use photon_core::FakeCore;
use photon_iced::attach::{Attachments, MAX_ATTACH_BYTES};
use photon_iced::composer::{ATTACH, ComposerMsg, PASTE_AS_TEXT, REMOVE};
use photon_iced::send_files::ADD_FILES;
use photon_iced::send_files::CAPTION;
use photon_iced::send_files::LEAVE_OUT;
use photon_iced::send_files::SEND_EARLIER;
use photon_iced::send_files::SEND_FILES;
use photon_iced::send_files::SendFilesMsg;
use photon_iced::shell::{Message, Shell};
use photon_iced::timeline::TimelineMsg;
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

/// What the stand-in clipboard and chooser hand over next, and how often each was asked.
#[derive(Default)]
struct Desk {
    clipboard: Mutex<Option<Result<Option<DraftAttachment>, String>>>,
    chooser: Mutex<Option<Result<Vec<PathBuf>, String>>>,
    copied: Mutex<Vec<PathBuf>>,
    reads: Mutex<usize>,
    chooses: Mutex<usize>,
}

impl Desk {
    fn attachments(self: &Arc<Self>) -> Attachments {
        let read = Arc::clone(self);
        let choose = Arc::clone(self);
        let copied = Arc::clone(self);
        Attachments::new(
            move || {
                let mut reads = read.reads.lock().expect("reads");
                *reads = reads.saturating_add(1);
                drop(reads);
                let next = read.clipboard.lock().expect("clipboard").clone();
                Box::pin(async move { next.unwrap_or(Ok(None)) })
            },
            || Box::pin(async { panic!("the composer attaches any number of files") }),
        )
        .with_files(
            move || {
                let mut chooses = choose.chooses.lock().expect("chooses");
                *chooses = chooses.saturating_add(1);
                drop(chooses);
                let next = choose.chooser.lock().expect("chooser").clone();
                Box::pin(async move { next.unwrap_or(Ok(Vec::new())) })
            },
            move || {
                let files = copied.copied.lock().expect("copied").clone();
                Box::pin(async move { Ok(files) })
            },
        )
    }

    fn holds_picture(&self) {
        let picture = photon_native::clipboard::from_rgba(
            4,
            2,
            [9, 9, 9, 255].repeat(8),
            MAX_ATTACH_BYTES,
        )
        .expect("a PNG");
        *self.clipboard.lock().expect("clipboard") = Some(Ok(Some(picture)));
    }
}

fn opened(desk: &Arc<Desk>) -> (Shell<FakeCore>, FakeClient) {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(RANDOM, "Random"), Vec::new());
    let mut shell = shell(client.clone()).with_attachments(desk.attachments());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    (shell, client)
}

fn type_text(shell: &mut Shell<FakeCore>, text: &str) {
    for c in text.chars() {
        send(
            shell,
            Message::Composer(ComposerMsg::Edit(Action::Edit(Edit::Insert(c)))),
        );
    }
}

/// The room's items as the server holds them, oldest first.
fn items(client: &FakeClient, room: &str) -> Vec<TimelineItem> {
    block_on(client.open_timeline(room)).expect("the room's timeline")
}

fn content(item: &TimelineItem) -> &ItemContent {
    match &item.body {
        ItemBody::Event(event) => &event.content,
        other => panic!("not an event: {other:?}"),
    }
}

/// Files named `names` in `folder`, each holding its own name.
fn files(folder: &tempfile::TempDir, names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|name| {
            let path = folder.path().join(name);
            std::fs::write(&path, name).expect("the file is written");
            path
        })
        .collect()
}

/// What each file in the room is called and what was written with it, oldest first.
fn sent(client: &FakeClient) -> Vec<(String, Option<String>)> {
    items(client, GENERAL)
        .iter()
        .map(|item| match content(item) {
            ItemContent::File { name, caption, .. } => (name.clone(), caption.clone()),
            other => panic!("not a file: {other:?}"),
        })
        .collect()
}

#[test]
fn chosen_files_wait_on_a_card_and_go_in_order_with_the_caption() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Arc::new(Desk::default());
    *desk.chooser.lock().expect("chooser") =
        Some(Ok(files(&folder, &["notes.pdf", "plan.txt", "extra.zip"])));
    let (mut shell, client) = opened(&desk);

    click(&mut shell, ATTACH);
    assert!(shows(&shell, "notes.pdf") && shows(&shell, "9 B"));
    assert!(sent(&client).is_empty(), "sent before they were looked over");

    send(&mut shell, Message::SendFiles(SendFilesMsg::Remove(2)));
    let caption = SendFilesMsg::Caption("For Friday".to_owned());
    send(&mut shell, Message::SendFiles(caption));
    click(&mut shell, SEND_FILES);

    assert_eq!(
        sent(&client),
        [
            ("notes.pdf".to_owned(), Some("For Friday".to_owned())),
            ("plan.txt".to_owned(), None),
        ]
    );
    assert!(!shows(&shell, CAPTION), "the card stays open");
    assert!(shows(&shell, "For Friday"), "the caption is not in the room");
}

#[test]
fn dropped_files_gather_on_one_card_and_a_folder_says_why_it_is_not_there() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Arc::new(Desk::default());
    let (mut shell, client) = opened(&desk);
    for path in files(&folder, &["one.txt", "two.txt"]) {
        send(&mut shell, Message::SendFiles(SendFilesMsg::Dropped(path)));
    }
    let dropped = SendFilesMsg::Dropped(folder.path().to_owned());
    send(&mut shell, Message::SendFiles(dropped));

    assert!(shows(&shell, "Send these 2 files?"));
    click(&mut shell, LEAVE_OUT);
    assert!(shows(&shell, "Send this file?") && !shows(&shell, "one.txt"));
    click(&mut shell, SEND_FILES);
    assert_eq!(sent(&client), [("two.txt".to_owned(), None)]);
}

#[test]
fn files_go_in_the_order_and_under_the_names_given_on_the_card() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Arc::new(Desk::default());
    let (mut shell, client) = opened(&desk);
    for path in files(&folder, &["one.txt", "two.txt"]) {
        send(&mut shell, Message::SendFiles(SendFilesMsg::Dropped(path)));
    }
    *desk.chooser.lock().expect("chooser") = Some(Ok(files(&folder, &["three.txt"])));
    click(&mut shell, ADD_FILES);
    assert!(shows(&shell, "Send these 3 files?"));

    // The first file has no such button.
    click(&mut shell, SEND_EARLIER);
    let renamed = SendFilesMsg::Rename(0, "second to none".to_owned());
    send(&mut shell, Message::SendFiles(renamed));
    click(&mut shell, SEND_FILES);

    let names: Vec<String> = sent(&client).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["second to none.txt", "one.txt", "three.txt"]);
}

#[test]
fn a_file_that_cannot_be_sent_stays_on_the_card_to_try_again() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Arc::new(Desk::default());
    let (mut shell, client) = opened(&desk);
    for path in files(&folder, &["one.txt", "two.txt"]) {
        send(&mut shell, Message::SendFiles(SendFilesMsg::Dropped(path)));
    }
    client.fail_next(Operation::SendFile, "no");
    click(&mut shell, SEND_FILES);
    assert!(shows(&shell, "one.txt") && shows(&shell, "two.txt"));

    click(&mut shell, SEND_FILES);
    assert_eq!(sent(&client).len(), 2);
}

#[test]
fn files_copied_in_a_file_manager_are_pasted_onto_the_card() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Arc::new(Desk::default());
    *desk.copied.lock().expect("copied") = files(&folder, &["notes.pdf"]);
    let (mut shell, _) = opened(&desk);
    send(&mut shell, Message::Composer(ComposerMsg::Paste));
    assert!(shows(&shell, "notes.pdf"));
}

#[test]
fn closing_the_chooser_sends_nothing_and_a_failure_says_why() {
    let desk = Arc::new(Desk::default());
    let (mut shell, client) = opened(&desk);

    click(&mut shell, ATTACH);
    assert!(items(&client, GENERAL).is_empty(), "a closed chooser sent something");

    *desk.chooser.lock().expect("chooser") = Some(Err("notes.pdf is over 100 MiB".to_owned()));
    click(&mut shell, ATTACH);
    assert!(
        shows(&shell, "notes.pdf is over 100 MiB"),
        "the chooser's failure is not shown"
    );
}

#[test]
fn a_pasted_picture_shows_a_preview_and_goes_before_the_text() {
    let desk = Arc::new(Desk::default());
    desk.holds_picture();
    let (mut shell, client) = opened(&desk);

    type_text(&mut shell, "look");
    send(&mut shell, Message::Composer(ComposerMsg::Paste));
    let label = shell
        .gui()
        .composer_area()
        .attachment()
        .map(DraftAttachment::label)
        .expect("the picture is the draft's attachment");
    assert!(label.starts_with("image.png \u{b7} "), "{label}");
    assert!(shows(&shell, &label), "no preview line for the pasted picture");
    assert!(shows(&shell, REMOVE), "the preview has no Remove");

    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);

    let sent = items(&client, GENERAL);
    let kinds: Vec<_> = sent.iter().map(content).collect();
    assert!(
        matches!(
            kinds.as_slice(),
            [ItemContent::Image { .. }, ItemContent::Text { body }] if body == "look"
        ),
        "not the picture, then the text: {kinds:?}"
    );
    assert!(!shows(&shell, REMOVE), "the preview outlived its send");
}

#[test]
fn a_picture_alone_is_sent_by_enter() {
    let desk = Arc::new(Desk::default());
    desk.holds_picture();
    let (mut shell, client) = opened(&desk);

    send(&mut shell, Message::Composer(ComposerMsg::Paste));
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);

    let sent = items(&client, GENERAL);
    assert!(
        matches!(sent.as_slice(), [only] if matches!(content(only), ItemContent::Image { .. })),
        "the picture was not sent on its own: {sent:?}"
    );
}

#[test]
fn remove_drops_the_picture_and_keeps_the_text() {
    let desk = Arc::new(Desk::default());
    desk.holds_picture();
    let (mut shell, client) = opened(&desk);

    type_text(&mut shell, "hi");
    send(&mut shell, Message::Composer(ComposerMsg::Paste));
    click(&mut shell, REMOVE);
    assert!(!shows(&shell, REMOVE), "Remove left the preview");

    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);
    let sent = items(&client, GENERAL);
    assert!(
        matches!(sent.as_slice(), [only] if matches!(content(only), ItemContent::Text { body } if body == "hi")),
        "a removed picture was sent: {sent:?}"
    );
}

#[test]
fn the_picture_stays_with_its_own_rooms_draft() {
    let desk = Arc::new(Desk::default());
    desk.holds_picture();
    let (mut shell, _client) = opened(&desk);

    send(&mut shell, Message::Composer(ComposerMsg::Paste));
    click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, REMOVE), "the picture followed into another room");

    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, REMOVE), "the picture was lost on coming back");
}

#[test]
fn a_clipboard_with_no_picture_attaches_nothing_and_a_failure_says_why() {
    let desk = Arc::new(Desk::default());
    let (mut shell, _client) = opened(&desk);

    send(&mut shell, Message::Composer(ComposerMsg::Paste));
    assert!(!shows(&shell, REMOVE), "an empty clipboard attached something");
    assert_eq!(*desk.reads.lock().expect("reads"), 1);

    *desk.clipboard.lock().expect("clipboard") =
        Some(Err("image.png is over 100 MiB".to_owned()));
    send(&mut shell, Message::Composer(ComposerMsg::Paste));
    assert!(
        shows(&shell, "image.png is over 100 MiB"),
        "the paste's failure is not shown"
    );
}

#[test]
fn attach_does_nothing_until_a_room_is_open() {
    let desk = Arc::new(Desk::default());
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let mut shell = shell(client).with_attachments(desk.attachments());
    send(&mut shell, Message::Composer(ComposerMsg::Attach));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::Composer(ComposerMsg::Attach));
    assert_eq!(
        *desk.chooses.lock().expect("chooses"),
        0,
        "the chooser opened with no room to send to"
    );
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::Composer(ComposerMsg::Attach));
    assert_eq!(*desk.chooses.lock().expect("chooses"), 1, "the open room's chooser");
}

fn paste_text(shell: &mut Shell<FakeCore>, text: &str) {
    let paste = Action::Edit(Edit::Paste(Arc::new(text.to_owned())));
    send(shell, Message::Composer(ComposerMsg::Edit(paste)));
}

#[test]
fn a_long_paste_waits_as_a_file_and_can_be_text_after_all() {
    let (mut shell, client) = opened(&Arc::new(Desk::default()));
    let long = "a line of a log\n".repeat(1_000);
    type_text(&mut shell, "see: ");
    paste_text(&mut shell, &long);
    assert_eq!(shell.gui().composer_area().text(), "see: ");
    assert!(shell.gui().composer_area().attachment().is_some());

    click(&mut shell, PASTE_AS_TEXT);
    assert_eq!(shell.gui().composer_area().text(), format!("see: {long}"));
    assert_eq!(shell.gui().composer_area().attachment(), None);
    assert!(items(&client, GENERAL).is_empty(), "something was sent");
}

#[test]
fn a_long_paste_is_sent_whole_as_a_text_file() {
    let (mut shell, client) = opened(&Arc::new(Desk::default()));
    paste_text(&mut shell, &"x".repeat(MOST_MESSAGE_BYTES + 1));
    assert!(
        !shows(&shell, PASTE_AS_TEXT),
        "no message can carry this much"
    );
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);
    assert_eq!(sent(&client), [(PASTED_TEXT_NAME.to_owned(), None)]);
}

#[test]
fn a_short_paste_goes_in_the_field() {
    let (mut shell, _client) = opened(&Arc::new(Desk::default()));
    let short = "x".repeat(LONG_PASTE_CHARS);
    paste_text(&mut shell, &short);
    assert_eq!(shell.gui().composer_area().text(), short);
    assert_eq!(shell.gui().composer_area().attachment(), None);
}

/// The message each item in General answers, oldest first.
fn answers(client: &FakeClient) -> Vec<Option<String>> {
    items(client, GENERAL)
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Event(event) => Some(
                event
                    .in_reply_to
                    .as_ref()
                    .map(|quote| quote.event_id.clone()),
            ),
            _ => None,
        })
        .collect()
}

/// General open, holding one message from Bob that the composer answers.
fn replying(desk: &Arc<Desk>) -> (Shell<FakeCore>, FakeClient) {
    let asked = support::message_from_bob("ask", "Have you got the notes?");
    let client = client().with_room(room(GENERAL, "General"), vec![asked]);
    let mut shell = shell(client.clone()).with_attachments(desk.attachments());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    let reply = TimelineMsg::Reply {
        event: EventId::new("$ask"),
        sender: "Bob".into(),
    };
    send(&mut shell, Message::Timeline(reply));
    assert!(shows(&shell, "Cancel reply"));
    (shell, client)
}

#[test]
fn a_picture_alone_answers_the_message_being_replied_to() {
    let desk = Arc::new(Desk::default());
    desk.holds_picture();
    let (mut shell, client) = replying(&desk);

    send(&mut shell, Message::Composer(ComposerMsg::Paste));
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);

    assert_eq!(answers(&client), [None, Some("$ask".to_owned())]);
    assert!(!shows(&shell, "Cancel reply"), "the reply was not ended");
}

#[test]
fn the_first_file_of_several_answers_the_message_being_replied_to() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Arc::new(Desk::default());
    *desk.chooser.lock().expect("chooser") = Some(Ok(files(&folder, &["notes.pdf", "plan.txt"])));
    let (mut shell, client) = replying(&desk);

    click(&mut shell, ATTACH);
    click(&mut shell, SEND_FILES);

    assert_eq!(answers(&client), [None, Some("$ask".to_owned()), None]);
    assert!(!shows(&shell, "Cancel reply"), "the reply was not ended");
}

#[test]
fn a_file_that_was_not_sent_keeps_the_reply() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Arc::new(Desk::default());
    *desk.chooser.lock().expect("chooser") = Some(Ok(files(&folder, &["notes.pdf"])));
    let (mut shell, client) = replying(&desk);

    click(&mut shell, ATTACH);
    client.fail_next(Operation::SendFile, "offline");
    click(&mut shell, SEND_FILES);
    let draft = shell.core().composer_draft_id(GENERAL, None);
    assert!(shell.core().reply(&draft).is_some(), "the reply was dropped");
    click(&mut shell, SEND_FILES);

    assert_eq!(answers(&client), [None, Some("$ask".to_owned())]);
}
