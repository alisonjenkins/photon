//! Attaching a file through the chooser, and pasting a picture with a preview (017 T043, rows
//! 52 and 53).
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::{Arc, Mutex};

use elementium_client::fake::FakeClient;
use elementium_client::{ItemBody, ItemContent, TimelineItem};
use iced::futures::executor::block_on;
use iced::widget::text_editor::{Action, Edit};
use photon_api::drafts::DraftAttachment;
use photon_core::FakeCore;
use photon_iced::attach::{Attachments, ChosenFile, MAX_ATTACH_BYTES};
use photon_iced::composer::{ATTACH, ComposerMsg, REMOVE};
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

/// What the stand-in clipboard and chooser hand over next, and how often each was asked.
#[derive(Default)]
struct Desk {
    clipboard: Mutex<Option<Result<Option<DraftAttachment>, String>>>,
    chooser: Mutex<Option<Result<Option<ChosenFile>, String>>>,
    reads: Mutex<usize>,
    chooses: Mutex<usize>,
}

impl Desk {
    fn attachments(self: &Arc<Self>) -> Attachments {
        let read = Arc::clone(self);
        let choose = Arc::clone(self);
        Attachments::new(
            move || {
                let mut reads = read.reads.lock().expect("reads");
                *reads = reads.saturating_add(1);
                drop(reads);
                let next = read.clipboard.lock().expect("clipboard").clone();
                Box::pin(async move { next.unwrap_or(Ok(None)) })
            },
            move || {
                let mut chooses = choose.chooses.lock().expect("chooses");
                *chooses = chooses.saturating_add(1);
                drop(chooses);
                let next = choose.chooser.lock().expect("chooser").clone();
                Box::pin(async move { next.unwrap_or(Ok(None)) })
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

#[test]
fn the_attach_button_sends_the_chosen_file_at_once() {
    let desk = Arc::new(Desk::default());
    *desk.chooser.lock().expect("chooser") = Some(Ok(Some(ChosenFile {
        filename: "notes.pdf".to_owned(),
        bytes: b"%PDF".to_vec(),
    })));
    let (mut shell, client) = opened(&desk);

    click(&mut shell, ATTACH);
    send(&mut shell, Message::CoreChanged);

    let sent = items(&client, GENERAL);
    assert!(
        matches!(sent.last().map(content), Some(ItemContent::File { name, .. }) if name == "notes.pdf"),
        "the chosen file was not sent: {sent:?}"
    );
    assert!(shows(&shell, "notes.pdf"), "the sent file is not shown");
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
