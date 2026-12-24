#![allow(
    unused_imports,
    reason = "each module takes what it needs from the shared set"
)]
use crate::basics::*;
use crate::composer::*;
use crate::focus::*;
use crate::older_history::*;
use crate::read_receipts::*;
use crate::shortcuts::*;
use crate::sign_in_form::*;
use crate::support::*;
use crate::threads::*;
use crate::timeline_rows::*;
use crate::timeline_sending::*;

// ---- single sign-on ---------------------------------------------------------------------

#[test]
pub fn single_sign_on_needs_only_the_server_and_signs_in() {
    let mut app = form_app(&fake(), "https://example.org", "", "");

    app.world_mut().write_message(SubmitSso);

    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    assert!(
        app.world()
            .resource::<SessionShown>()
            .vm()
            .user
            .as_ref()
            .is_some_and(|account| account.user_id.as_str() == "@oauth:example.org")
    );
}

#[test]
pub fn ctrl_enter_in_a_sign_in_field_signs_in_with_single_sign_on() {
    let mut app = form_app(&fake(), "https://example.org", "", "");

    tap(&mut app, &[KeyCode::ControlLeft, KeyCode::Enter]);

    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    assert!(
        app.world()
            .resource::<SessionShown>()
            .vm()
            .user
            .as_ref()
            .is_some_and(|account| account.user_id.as_str() == "@oauth:example.org")
    );
    assert_eq!(
        app.world().resource::<SignInFormError>().0,
        None,
        "Ctrl+Enter must not also submit the password form"
    );
}

#[test]
pub fn single_sign_on_without_a_server_is_reported_and_nothing_is_sent() {
    let mut app = form_app(&fake(), " ", USER, PASSWORD);

    app.world_mut().write_message(SubmitSso);
    for _ in 0..5 {
        app.update();
    }

    assert_eq!(
        app.world().resource::<SignInFormError>().0,
        Some(FormError::MissingHomeserver)
    );
    assert!(app.world().resource::<SessionShown>().is_signed_out());
}

#[test]
pub fn the_empty_composer_names_the_room_until_something_is_typed() {
    assert_eq!(placeholder("General", ""), "Message General");
    assert_eq!(placeholder("General", " "), "");
    assert_eq!(placeholder("General", "hi"), "");
    assert_eq!(placeholder("", ""), "");
}

pub fn ask_to_reply(app: &mut App, event_id: &str) {
    app.world_mut().write_message(ReplyRequested {
        event_id: event_id.to_owned(),
    });
    app.update();
}

pub fn draft(app: &App) -> Option<Reply> {
    app.world().resource::<ReplyDraft>().0.clone()
}

#[test]
pub fn replying_names_the_message_moves_to_the_composer_and_sends_a_reply() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");
    let composer = spawn_composer(&mut app, "");
    app.update();

    ask_to_reply(&mut app, "$1");

    assert_eq!(
        draft(&app),
        Some(Reply {
            room_id: "!a:example.org".to_owned(),
            event_id: "$1".to_owned(),
            label: "Replying to alice: hello".to_owned(),
        })
    );
    assert_eq!(
        (stop(&app), focused(&app)),
        (FocusStop::Composer, Some(composer))
    );

    app.world_mut()
        .entity_mut(composer)
        .insert(EditableText::new("hey"));
    tap(&mut app, &[KeyCode::Enter]);
    assert!(run_until(&mut app, |w| w.resource::<OutgoingState>().sent == 1));
    app.update();

    assert_eq!(draft(&app), None);
    assert_eq!(composer_text(&mut app), "");
    let view = app.world().resource::<TimelineView>();
    assert_eq!(
        view.rows.last().and_then(|row| row.quote.as_deref()),
        Some("alice: hello")
    );
}

#[test]
pub fn escape_in_the_composer_drops_the_reply_and_keeps_the_focus() {
    let (mut app, composer) = app_with_composer_focused(&chatty(), "");
    ask_to_reply(&mut app, "$2");
    assert!(draft(&app).is_some());

    tap(&mut app, &[KeyCode::Escape]);

    assert_eq!(draft(&app), None);
    assert_eq!(
        (stop(&app), focused(&app)),
        (FocusStop::Composer, Some(composer))
    );
    tap(&mut app, &[KeyCode::Escape]);
    assert_eq!(stop(&app), FocusStop::RoomList);
}

