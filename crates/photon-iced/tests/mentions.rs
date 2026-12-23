//! The @mention picker (spec 017, T039): the core's mention list drawn as rows Tab reaches,
//! its highlight, and picks that go back to the core.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use iced::widget::text_editor::{Action, Edit};
use photon_api::drafts::{
    DraftEdit, DraftsApi, MentionCandidate, MentionPick, MentionQuery, MentionTarget, MentionsVm,
    ROOM_MENTION,
};
use photon_api::{DraftId, RoomId, UserId};
use photon_client::RoomMember;
use photon_core::FakeCore;
use photon_iced::composer::{ComposerMsg, FIELD_ID};
use photon_iced::mentions::{
    DISC, MentionMsg, MentionPicker, avatar_color, disc_style, initial, row_style,
};
use photon_iced::shell::{Message, Shell};
use support::keyboard::{Key, Keyboard};
use support::{click, client, room, run, send, shell, shows};

const GENERAL: &str = "!general:example.org";

fn draft() -> DraftId {
    DraftId::Composer(RoomId::new(GENERAL))
}

fn candidate(user: &str, name: &str) -> MentionCandidate {
    MentionCandidate {
        target: MentionTarget::User(UserId::new(user)),
        name: Arc::from(name),
        avatar: None,
    }
}

/// The core's list for the composer's draft while `@al` is typed at the start.
fn list(people: &[(&str, &str)]) -> MentionsVm {
    MentionsVm {
        draft: Some(draft()),
        query: Some(MentionQuery {
            start: 0,
            end: 3,
            text: Arc::from("al"),
        }),
        results: people
            .iter()
            .map(|(user, name)| candidate(user, name))
            .collect(),
    }
}

fn two() -> MentionsVm {
    list(&[
        ("@alice:example.org", "Alice"),
        ("@alan:example.org", "Alan"),
    ])
}

/// A picker bound to the composer's draft, showing `vm`.
fn picker(vm: &MentionsVm) -> MentionPicker {
    let mut picker = MentionPicker::default();
    picker.bind(Some(draft()));
    picker.show(vm);
    picker
}

fn highlighted(picker: &MentionPicker) -> Option<&str> {
    picker
        .highlighted()
        .map(|candidate| candidate.name.as_ref())
}

fn member(user: &str) -> MentionTarget {
    MentionTarget::User(UserId::new(user))
}

fn pick(user: &str) -> (DraftId, MentionTarget) {
    (draft(), member(user))
}

#[test]
fn an_open_list_shows_each_member_with_initial_name_and_id() {
    let picker = picker(&two());
    assert!(picker.is_open());
    let view = picker.view().expect("the open list draws");
    let mut ui = iced_test::simulator(view);
    for shown in [
        "Alice",
        "@alice:example.org",
        "A",
        "Alan",
        "@alan:example.org",
    ] {
        assert!(ui.find(shown).is_ok(), "the list does not show {shown:?}");
    }
}

#[test]
fn no_query_no_match_or_another_draft_shows_no_list() {
    let mut none = two();
    none.query = None;
    let empty = list(&[]);
    let mut other = two();
    other.draft = Some(DraftId::Composer(RoomId::new("!other:example.org")));
    for vm in [none, empty, other] {
        let picker = picker(&vm);
        assert!(!picker.is_open(), "{vm:?} opened the list");
        assert!(picker.view().is_none(), "{vm:?} drew a list");
    }
    let mut unbound = MentionPicker::default();
    unbound.show(&two());
    assert!(!unbound.is_open(), "a list showed with no composer bound");
}

#[test]
fn the_first_row_starts_highlighted_and_the_arrows_wrap() {
    let mut picker = picker(&list(&[
        ("@alice:example.org", "Alice"),
        ("@alan:example.org", "Alan"),
        ("@al:example.org", "Al"),
    ]));
    assert_eq!(highlighted(&picker), Some("Alice"));
    assert_eq!(picker.update(MentionMsg::Down), None);
    assert_eq!(highlighted(&picker), Some("Alan"));
    let _ = picker.update(MentionMsg::Down);
    let _ = picker.update(MentionMsg::Down);
    assert_eq!(
        highlighted(&picker),
        Some("Alice"),
        "Down from the last wraps"
    );
    assert_eq!(picker.update(MentionMsg::Up), None);
    assert_eq!(highlighted(&picker), Some("Al"), "Up from the first wraps");
    let _ = picker.update(MentionMsg::Up);
    assert_eq!(highlighted(&picker), Some("Alan"));
    let rows: Vec<_> = picker
        .rows()
        .map(|(candidate, lit)| (candidate.name.as_ref(), lit))
        .collect();
    assert_eq!(rows, [("Alice", false), ("Alan", true), ("Al", false)]);
}

