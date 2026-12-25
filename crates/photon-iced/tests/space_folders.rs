//! Folders of spaces in the iced window (backlog B98), over the real core and its in-memory
//! back-end.

mod support;

use photon_api::RoomId;
use photon_api::navigation::NavigationApi;
use photon_api::navigation::RailEntry;
use photon_api::room_menu::RoomMove;
use photon_api::rooms::RoomsFailure;
use photon_api::space_folders::FolderChange;
use photon_api::space_folders::FolderId;
use photon_api::space_folders::RailPart;
use photon_client::RoomKind;
use photon_client::RoomSummary;
use photon_client::UnreadCounts;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::rail::FOLDERS;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::space_folders::NEW;
use photon_iced::space_folders::REMOVE;
use photon_iced::space_folders::SpaceFoldersMsg;
use photon_iced::space_folders::TITLE;
use support::click;
use support::keyboard::Key;
use support::keyboard::Keyboard;
use support::client;
use support::room;
use support::send;
use support::shell;
use support::shows;

const FIRST: FolderId = FolderId(1);

/// Signed in, with one space for each name. Each holds a room with two new messages.
fn with_spaces(names: &[&str]) -> Shell<FakeCore> {
    let client = names.iter().fold(client(), |client, name| {
        let inside = format!("!in-{name}:example.org");
        let new = RoomSummary {
            unread: UnreadCounts {
                messages: 2,
                notifications: 2,
                highlights: 0,
            },
            ..room(&inside, &format!("{name} talk"))
        };
        let space = RoomSummary {
            kind: RoomKind::Space {
                children: vec![inside],
            },
            ..room(&format!("!{name}:example.org"), name)
        };
        client
            .with_room(new, Vec::new())
            .with_room(space, Vec::new())
    });
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

fn change(shell: &mut Shell<FakeCore>, change: FolderChange) {
    send(
        shell,
        Message::SpaceFolders(SpaceFoldersMsg::Change(change)),
    );
}

#[test]
fn one_space_needs_no_folders() {
    assert!(!shows(&with_spaces(&["Work"]), FOLDERS));
    assert!(shows(&with_spaces(&["Work", "Games"]), FOLDERS));
}

#[test]
fn the_card_makes_a_folder_and_puts_spaces_in_it() {
    let mut shell = with_spaces(&["Work", "Games", "Music"]);
    click(&mut shell, FOLDERS);
    assert!(shows(&shell, TITLE));
    click(&mut shell, NEW);
    change(&mut shell, FolderChange::Rename(FIRST, "Fun".to_owned()));
    click(&mut shell, "Games");
    click(&mut shell, "Music");
    click(&mut shell, "Done");
    assert!(!shows(&shell, TITLE));

    // Open, with its spaces in it.
    assert!(shows(&shell, "Fun"));
    for initial in ["W", "G", "M"] {
        assert!(shows(&shell, initial), "no {initial}");
    }

    // Folded, its button sums what is new in both.
    assert!(!shows(&shell, "4"));
    change(&mut shell, FolderChange::SetOpen(FIRST, false));
    assert!(shows(&shell, "4"));
}

#[test]
fn a_space_in_another_folder_says_so_and_a_tick_moves_it() {
    let mut shell = with_spaces(&["Work", "Games"]);
    click(&mut shell, FOLDERS);
    click(&mut shell, NEW);
    change(&mut shell, FolderChange::Rename(FIRST, "Fun".to_owned()));
    click(&mut shell, "Games");
    click(&mut shell, NEW);
    click(&mut shell, "Games (now in Fun)");
    assert!(!shows(&shell, "Games (now in Fun)"));
    click(&mut shell, REMOVE);
    // The first folder is shown again, and holds nothing now.
    click(&mut shell, REMOVE);
    assert!(!shows(&shell, REMOVE));
}

#[test]
fn a_space_in_a_folder_still_shows_its_rooms() {
    let mut shell = with_spaces(&["Work", "Games"]);
    change(&mut shell, FolderChange::Add);
    let games = RoomId::new("!Games:example.org");
    change(&mut shell, FolderChange::Put(games.clone(), Some(FIRST)));
    click(&mut shell, "G");
    let nav = shell.core().navigation().snapshot();
    assert_eq!(nav.shown, RailEntry::Space(games));
}

#[test]
fn escape_closes_the_card() {
    let mut shell = with_spaces(&["Work", "Games"]);
    click(&mut shell, FOLDERS);
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, TITLE));
}

/// The spaces on the rail, from the top.
fn on_rail(shell: &Shell<FakeCore>) -> Vec<String> {
    let nav = shell.core().navigation().snapshot();
    let spaces = nav
        .rail
        .iter()
        .filter(|item| matches!(item.entry, RailEntry::Space(_)));
    spaces.map(|item| item.title.to_string()).collect()
}

#[test]
fn spaces_are_put_in_order_from_the_keyboard_without_any_folder() {
    let mut shell = with_spaces(&["Work", "Games"]);
    click(&mut shell, FOLDERS);
    assert_eq!(on_rail(&shell), ["Work", "Games"]);
    let down = SpaceFoldersMsg::Move(
        RailPart::Space(RoomId::new("!Work:example.org")),
        RoomMove::Down,
    );
    // Tab reaches the button, and Enter presses it.
    let mut keys = Keyboard::new();
    let mut pressed = Vec::new();
    for _ in 0..40 {
        let _ = keys.press(shell.view(), Key::Tab);
        pressed = keys.press(shell.view(), Key::Enter);
        if pressed == [Message::SpaceFolders(down.clone())] {
            break;
        }
    }
    assert_eq!(pressed, [Message::SpaceFolders(down.clone())]);
    send(&mut shell, Message::SpaceFolders(down));
    send(&mut shell, Message::CoreChanged);
    assert_eq!(on_rail(&shell), ["Games", "Work"]);
}

#[test]
fn a_refused_move_is_told_on_the_card() {
    let mut shell = with_spaces(&["Work", "Games"]);
    click(&mut shell, FOLDERS);
    let failure = RoomsFailure::Failed {
        operation: "Moving the space",
    };
    let words = failure.to_string();
    send(
        &mut shell,
        Message::SpaceFolders(SpaceFoldersMsg::Moved(Err(failure))),
    );
    assert!(shows(&shell, &words));
}