#[test]
pub fn the_close_button_drops_the_reply_and_a_plain_message_follows() {
    let (mut app, composer) = app_with_composer_focused(&chatty(), "");
    ask_to_reply(&mut app, "$1");
    app.world_mut().write_message(CancelReply);
    app.update();
    assert_eq!(draft(&app), None);

    app.world_mut()
        .entity_mut(composer)
        .insert(EditableText::new("plain"));
    tap(&mut app, &[KeyCode::Enter]);
    assert!(run_until(&mut app, |w| w.resource::<OutgoingState>().sent == 1));
    app.update();

    let view = app.world().resource::<TimelineView>();
    assert_eq!(view.rows.last().map(|row| row.quote.clone()), Some(None));
}

#[test]
pub fn another_room_does_not_show_the_reply() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");
    ask_to_reply(&mut app, "$1");
    assert!(draft(&app).is_some());

    open(&mut app, "!b:example.org");

    // The reply pill follows the open room a frame after the timeline does.
    assert!(run_until(&mut app, |w| w.resource::<ReplyDraft>().0.is_none()));
}

#[test]
pub fn coming_back_to_a_room_shows_its_reply_again() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");
    ask_to_reply(&mut app, "$1");
    open(&mut app, "!b:example.org");

    open(&mut app, "!a:example.org");

    // The reply pill follows the open room a frame after the timeline does.
    assert!(run_until(&mut app, |w| w
        .resource::<ReplyDraft>()
        .0
        .as_ref()
        .is_some_and(|reply| reply.event_id == "$1")));
}

#[test]
pub fn a_rooms_reply_shows_while_the_room_is_still_opening() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");
    ask_to_reply(&mut app, "$1");
    open(&mut app, "!b:example.org");
    // Let the core finish publishing, so the open state set below is not mirrored over.
    for _ in 0..10 {
        app.update();
    }

    // The composer shows the room's draft as soon as it starts opening; its reply comes
    // with it, not a frame after the timeline.
    *app.world_mut()
        .resource_mut::<photon_bevy::client_bridge::RoomOpenState>() =
        photon_bevy::client_bridge::RoomOpenState::Opening {
            room_id: "!a:example.org".to_owned(),
        };
    app.update();

    assert_eq!(draft(&app).map(|reply| reply.event_id), Some("$1".to_owned()));
}

#[test]
pub fn a_reply_to_a_message_not_shown_is_ignored() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");

    ask_to_reply(&mut app, "$missing");

    assert_eq!(draft(&app), None);
}

pub fn ask_to_edit(app: &mut App, event_id: &str) {
    app.world_mut().write_message(EditRequested {
        event_id: event_id.to_owned(),
    });
    app.update();
    app.update();
}

pub fn editing(app: &App) -> Option<Edit> {
    app.world().resource::<EditDraft>().0.clone()
}

#[test]
pub fn editing_fills_the_composer_and_sends_the_new_text_as_an_edit() {
    let (mut app, composer) = app_with_composer_focused(&chatty(), "");
    ask_to_reply(&mut app, "$2");

    ask_to_edit(&mut app, "$1");

    assert_eq!(
        editing(&app),
        Some(Edit {
            room_id: "!a:example.org".to_owned(),
            event_id: "$1".to_owned(),
            label: "Editing: hello".to_owned(),
        })
    );
    assert_eq!(draft(&app), None);
    assert_eq!(composer_text(&mut app), "hello");
    assert_eq!(
        (stop(&app), focused(&app)),
        (FocusStop::Composer, Some(composer))
    );

    app.world_mut()
        .entity_mut(composer)
        .insert(EditableText::new("hello there"));
    tap(&mut app, &[KeyCode::Enter]);
    assert!(run_until(&mut app, |w| w
        .resource::<TimelineView>()
        .rows
        .first()
        .is_some_and(|row| row.edited)));

    let view = app.world().resource::<TimelineView>();
    assert_eq!(view.rows[0].body, "hello there");
    assert_eq!(timeline::note(&view.rows[0]).as_deref(), Some("(edited)"));
    assert_eq!(editing(&app), None);
    assert_eq!(composer_text(&mut app), "");
    assert_eq!(app.world().resource::<OutgoingState>().sent, 0);
}

