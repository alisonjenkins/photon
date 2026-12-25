//! Handing a file straight to somebody: the choice on the card of files, and the cards of
//! what is offered and on its way.
#![allow(clippy::expect_used)]

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use photon_api::RoomId;
use photon_api::direct_files::SEE_EACH_OTHER;
use photon_client::DirectPeer;
use photon_client::DirectStep;
use photon_client::DirectWord;
use photon_client::HeardDirectWord;
use photon_client::RoomKind;
use photon_client::RoomSummary;
use photon_core::FakeCore;
use photon_iced::direct_files::ACCEPT_FILE;
use photon_iced::direct_files::DECLINE_FILE;
use photon_iced::direct_files::STOP_FILE;
use photon_iced::send_files::HAND_OVER;
use photon_iced::send_files::SEND_FILES;
use photon_iced::send_files::SendFilesMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_platform::BoxFuture;
use photon_platform::direct_link::Answered;
use photon_platform::direct_link::DirectLinks;
use photon_platform::direct_link::NoLink;
use photon_platform::direct_link::TakeAnswer;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shell;
use support::shows;

const CHAT: &str = "!chat:example.org";

/// Finds nobody.
struct Alone;

impl DirectLinks for Alone {
    fn offer(&self, _: Vec<String>) -> BoxFuture<'_, Result<(String, TakeAnswer), NoLink>> {
        Box::pin(std::future::ready(Err(NoLink)))
    }

    fn answer(
        &self,
        _: String,
        _: Vec<String>,
    ) -> BoxFuture<'_, Result<Answered, NoLink>> {
        Box::pin(std::future::ready(Err(NoLink)))
    }
}

/// The chat called Ana open, with Ana alone or with others in it.
fn chat(kind: RoomKind) -> Shell<FakeCore> {
    let chat = RoomSummary {
        kind,
        ..room(CHAT, "Ana")
    };
    let mut shell = shell(client().with_room(chat, Vec::new()));
    shell.core().use_direct_links(Arc::new(Alone));
    shell.core().port().chat_with(DirectPeer {
        user_id: "@ana:example.org".to_owned(),
        devices: vec!["ANA".to_owned()],
    });
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(CHAT)));
    send(&mut shell, Message::CoreChanged);
    shell
}

/// A file too large for a chat, which takes no room on the disk.
fn large(folder: &tempfile::TempDir) -> PathBuf {
    let path = folder.path().join("game.zip");
    let file = std::fs::File::create(&path).expect("a file");
    file.set_len(150_000_000).expect("it is large");
    path
}

fn told(shell: &Shell<FakeCore>) -> Vec<DirectStep> {
    let words = shell.core().port().take_direct_words();
    words.into_iter().map(|(_, word)| word.step).collect()
}

fn says(shell: &mut Shell<FakeCore>, step: DirectStep) {
    shell.core().port().deliver_direct_word(HeardDirectWord {
        user_id: "@ana:example.org".to_owned(),
        device_id: "ANA".to_owned(),
        name: "Ana".to_owned(),
        word: DirectWord {
            id: "a1".to_owned(),
            room_id: CHAT.to_owned(),
            step,
        },
    });
    send(shell, Message::CoreChanged);
    send(shell, Message::CoreChanged);
}

#[test]
fn a_large_file_can_go_straight_to_the_one_person_of_a_chat() {
    let folder = tempfile::tempdir().expect("a folder");
    let mut shell = chat(RoomKind::Direct);
    let dropped = SendFilesMsg::Dropped(large(&folder));
    send(&mut shell, Message::SendFiles(dropped));
    assert!(shows(&shell, HAND_OVER));
    assert!(!shows(&shell, SEND_FILES), "it does not go through the chat");
    // The task waits for Ana for as long as it takes, so it is only started here.
    let task = shell.update(Message::SendFiles(SendFilesMsg::HandOver(0)));
    assert!(!shows(&shell, HAND_OVER));
    assert!(shows(&shell, "Waiting for them to accept game.zip (150 MB)"));
    drop(task);
    click(&mut shell, STOP_FILE);
    assert!(!shows(&shell, STOP_FILE));
}

#[test]
fn in_a_room_a_large_file_is_only_refused() {
    let folder = tempfile::tempdir().expect("a folder");
    let mut shell = chat(RoomKind::Room);
    let dropped = SendFilesMsg::Dropped(large(&folder));
    send(&mut shell, Message::SendFiles(dropped));
    assert!(!shows(&shell, HAND_OVER));
}

#[test]
fn an_offer_can_be_declined_or_accepted() {
    let mut shell = chat(RoomKind::Direct);
    let offer = || DirectStep::Offer {
        name: "game.zip".to_owned(),
        bytes: 4_000_000_000,
    };
    says(&mut shell, offer());
    assert!(shows(&shell, "Ana wants to send you game.zip (4.0 GB)"));
    assert!(shows(&shell, SEE_EACH_OTHER));
    click(&mut shell, DECLINE_FILE);
    assert!(!shows(&shell, ACCEPT_FILE));
    assert_eq!(told(&shell), [DirectStep::End]);

    says(&mut shell, offer());
    says(&mut shell, DirectStep::End);
    assert!(!shows(&shell, ACCEPT_FILE), "Ana took it back");

    says(&mut shell, offer());
    click(&mut shell, ACCEPT_FILE);
    send(&mut shell, Message::CoreChanged);
    // No folder for downloads here, so it goes no further.
    assert!(shows(
        &shell,
        "game.zip did not arrive. The file couldn't be saved. The disk may be full."
    ));
}