#[test]
fn new_results_put_the_highlight_back_on_the_first() {
    let mut picker = picker(&two());
    let _ = picker.update(MentionMsg::Down);
    picker.show(&two());
    assert_eq!(
        highlighted(&picker),
        Some("Alan"),
        "the same results keep it"
    );
    picker.show(&list(&[
        ("@al:example.org", "Al"),
        ("@alan:example.org", "Alan"),
    ]));
    assert_eq!(highlighted(&picker), Some("Al"));
}

#[test]
fn enter_picks_the_highlighted_member_and_a_row_picks_its_own() {
    let mut picker = picker(&two());
    let _ = picker.update(MentionMsg::Down);
    assert_eq!(
        picker.update(MentionMsg::PickHighlighted),
        Some(pick("@alan:example.org"))
    );
    assert_eq!(
        picker.update(MentionMsg::Pick(member("@alice:example.org"))),
        Some(pick("@alice:example.org"))
    );
}

#[test]
fn escape_closes_the_list_until_the_next_at() {
    let mut picker = picker(&two());
    assert_eq!(picker.update(MentionMsg::Dismiss), None);
    assert!(!picker.is_open());
    assert!(picker.view().is_none());
    assert_eq!(picker.update(MentionMsg::PickHighlighted), None);
    picker.show(&two());
    assert!(!picker.is_open(), "the same @ reopened the list");
    let mut later = two();
    later.query = Some(MentionQuery {
        start: 5,
        end: 8,
        text: Arc::from("al"),
    });
    picker.show(&later);
    assert!(picker.is_open(), "a new @ did not reopen the list");
}

#[test]
fn tab_reaches_each_row_and_enter_or_space_picks_it() {
    let picker = picker(&two());
    for (tabs, key, user) in [
        (1, Key::Enter, "@alice:example.org"),
        (2, Key::Space, "@alan:example.org"),
    ] {
        let mut keys = Keyboard::new();
        for _ in 0..tabs {
            let _ = keys.press(picker.view().expect("open"), Key::Tab);
        }
        assert_eq!(
            keys.press(picker.view().expect("open"), key),
            vec![MentionMsg::Pick(member(user))],
            "Tab x{tabs} then {key:?}"
        );
    }
}

#[test]
fn clicking_a_row_picks_it() {
    let picker = picker(&two());
    let mut ui = iced_test::simulator(picker.view().expect("open"));
    assert!(ui.click("Alan").is_ok());
    assert_eq!(
        ui.into_messages().collect::<Vec<_>>(),
        vec![MentionMsg::Pick(member("@alan:example.org"))]
    );
}

#[test]
fn a_pick_closes_the_list_and_is_handed_to_the_composer_once() {
    let mut picker = picker(&two());
    let taken = MentionPick {
        start: 0,
        end: 3,
        text: "Alice ".to_owned(),
    };
    picker.picked(taken.clone());
    assert!(!picker.is_open());
    assert_eq!(picker.take_pick(), Some(taken));
    assert_eq!(picker.take_pick(), None);
}

#[test]
fn binding_another_draft_drops_the_old_list() {
    let mut picker = picker(&two());
    picker.bind(Some(draft()));
    assert!(picker.is_open(), "binding the same draft kept the list");
    picker.bind(Some(DraftId::Composer(RoomId::new("!other:example.org"))));
    assert!(!picker.is_open());
    assert_eq!(
        picker.composer(),
        Some(&DraftId::Composer(RoomId::new("!other:example.org")))
    );
}