#[test]
pub fn up_in_the_empty_composer_edits_the_last_own_message() {
    let (mut app, composer) = app_with_composer_focused(&chatty(), "");

    tap(&mut app, &[KeyCode::ArrowUp]);
    app.update();

    // The fake marks every message as sent from this account, so the newest is editable.
    assert_eq!(
        editing(&app).map(|edit| edit.event_id),
        Some("$2".to_owned())
    );
    assert_eq!(composer_text(&mut app), "hi");

    // Up again while editing moves in the text instead of starting over.
    app.world_mut().write_message(CancelEdit);
    app.update();
    app.world_mut()
        .entity_mut(composer)
        .insert(EditableText::new("draft"));
    tap(&mut app, &[KeyCode::ArrowUp]);
    app.update();
    assert_eq!(editing(&app), None, "only an empty composer");
    tap(&mut app, &[KeyCode::ShiftLeft, KeyCode::ArrowUp]);
    app.update();
    assert_eq!(editing(&app), None);
}

#[test]
pub fn escape_or_the_close_button_drops_the_edit_and_empties_the_composer() {
    let (mut app, composer) = app_with_composer_focused(&chatty(), "");
    ask_to_edit(&mut app, "$1");
    assert!(editing(&app).is_some());

    tap(&mut app, &[KeyCode::Escape]);

    assert_eq!(editing(&app), None);
    assert_eq!(composer_text(&mut app), "");
    assert_eq!(
        (stop(&app), focused(&app)),
        (FocusStop::Composer, Some(composer))
    );

    ask_to_edit(&mut app, "$1");
    app.world_mut().write_message(CancelEdit);
    app.update();
    assert_eq!(editing(&app), None);
    assert_eq!(composer_text(&mut app), "");
}

#[test]
pub fn only_own_sent_text_can_be_edited() {
    let mut theirs = message("9", "bob", "hi");
    if let ItemBody::Event(event) = &mut theirs.body {
        event.send_state = None;
    }
    let mut echo = message("10", "alice", "on its way");
    if let ItemBody::Event(event) = &mut echo.body {
        event.event_ref = EventRef::LocalEcho {
            transaction_id: "t1".to_owned(),
        };
    }
    let rows = timeline::rows(&[message("8", "alice", "mine"), theirs, echo]);
    assert_eq!(
        rows.iter().map(|row| row.editable).collect::<Vec<_>>(),
        vec![true, false, false]
    );
}

pub fn ask_to_delete(app: &mut App, event_id: &str) {
    app.world_mut().write_message(DeleteRequested {
        event_id: event_id.to_owned(),
    });
    app.update();
    app.update();
}

pub fn pending_delete(app: &App) -> Option<Delete> {
    app.world().resource::<PendingDelete>().0.clone()
}

pub fn first_body(app: &App) -> String {
    app.world().resource::<TimelineView>().rows[0].body.clone()
}

#[test]
pub fn deleting_asks_first_and_enter_deletes_the_message() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");

    ask_to_delete(&mut app, "$1");

    assert_eq!(
        pending_delete(&app),
        Some(Delete {
            room_id: "!a:example.org".to_owned(),
            event_id: "$1".to_owned(),
            preview: "hello".to_owned(),
        })
    );
    assert!(app.world().resource::<OpenPanels>().delete_confirm);
    assert_eq!(stop(&app), FocusStop::DeleteConfirm);
    assert_eq!(first_body(&app), "hello");

    tap(&mut app, &[KeyCode::Enter]);

    assert!(run_until(&mut app, |w| w.resource::<TimelineView>().rows
        [0]
    .body
        == "A message from alice was deleted"));
    assert_eq!(pending_delete(&app), None);
    assert!(!app.world().resource::<OpenPanels>().delete_confirm);
    assert_eq!(stop(&app), FocusStop::Timeline);
    assert!(!app.world().resource::<TimelineView>().rows[0].deletable);
}

