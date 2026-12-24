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
use crate::sso::*;
use crate::support::*;
use crate::threads::*;
use crate::timeline_rows::*;

// ---- the open room's timeline and sending -------------------------------------------------

pub fn message(id: &str, from: &str, body: &str) -> TimelineItem {
    TimelineItem {
        id: id.to_owned(),
        body: ItemBody::Event(Box::new(EventItem {
            event_ref: EventRef::Remote {
                event_id: format!("${id}"),
            },
            sender: Sender {
                avatar: None,
                user_id: format!("@{from}:example.org"),
                display_name: Some(from.to_owned()),
            },
            timestamp_ms: 1_700_000_000_000,
            content: ItemContent::Text {
                body: body.to_owned(),
            },
            decryption: Decryption::Plain,
            send_state: Some(SendState::Sent),
            thread_root: None,
            thread_replies: 0,
            in_reply_to: None,
            reactions: Vec::new(),
            edited: false,
            highlighted: false,
            formatted: None,
            readers: Vec::new(),
            mentions: Vec::new(),
        })),
    }
}

pub fn chatty() -> FakeClient {
    FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(
            room("!a:example.org", "General", 0),
            vec![message("1", "alice", "hello"), message("2", "bob", "hi")],
        )
        .with_room(
            room("!b:example.org", "Releases", 0),
            vec![message("3", "carol", "shipped")],
        )
}

pub fn open(app: &mut App, room_id: &str) {
    app.world_mut().write_message(OpenRoomRequested {
        room_id: room_id.to_owned(),
    });
    let wanted = room_id.to_owned();
    // The timeline can show the room a frame before the room counts as open, and what follows
    // the open room (its reply pill, say) waits for that, so wait for both.
    assert!(run_until(app, move |w| {
        let timeline = w.resource::<TimelineState>();
        let open = matches!(
            w.resource::<RoomOpenState>(),
            RoomOpenState::Open(room) if room.room_id == wanted
        );
        open && timeline.room_id.as_deref() == Some(wanted.as_str()) && !timeline.items.is_empty()
    }));
}

pub fn bodies(app: &App) -> Vec<String> {
    app.world()
        .resource::<TimelineState>()
        .items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Event(event) => match &event.content {
                ItemContent::Text { body } => Some(body.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
pub fn opening_a_room_loads_its_timeline() {
    let mut app = signed_in_app(&chatty());

    open(&mut app, "!a:example.org");

    assert_eq!(bodies(&app), ["hello", "hi"]);
}

#[test]
pub fn opening_another_room_replaces_the_timeline() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");

    open(&mut app, "!b:example.org");

    assert_eq!(bodies(&app), ["shipped"]);
}

#[test]
pub fn a_sent_message_reaches_the_client_and_joins_the_timeline() {
    let client = chatty();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");

    app.world_mut().write_message(SendMessageRequested {
        room_id: "!a:example.org".to_owned(),
        body: "on my way".to_owned(),
        thread_root: None,
        in_reply_to: None,
        mentions: Vec::new(),
    });

    assert!(run_until(&mut app, |w| {
        w.resource::<OutgoingState>().sent == 1 && w.resource::<TimelineState>().items.len() == 3
    }));
    assert_eq!(bodies(&app), ["hello", "hi", "on my way"]);
}

#[test]
pub fn a_sent_file_joins_the_timeline_without_counting_as_a_message() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");

    app.world_mut().write_message(SendFileRequested {
        room_id: "!a:example.org".to_owned(),
        thread_root: None,
        filename: "plan.pdf".to_owned(),
        bytes: b"%PDF".to_vec(),
    });

    assert!(run_until(&mut app, |w| {
        w.resource::<TimelineState>().items.len() == 3
    }));
    let outgoing = app.world().resource::<OutgoingState>();
    assert!(!outgoing.in_flight && outgoing.error.is_none());
    assert_eq!(outgoing.sent, 0, "the composer keeps what was typed");
    let last = app
        .world()
        .resource::<TimelineState>()
        .items
        .last()
        .cloned();
    assert!(matches!(
        last.map(|item| item.body),
        Some(ItemBody::Event(event)) if matches!(
            &event.content,
            ItemContent::File { name, size: Some(4), .. } if name == "plan.pdf"
        )
    ));
}

#[test]
pub fn a_toggled_reaction_shows_on_the_message_and_goes_again() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");
    let toggle = |app: &mut App| {
        app.world_mut().write_message(ToggleReactionRequested {
            room_id: "!a:example.org".to_owned(),
            event_id: "$1".to_owned(),
            key: "🎉".to_owned(),
        });
    };
    let reactions = |w: &World| match &w.resource::<TimelineState>().items[0].body {
        ItemBody::Event(event) => event.reactions.clone(),
        _ => Vec::new(),
    };

    toggle(&mut app);
    assert!(run_until(&mut app, |w| !reactions(w).is_empty()));
    assert_eq!(
        reactions(app.world()),
        [Reaction {
            key: "🎉".to_owned(),
            count: 1,
            mine: true,
            others: Vec::new(),
        }]
    );
    app.update();
    let chips: Vec<_> = app.world().resource::<TimelineView>().rows[0]
        .reactions
        .iter()
        .map(|chip| (chip.label.clone(), chip.mine))
        .collect();
    assert_eq!(chips, [("🎉 1".to_owned(), true)]);

    toggle(&mut app);
    assert!(run_until(&mut app, |w| reactions(w).is_empty()));
}