#[test]
fn an_initial_skips_the_at_and_is_upper_case() {
    assert_eq!(initial("alice"), "A");
    assert_eq!(initial("@bob:example.org"), "B");
    assert_eq!(initial("élise"), "É");
    assert_eq!(initial(""), "");
}

#[test]
fn a_member_keeps_their_colour_and_members_differ() {
    assert_eq!(
        avatar_color("@alice:example.org"),
        avatar_color("@alice:example.org")
    );
    let colours: std::collections::HashSet<String> = ["@a:x", "@b:x", "@c:x", "@d:x", "@e:x"]
        .iter()
        .map(|id| format!("{:?}", avatar_color(id)))
        .collect();
    assert!(colours.len() > 1, "every member got the same colour");
}

/// The shell over the real core: typing `@al` in General's composer lists its members, and a
/// pick puts the name in the core's draft.
#[test]
fn the_shell_shows_the_cores_list_and_hands_it_the_pick() {
    let members = vec![
        RoomMember {
            power_level: 0,
            user_id: "@alan:example.org".to_owned(),
            display_name: Some("Alan".to_owned()),
            avatar: None,
        },
        RoomMember {
            power_level: 0,
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        },
    ];
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_members(GENERAL, members);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);

    let id = shell.core().composer_draft_id(GENERAL, None);
    shell
        .core()
        .edit_draft(&id, DraftEdit::ReplaceAll("hi @al".to_owned()))
        .expect("the draft takes the text");
    let task = shell.mention_caret(id.clone(), 6);
    run(&mut shell, task);

    assert!(shows(&shell, "Alan"), "the list does not offer Alan");
    assert!(!shows(&shell, "Bob"), "the list offers Bob for @al");

    send(&mut shell, Message::Mention(MentionMsg::PickHighlighted));

    assert_eq!(shell.core().draft(&id).text.as_ref(), "hi Alan ");
    assert!(!shows(&shell, "@alan:example.org"), "the list stayed open");
}

#[test]
fn a_caret_before_anyone_signs_in_does_nothing() {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    let id = shell.core().composer_draft_id(GENERAL, None);
    let task = shell.mention_caret(id, 0);
    run(&mut shell, task);
    assert!(!shows(&shell, "@alan:example.org"));
}

#[test]
fn the_highlighted_row_is_lit_and_the_rest_plain() {
    use iced::widget::button::Status;
    let theme = photon_iced::look::theme();
    let lit = photon_iced::look::selected_row(&theme, Status::Active);
    let plain = photon_iced::look::plain_row(&theme, Status::Active);
    assert_ne!(lit, plain);
    assert_eq!(row_style(true)(&theme, Status::Active), lit);
    assert_eq!(row_style(false)(&theme, Status::Active), plain);
}

#[test]
fn a_disc_is_round_and_in_the_members_colour() {
    let style = disc_style("@alice:example.org");
    assert_eq!(
        style.background,
        Some(iced::Background::Color(avatar_color("@alice:example.org")))
    );
    assert_eq!(style.border.radius, iced::border::Radius::from(DISC / 2.0));
}

#[test]
fn the_whole_room_has_a_row_with_its_hint_and_no_disc() {
    let mut vm = two();
    vm.results = vec![
        MentionCandidate {
            target: MentionTarget::Room,
            name: Arc::from(ROOM_MENTION),
            avatar: None,
        },
        candidate("@alice:example.org", "Alice"),
    ]
    .into();
    let mut picker = picker(&vm);
    {
        let mut ui = iced_test::simulator(picker.view().expect("open"));
        assert!(ui.find(ROOM_MENTION).is_ok(), "no @room row");
        assert!(ui.find(photon_iced::mentions::ROOM_HINT).is_ok(), "no hint");
        assert!(ui.find("R").is_err(), "the room row drew a disc");
    }
    let mut ui = iced_test::simulator(picker.view().expect("open"));
    assert!(ui.click(ROOM_MENTION).is_ok());
    assert_eq!(
        ui.into_messages().collect::<Vec<_>>(),
        vec![MentionMsg::Pick(MentionTarget::Room)]
    );
    assert_eq!(
        picker.update(MentionMsg::PickHighlighted),
        Some((draft(), MentionTarget::Room))
    );
}