#[test]
pub fn escape_or_cancel_keeps_the_message() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");
    ask_to_delete(&mut app, "$1");

    tap(&mut app, &[KeyCode::Escape]);

    assert_eq!(pending_delete(&app), None);
    assert!(!app.world().resource::<OpenPanels>().delete_confirm);
    assert_eq!(stop(&app), FocusStop::Timeline);

    ask_to_delete(&mut app, "$1");
    app.world_mut().write_message(CancelDelete);
    app.update();
    assert_eq!(pending_delete(&app), None);

    for _ in 0..10 {
        app.update();
    }
    assert_eq!(first_body(&app), "hello");
}

#[test]
pub fn moving_to_another_room_closes_the_delete_card() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");
    ask_to_delete(&mut app, "$1");

    open(&mut app, "!b:example.org");

    assert_eq!(pending_delete(&app), None);
    assert!(!app.world().resource::<OpenPanels>().delete_confirm);
}

#[test]
pub fn someone_elses_message_opens_no_delete_card() {
    let mut theirs = message("2", "bob", "hi");
    if let ItemBody::Event(event) = &mut theirs.body {
        event.send_state = None;
    }
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(room("!a:example.org", "General", 0), vec![theirs]);
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");

    ask_to_delete(&mut app, "$2");

    assert_eq!(pending_delete(&app), None);
    assert_ne!(stop(&app), FocusStop::DeleteConfirm);
}

#[test]
pub fn a_moderator_can_open_the_delete_card_on_someone_elses_message() {
    let mut theirs = message("2", "bob", "hi");
    if let ItemBody::Event(event) = &mut theirs.body {
        event.send_state = None;
    }
    let mut moderated = room("!a:example.org", "General", 0);
    moderated.powers.redact_others = true;
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(moderated, vec![theirs]);
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");

    ask_to_delete(&mut app, "$2");

    assert_eq!(
        pending_delete(&app).map(|delete| delete.event_id),
        Some("$2".to_owned())
    );
}

#[test]
pub fn only_own_sent_messages_that_are_not_deleted_can_be_deleted() {
    let mut theirs = message("9", "bob", "hi");
    if let ItemBody::Event(event) = &mut theirs.body {
        event.send_state = None;
    }
    let mut echo = message("10", "alice", "on its way");
    if let ItemBody::Event(event) = &mut echo.body {
        event.event_ref = EventRef::LocalEcho {
            transaction_id: "t1".to_owned(),
        };
    }
    let mut gone = message("11", "alice", "x");
    if let ItemBody::Event(event) = &mut gone.body {
        event.content = ItemContent::Unsupported {
            event_type: "redacted".to_owned(),
        };
    }
    let mut picture = message("12", "alice", "x");
    if let ItemBody::Event(event) = &mut picture.body {
        event.content = ItemContent::File {
            name: "notes.pdf".to_owned(),
            caption: None,
            size: None,
            media: Media::plain("mxc://example.org/file"),
        };
    }
    let rows = timeline::rows(&[message("8", "alice", "mine"), theirs, echo, gone, picture]);
    assert_eq!(
        rows.iter().map(|row| row.deletable).collect::<Vec<_>>(),
        vec![true, false, false, false, true]
    );
}

#[test]
pub fn rows_carry_pictures_and_files_but_not_what_cannot_be_read() {
    let mut picture = message("1", "alice", "x");
    let mut file = message("2", "alice", "x");
    let mut hidden = message("3", "alice", "x");
    for (item, content) in [
        (
            &mut picture,
            ItemContent::Image {
                body: "sunset.png".to_owned(),
                media: Media::plain("mxc://example.org/picture"),
                width: Some(800),
                height: Some(600),
                moves: false,
            },
        ),
        (
            &mut file,
            ItemContent::File {
                name: "notes.pdf".to_owned(),
                caption: None,
                size: Some(2_400_000),
                media: Media::plain("mxc://example.org/file"),
            },
        ),
        (
            &mut hidden,
            ItemContent::Image {
                body: "x".to_owned(),
                media: Media::plain("mxc://example.org/hidden"),
                width: None,
                height: None,
                moves: false,
            },
        ),
    ] {
        if let ItemBody::Event(event) = &mut item.body {
            event.content = content;
        }
    }
    if let ItemBody::Event(event) = &mut hidden.body {
        event.decryption = Decryption::UnableToDecrypt {
            reason: photon_client::UtdReason::MissingKey,
        };
    }

    let attachments: Vec<_> = timeline::rows(&[picture, file, hidden])
        .into_iter()
        .map(|row| row.attachment)
        .collect();

    assert_eq!(
        attachments,
        [
            Some(timeline::Attachment::Image {
                name: "sunset.png".to_owned(),
                media: Media::plain("mxc://example.org/picture"),
                width: Some(800),
                height: Some(600),
            }),
            Some(timeline::Attachment::File {
                name: "notes.pdf".to_owned(),
                size: Some(2_400_000),
                media: Media::plain("mxc://example.org/file"),
            }),
            None,
        ]
    );
}