#[test]
pub fn a_reaction_for_a_room_that_is_not_open_is_not_sent() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");

    app.world_mut().write_message(ToggleReactionRequested {
        room_id: "!b:example.org".to_owned(),
        event_id: "$3".to_owned(),
        key: "🎉".to_owned(),
    });
    for _ in 0..30 {
        app.update();
    }

    open(&mut app, "!b:example.org");
    let reactions = match &app.world().resource::<TimelineState>().items[0].body {
        ItemBody::Event(event) => event.reactions.clone(),
        _ => Vec::new(),
    };
    assert_eq!(
        reactions,
        [],
        "the core only reacts in the room it has open"
    );
}

#[test]
pub fn a_sent_reply_joins_the_timeline_quoting_the_message_it_answers() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");

    app.world_mut().write_message(SendMessageRequested {
        room_id: "!a:example.org".to_owned(),
        body: "hey".to_owned(),
        thread_root: None,
        in_reply_to: Some("$1".to_owned()),
        mentions: Vec::new(),
    });

    assert!(run_until(&mut app, |w| {
        w.resource::<OutgoingState>().sent == 1 && w.resource::<TimelineState>().items.len() == 3
    }));
    assert_eq!(bodies(&app), ["hello", "hi", "hey"]);
    let quote = app
        .world()
        .resource::<TimelineState>()
        .items
        .last()
        .and_then(|item| match &item.body {
            ItemBody::Event(event) => event.in_reply_to.clone(),
            _ => None,
        })
        .expect("the reply quotes a message");
    assert_eq!(quote.event_id, "$1");
    assert_eq!(
        quote.quoted.map(|quoted| quoted.content),
        Some(ItemContent::Text {
            body: "hello".to_owned()
        })
    );

    app.update();
    let view = app.world().resource::<TimelineView>();
    let quotes: Vec<_> = view.rows.iter().map(|row| row.quote.as_deref()).collect();
    assert_eq!(quotes, [None, None, Some("alice: hello")]);
    assert_eq!(view.rows[0].event_id.as_deref(), Some("$1"));
}

#[test]
pub fn a_quote_shows_one_short_line_of_the_message_it_answers() {
    assert_eq!(timeline::preview("lunch?", 80), "lunch?");
    assert_eq!(timeline::preview("first line\nsecond", 80), "first line...");
    assert_eq!(timeline::preview("abcdef", 3), "abc...");
    assert_eq!(timeline::preview("ab de", 3), "ab...");
}

#[test]
pub fn a_failed_send_is_shown_as_text_and_counts_as_not_sent() {
    let client = chatty();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");
    client.fail_next(Operation::SendMessage, "secret-internal-detail");

    app.world_mut().write_message(SendMessageRequested {
        room_id: "!a:example.org".to_owned(),
        body: "lost".to_owned(),
        thread_root: None,
        in_reply_to: None,
        mentions: Vec::new(),
    });

    assert!(run_until(&mut app, |w| w
        .resource::<OutgoingState>()
        .error
        .is_some()));
    let outgoing = app.world().resource::<OutgoingState>();
    assert_eq!(outgoing.sent, 0);
    assert!(!outgoing.in_flight);
    assert_eq!(
        outgoing.error.as_ref().map(ToString::to_string).as_deref(),
        Some("Sending the message failed. The log has details.")
    );
    assert_eq!(bodies(&app), ["hello", "hi"]);
}

#[test]
pub fn a_send_with_an_id_that_is_not_one_is_not_sent_and_says_so() {
    let client = chatty();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");

    app.world_mut().write_message(SendMessageRequested {
        room_id: "!a:example.org".to_owned(),
        body: "to nowhere".to_owned(),
        thread_root: None,
        in_reply_to: Some("not-an-event".to_owned()),
        mentions: Vec::new(),
    });

    assert!(run_until(&mut app, |w| w
        .resource::<OutgoingState>()
        .error
        .is_some()));
    let outgoing = app.world().resource::<OutgoingState>();
    assert_eq!((outgoing.sent, outgoing.texts_pending), (0, 0));
    assert_eq!(
        outgoing.error.as_ref().map(ToString::to_string).as_deref(),
        Some("Sending the message failed. The log has details.")
    );
    assert_eq!(bodies(&app), ["hello", "hi"]);
}

#[test]
pub fn a_send_for_a_room_that_is_not_open_is_not_sent_and_says_so() {
    let client = chatty();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");

    app.world_mut().write_message(SendMessageRequested {
        room_id: "!b:example.org".to_owned(),
        body: "to the wrong room".to_owned(),
        thread_root: None,
        in_reply_to: None,
        mentions: Vec::new(),
    });

    assert!(run_until(&mut app, |w| w
        .resource::<OutgoingState>()
        .error
        .is_some()));
    let outgoing = app.world().resource::<OutgoingState>();
    assert_eq!((outgoing.sent, outgoing.texts_pending), (0, 0));
    assert_eq!(bodies(&app), ["hello", "hi"]);
}