/// A signed-in shell with General open and `@al` typed in its composer, which offers Alan and
/// Alma, and a keyboard whose focus is in the field.
fn typing_al() -> (Shell<FakeCore>, Keyboard, DraftId) {
    let members = [("@alan:example.org", "Alan"), ("@alma:example.org", "Alma")]
        .map(|(user, name)| RoomMember {
            power_level: 0,
            user_id: user.to_owned(),
            display_name: Some(name.to_owned()),
            avatar: None,
        })
        .to_vec();
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_members(GENERAL, members);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    type_text(&mut shell, "@al");
    assert!(shows(&shell, "@alan:example.org"), "the list is not open");
    let mut keys = Keyboard::new();
    keys.focus(shell.view(), FIELD_ID);
    let id = shell.core().composer_draft_id(GENERAL, None);
    (shell, keys, id)
}

fn type_text(shell: &mut Shell<FakeCore>, text: &str) {
    for c in text.chars() {
        let edit = Action::Edit(Edit::Insert(c));
        send(shell, Message::Composer(ComposerMsg::Edit(edit)));
    }
}

/// Press `key` in the window and run what it starts.
fn press(shell: &mut Shell<FakeCore>, keys: &mut Keyboard, key: Key) {
    for message in keys.press(shell.view(), key) {
        send(shell, message);
    }
}

fn text(shell: &Shell<FakeCore>, id: &DraftId) -> String {
    shell.core().draft(id).text.to_string()
}

#[test]
fn tab_or_enter_in_the_field_accepts_the_highlighted_name() {
    for key in [Key::Tab, Key::Enter] {
        let (mut shell, mut keys, id) = typing_al();
        press(&mut shell, &mut keys, key);
        assert_eq!(text(&shell, &id), "Alan ", "{key:?} did not accept");
        assert!(!shows(&shell, "@alan:example.org"), "the list stayed open");
        press(&mut shell, &mut keys, Key::Enter);
        assert_eq!(text(&shell, &id), "", "Enter after {key:?} did not send");
    }
}

#[test]
fn the_arrows_choose_which_name_is_accepted() {
    for (arrow, name) in [(Key::Down, "Alma "), (Key::Up, "Alma ")] {
        let (mut shell, mut keys, id) = typing_al();
        press(&mut shell, &mut keys, arrow);
        press(&mut shell, &mut keys, Key::Tab);
        assert_eq!(text(&shell, &id), name, "after {arrow:?}");
    }
}

#[test]
fn escape_closes_the_list_and_enter_then_sends_what_was_typed() {
    let (mut shell, mut keys, id) = typing_al();
    press(&mut shell, &mut keys, Key::Escape);
    assert!(!shows(&shell, "@alan:example.org"), "the list stayed open");
    assert_eq!(text(&shell, &id), "@al", "Escape changed the text");
    press(&mut shell, &mut keys, Key::Enter);
    assert_eq!(text(&shell, &id), "", "Enter did not send");
}

#[test]
fn a_hash_offers_rooms_and_the_pick_is_sent_as_a_link() {
    let mut direct = room("!bob:example.org", "Design Bob");
    direct.kind = photon_client::RoomKind::Direct;
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room("!design:example.org", "Web design"), Vec::new())
        .with_room(direct, Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);

    let id = shell.core().composer_draft_id(GENERAL, None);
    shell
        .core()
        .edit_draft(&id, DraftEdit::ReplaceAll("ask in #des".to_owned()))
        .expect("the draft takes the text");
    let task = shell.mention_caret(id.clone(), 11);
    run(&mut shell, task);
    assert!(shows(&shell, "#Web design"), "the room is not offered");
    assert!(!shows(&shell, "#Design Bob"), "a direct chat is offered");

    send(&mut shell, Message::Mention(MentionMsg::PickHighlighted));

    assert_eq!(shell.core().draft(&id).text.as_ref(), "ask in #Web design ");
    let out = shell.core().outgoing(&id).and_then(|out| out.message);
    let mentions = out.expect("there is something to send").mentions;
    assert_eq!(
        mentions.iter().map(|m| &m.target).collect::<Vec<_>>(),
        [&MentionTarget::OtherRoom(photon_api::RoomId::new(
            "!design:example.org"
        ))]
    );
}