#[test]
pub fn pictures_keep_their_shape_inside_the_box_and_never_grow() {
    assert_eq!(
        timeline::image_box(Some(960), Some(360)),
        Vec2::new(480.0, 180.0)
    );
    assert_eq!(
        timeline::image_box(Some(100), Some(720)),
        Vec2::new(50.0, 360.0)
    );
    assert_eq!(
        timeline::image_box(Some(64), Some(48)),
        Vec2::new(64.0, 48.0)
    );
    assert_eq!(timeline::image_box(None, Some(48)), timeline::IMAGE_MAX);
    assert_eq!(timeline::image_box(Some(0), Some(48)), timeline::IMAGE_MAX);
}

#[test]
pub fn file_sizes_read_the_way_file_managers_show_them() {
    let sizes: Vec<_> = [
        999,
        1_000,
        2_400_000,
        15_000_000,
        999_999,
        3_000_000_000_000_000,
    ]
    .into_iter()
    .map(timeline::format_size)
    .collect();
    assert_eq!(
        sizes,
        ["999 B", "1.0 KB", "2.4 MB", "15 MB", "1.0 MB", "3000 TB"]
    );
}

pub fn with_search_field(app: &mut App) -> Entity {
    app.world_mut()
        .spawn((EditableText::new(""), EmojiSearchField))
        .id()
}

pub fn ask_for_picker(app: &mut App, event_id: &str) {
    app.world_mut().write_message(OpenEmojiPickerRequested {
        event_id: event_id.to_owned(),
    });
    app.update();
    app.update();
}

pub fn search_for(app: &mut App, field: Entity, text: &str) {
    app.world_mut()
        .entity_mut(field)
        .insert(EditableText::new(text));
    app.update();
}

pub fn first_reactions(w: &World) -> Vec<Reaction> {
    match &w.resource::<TimelineState>().items[0].body {
        ItemBody::Event(event) => event.reactions.clone(),
        _ => Vec::new(),
    }
}

#[test]
pub fn the_picker_searches_every_emoji_and_enter_reacts_with_the_highlighted_one() {
    let mut app = signed_in_app(&chatty());
    let field = with_search_field(&mut app);
    open(&mut app, "!a:example.org");

    ask_for_picker(&mut app, "$1");

    assert!(app.world().resource::<OpenPanels>().emoji_picker);
    assert_eq!(stop(&app), FocusStop::EmojiPicker);
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(field));
    assert!(app.world().resource::<EmojiPicker>().results.len() > 1500);

    search_for(&mut app, field, "rocket");
    let picker = app.world().resource::<EmojiPicker>();
    assert_eq!(picker.highlighted().map(|cell| cell.glyph), Some("🚀"));
    assert_eq!(picker.selected, 0);

    tap(&mut app, &[KeyCode::Enter]);

    assert!(!app.world().resource::<OpenPanels>().emoji_picker);
    assert_eq!(stop(&app), FocusStop::Timeline);
    assert!(run_until(&mut app, |w| !first_reactions(w).is_empty()));
    assert_eq!(
        first_reactions(app.world()),
        [Reaction {
            key: "🚀".to_owned(),
            count: 1,
            mine: true,
            others: Vec::new(),
        }]
    );
}

