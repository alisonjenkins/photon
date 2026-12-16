#![allow(
    unused_imports,
    reason = "each module takes what it needs from the shared set"
)]
use crate::basics::*;
use crate::focus::*;
use crate::older_history::*;
use crate::read_receipts::*;
use crate::shortcuts::*;
use crate::sign_in_form::*;
use crate::sso::*;
use crate::support::*;
use crate::threads::*;
use crate::timeline_rows::*;
use crate::timeline_sending::*;

// ---- the composer -------------------------------------------------------------------------

#[test]
pub fn enter_in_the_composer_sends_clears_the_field_and_shows_the_message() {
    let client = chatty();
    let (mut app, _) = app_with_composer_focused(&client, "  on my way \n");

    tap(&mut app, &[KeyCode::Enter]);

    assert!(run_until(&mut app, |w| {
        w.resource::<OutgoingState>().sent == 1 && w.resource::<TimelineState>().items.len() == 3
    }));
    app.update();
    assert_eq!(bodies(&app), ["hello", "hi", "on my way"]);
    assert_eq!(composer_text(&mut app), "");
    let shown = app.world().resource::<TimelineView>();
    assert_eq!(
        shown.rows.last().map(|row| row.body.as_str()),
        Some("on my way")
    );
}

#[test]
pub fn a_failed_send_keeps_the_text_and_says_why() {
    let client = chatty();
    let (mut app, _) = app_with_composer_focused(&client, "keep me");
    client.fail_next(Operation::SendMessage, "boom");

    tap(&mut app, &[KeyCode::Enter]);

    assert!(run_until(&mut app, |w| w
        .resource::<OutgoingState>()
        .error
        .is_some()));
    assert_eq!(composer_text(&mut app), "keep me");
    assert_eq!(
        composer_notice(app.world().resource::<OutgoingState>()),
        "Sending the message failed. The log has details."
    );
}

#[test]
pub fn a_blank_composer_sends_nothing() {
    let (mut app, _) = app_with_composer_focused(&chatty(), "   ");

    tap(&mut app, &[KeyCode::Enter]);
    for _ in 0..5 {
        app.update();
    }

    let outgoing = app.world().resource::<OutgoingState>();
    assert_eq!((outgoing.sent, outgoing.in_flight), (0, false));
    assert_eq!(compose("  \n "), None);
    assert_eq!(compose(" hi \n").as_deref(), Some("hi"));
}

#[test]
pub fn enter_outside_the_composer_does_not_send() {
    let (mut app, _) = app_with_composer_focused(&chatty(), "not yet");
    tap(&mut app, &[KeyCode::Escape]);

    tap(&mut app, &[KeyCode::Enter]);
    for _ in 0..5 {
        app.update();
    }

    assert_eq!(app.world().resource::<OutgoingState>().sent, 0);
    assert_eq!(composer_text(&mut app), "not yet");
}

#[test]
pub fn shift_enter_does_not_send() {
    let (mut app, _) = app_with_composer_focused(&chatty(), "line one");

    tap(&mut app, &[KeyCode::ShiftLeft, KeyCode::Enter]);
    for _ in 0..5 {
        app.update();
    }

    let outgoing = app.world().resource::<OutgoingState>();
    assert_eq!((outgoing.sent, outgoing.in_flight), (0, false));
}
