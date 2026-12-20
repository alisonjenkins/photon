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
use crate::timeline_rows::*;
use crate::timeline_sending::*;

// ---- threads ---------------------------------------------------------------------------

pub fn reply(id: &str, from: &str, body: &str, root: &str) -> TimelineItem {
    let mut item = message(id, from, body);
    if let ItemBody::Event(event) = &mut item.body {
        event.thread_root = Some(root.to_owned());
    }
    item
}

pub fn threaded() -> FakeClient {
    let mut root = message("1", "alice", "plans?");
    if let ItemBody::Event(event) = &mut root.body {
        event.thread_replies = 1;
    }
    FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(
            room("!a:example.org", "General", 0),
            vec![
                root,
                message("2", "bob", "lunch"),
                reply("3", "carol", "friday", "$1"),
            ],
        )
        .with_room(
            room("!b:example.org", "Releases", 0),
            vec![message("4", "dave", "shipped")],
        )
}

pub fn open_thread(app: &mut App, room_id: &str, root: &str) {
    app.world_mut().write_message(OpenThreadRequested {
        room_id: room_id.to_owned(),
        root: root.to_owned(),
    });
    assert!(run_until(app, |w| !w
        .resource::<ThreadState>()
        .items
        .is_empty()));
}

pub fn thread_bodies(app: &App) -> Vec<String> {
    app.world()
        .resource::<ThreadState>()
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

pub fn root_replies(app: &App) -> u32 {
    app.world()
        .resource::<TimelineState>()
        .items
        .iter()
        .find_map(|item| match &item.body {
            ItemBody::Event(event)
                if event.event_ref
                    == (EventRef::Remote {
                        event_id: "$1".into(),
                    }) =>
            {
                Some(event.thread_replies)
            }
            _ => None,
        })
        .expect("the root is in the timeline")
}

#[test]
pub fn opening_a_thread_shows_its_root_then_its_replies() {
    let mut app = signed_in_app(&threaded());
    open(&mut app, "!a:example.org");

    open_thread(&mut app, "!a:example.org", "$1");

    assert_eq!(thread_bodies(&app), ["plans?", "friday"]);
    assert_eq!(
        app.world().resource::<ThreadState>().open,
        Some(ThreadRef {
            room_id: "!a:example.org".to_owned(),
            root: "$1".to_owned(),
        })
    );
}

#[test]
pub fn a_thread_reply_joins_the_thread_and_counts_on_the_root() {
    let mut app = signed_in_app(&threaded());
    open(&mut app, "!a:example.org");
    open_thread(&mut app, "!a:example.org", "$1");

    app.world_mut().write_message(SendMessageRequested {
        room_id: "!a:example.org".to_owned(),
        body: "works for me".to_owned(),
        thread_root: Some("$1".to_owned()),
        in_reply_to: None,
        mentions: Vec::new(),
    });

    assert!(run_until(&mut app, |w| w
        .resource::<ThreadState>()
        .items
        .len()
        == 3));
    assert_eq!(thread_bodies(&app), ["plans?", "friday", "works for me"]);
    assert!(run_until(&mut app, |w| w.resource::<OutgoingState>().sent == 1));
    assert!(run_until(&mut app, |w| {
        w.resource::<TimelineState>()
            .items
            .iter()
            .any(|item| matches!(&item.body, ItemBody::Event(event) if event.thread_replies == 2))
    }));
    assert_eq!(root_replies(&app), 2);
}

#[test]
pub fn closing_the_thread_returns_to_the_room() {
    let mut app = signed_in_app(&threaded());
    open(&mut app, "!a:example.org");
    open_thread(&mut app, "!a:example.org", "$1");

    app.world_mut().write_message(CloseThreadRequested);
    app.update();

    let thread = app.world().resource::<ThreadState>();
    assert_eq!(thread.open, None);
    assert!(thread.items.is_empty());
}

#[test]
pub fn opening_another_room_closes_the_thread() {
    let mut app = signed_in_app(&threaded());
    open(&mut app, "!a:example.org");
    open_thread(&mut app, "!a:example.org", "$1");

    open(&mut app, "!b:example.org");

    let thread = app.world().resource::<ThreadState>();
    assert_eq!(thread.open, None);
    assert!(thread.items.is_empty());
}

#[test]
pub fn a_thread_the_client_refuses_to_open_is_shown_as_text() {
    let client = threaded();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");
    client.fail_next(Operation::OpenTimeline, "secret-internal-detail");

    app.world_mut().write_message(OpenThreadRequested {
        room_id: "!a:example.org".to_owned(),
        root: "$1".to_owned(),
    });

    assert!(run_until(&mut app, |w| w
        .resource::<ThreadState>()
        .error
        .is_some()));
    assert_eq!(
        app.world()
            .resource::<ThreadState>()
            .error
            .as_ref()
            .map(ToString::to_string)
            .as_deref(),
        Some("Opening the thread failed. The log has details.")
    );
}

#[test]
pub fn a_thread_root_offers_its_replies_and_the_replies_stay_in_the_thread() {
    let mut app = signed_in_app(&threaded());
    open(&mut app, "!a:example.org");
    app.update();

    let view = app.world().resource::<TimelineView>();
    let shown: Vec<_> = view.rows.iter().map(|row| row.body.as_str()).collect();
    assert_eq!(shown, ["plans?", "lunch"]);
    assert_eq!(
        view.rows[0].thread,
        Some(timeline::ThreadLink {
            root: "$1".to_owned(),
            label: "1 reply".to_owned(),
        })
    );
    assert_eq!(view.rows[1].thread, None);
    assert!(!view.in_thread);
}

#[test]
pub fn reply_counts_read_as_words() {
    assert_eq!(timeline::replies_label(1), "1 reply");
    assert_eq!(timeline::replies_label(2), "2 replies");
}

#[test]
pub fn an_open_thread_fills_the_panel_until_it_is_closed() {
    let mut app = signed_in_app(&threaded());
    open(&mut app, "!a:example.org");
    open_thread(&mut app, "!a:example.org", "$1");
    app.update();

    let view = app.world().resource::<TimelineView>();
    assert!(view.in_thread);
    assert_eq!(timeline::heading(view), "Thread");
    assert_eq!(view.title, "General", "the room stays named for its avatar");
    let shown: Vec<_> = view.rows.iter().map(|row| row.body.as_str()).collect();
    assert_eq!(shown, ["plans?", "friday"]);
    assert!(
        view.rows.iter().all(|row| row.thread.is_none()),
        "inside the thread the root offers nothing more"
    );

    app.world_mut().write_message(CloseThreadRequested);
    app.update();
    app.update();

    let view = app.world().resource::<TimelineView>();
    assert!(!view.in_thread);
    assert_eq!(timeline::heading(view), "General");
}

#[test]
pub fn a_thread_that_failed_to_open_says_so_in_the_panel() {
    let client = threaded();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");
    client.fail_next(Operation::OpenTimeline, "secret-internal-detail");
    app.world_mut().write_message(OpenThreadRequested {
        room_id: "!a:example.org".to_owned(),
        root: "$1".to_owned(),
    });
    assert!(run_until(&mut app, |w| w
        .resource::<ThreadState>()
        .error
        .is_some()));
    app.update();

    let view = app.world().resource::<TimelineView>();
    assert!(view.in_thread);
    assert!(view.rows.is_empty());
    assert_eq!(
        view.notice.as_deref(),
        Some("Opening the thread failed. The log has details.")
    );
}

#[test]
pub fn enter_in_the_composer_replies_in_the_open_thread() {
    let client = threaded();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");
    open_thread(&mut app, "!a:example.org", "$1");
    spawn_composer(&mut app, "count me in");
    tap(&mut app, &[KeyCode::Tab]);
    tap(&mut app, &[KeyCode::Tab]);
    assert_eq!(stop(&app), FocusStop::Composer);

    tap(&mut app, &[KeyCode::Enter]);

    // The core counts the send before the thread's echo diff is polled.
    assert!(run_until(&mut app, |w| {
        w.resource::<OutgoingState>().sent == 1 && w.resource::<ThreadState>().items.len() == 3
    }));
    assert_eq!(thread_bodies(&app), ["plans?", "friday", "count me in"]);
    assert_eq!(
        bodies(&app),
        ["plans?", "lunch"],
        "the reply stays out of the room"
    );
}

pub fn has_picture(items: &[TimelineItem], name: &str) -> bool {
    items.iter().any(|item| {
        matches!(&item.body, ItemBody::Event(event)
            if matches!(&event.content, ItemContent::Image { body, .. } if body == name))
    })
}

#[test]
pub fn a_picture_sent_from_the_composer_in_a_thread_goes_to_the_thread() {
    let client = threaded();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");
    open_thread(&mut app, "!a:example.org", "$1");
    spawn_composer(&mut app, "");
    let image =
        photon_bevy::ui::paste::from_file("shot.png", vec![1, 2, 3], 1024).expect("small enough");
    {
        use photon_api::drafts::DraftsApi;
        let core = app
            .world()
            .resource::<photon_bevy::client_bridge::ClientHandle>()
            .core();
        let draft = core.composer_draft_id("!a:example.org", Some("$1"));
        let _ = core.attach(&draft, image);
    }

    app.world_mut()
        .write_message(photon_bevy::ui::composer::SubmitComposer);

    assert!(run_until(&mut app, |w| w
        .resource::<OutgoingState>()
        .files_sent
        == 1));
    assert!(run_until(&mut app, |w| has_picture(
        &w.resource::<ThreadState>().items,
        "shot.png"
    )));
    assert!(
        !has_picture(&app.world().resource::<TimelineState>().items, "shot.png"),
        "the picture stays out of the room"
    );
}

#[test]
pub fn the_empty_composer_in_a_thread_offers_a_reply() {
    assert_eq!(
        photon_bevy::ui::composer::thread_placeholder(""),
        "Reply in thread"
    );
    assert_eq!(photon_bevy::ui::composer::thread_placeholder("hi"), "");
}