#[test]
pub fn the_arrows_move_the_picker_highlight_and_a_pick_reacts_with_that_one() {
    let mut app = signed_in_app(&chatty());
    with_search_field(&mut app);
    open(&mut app, "!a:example.org");
    ask_for_picker(&mut app, "$2");

    tap(&mut app, &[KeyCode::ArrowDown]);
    tap(&mut app, &[KeyCode::ArrowRight]);
    let picker = app.world().resource::<EmojiPicker>();
    let wanted = picker.results[11].glyph.to_owned();
    assert_eq!(picker.selected, 11);

    tap(&mut app, &[KeyCode::ArrowUp]);
    assert_eq!(app.world().resource::<EmojiPicker>().selected, 1);
    tap(&mut app, &[KeyCode::ArrowUp]);
    assert_eq!(app.world().resource::<EmojiPicker>().selected, 0);

    app.world_mut().write_message(PickEmoji(11));
    app.update();

    assert!(!app.world().resource::<OpenPanels>().emoji_picker);
    let reacted = |w: &World| match &w.resource::<TimelineState>().items[1].body {
        ItemBody::Event(event) => event.reactions.iter().any(|r| r.key == wanted),
        _ => false,
    };
    assert!(run_until(&mut app, reacted));
}

#[test]
pub fn escape_closes_the_picker_without_reacting() {
    let mut app = signed_in_app(&chatty());
    let field = with_search_field(&mut app);
    open(&mut app, "!a:example.org");
    ask_for_picker(&mut app, "$1");
    search_for(&mut app, field, "heart");

    tap(&mut app, &[KeyCode::Escape]);

    assert!(!app.world().resource::<OpenPanels>().emoji_picker);
    assert_eq!(stop(&app), FocusStop::Timeline);
    assert!(app.world().resource::<EmojiPicker>().target.is_none());
    for _ in 0..10 {
        app.update();
    }
    assert!(first_reactions(app.world()).is_empty());

    ask_for_picker(&mut app, "$1");
    assert_eq!(app.world().resource::<EmojiPicker>().query, "");
    assert!(app.world().resource::<EmojiPicker>().results.len() > 1500);
}

#[test]
pub fn a_category_tab_clears_the_search_and_scrolls_to_that_category() {
    let mut app = signed_in_app(&chatty());
    let field = with_search_field(&mut app);
    open(&mut app, "!a:example.org");
    ask_for_picker(&mut app, "$1");
    search_for(&mut app, field, "heart");

    let food = Section::Food;
    app.world_mut().write_message(JumpToSection(food));
    app.update();

    let picker = app.world().resource::<EmojiPicker>();
    assert_eq!(picker.query, "");
    assert_eq!(picker.current_section(), Some(food));
    assert_eq!(
        picker.highlighted().map(|cell| cell.category),
        Some(Section::Food)
    );
    app.update();
    assert_eq!(
        app.world().resource::<EmojiPicker>().current_section(),
        Some(food)
    );

    tap(&mut app, &[KeyCode::Tab]);
    assert_eq!(
        app.world().resource::<EmojiPicker>().current_section(),
        Some(Section::Travel)
    );
}

#[test]
pub fn a_picked_emoji_comes_first_next_time() {
    let mut app = signed_in_app(&chatty());
    let field = with_search_field(&mut app);
    open(&mut app, "!a:example.org");
    ask_for_picker(&mut app, "$1");
    search_for(&mut app, field, "rocket");
    tap(&mut app, &[KeyCode::Enter]);

    ask_for_picker(&mut app, "$2");

    let picker = app.world().resource::<EmojiPicker>();
    assert_eq!(picker.current_section(), Some(Section::Recent));
    assert_eq!(picker.highlighted().map(|cell| cell.glyph), Some("🚀"));
}

#[test]
pub fn moving_to_another_room_closes_the_picker() {
    let mut app = signed_in_app(&chatty());
    with_search_field(&mut app);
    open(&mut app, "!a:example.org");
    ask_for_picker(&mut app, "$1");

    open(&mut app, "!b:example.org");

    assert!(!app.world().resource::<OpenPanels>().emoji_picker);
    assert!(app.world().resource::<EmojiPicker>().target.is_none());
}

#[test]
pub fn the_picker_does_not_open_over_the_delete_card() {
    let mut app = signed_in_app(&chatty());
    with_search_field(&mut app);
    open(&mut app, "!a:example.org");
    ask_to_delete(&mut app, "$1");

    ask_for_picker(&mut app, "$1");

    assert!(!app.world().resource::<OpenPanels>().emoji_picker);
    assert_eq!(stop(&app), FocusStop::DeleteConfirm);
}
