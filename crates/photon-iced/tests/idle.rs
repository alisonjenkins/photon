//! Going idle and coming back (spec 018): the desktop's idle news reaches the core on the
//! shell's next wake, which shows the person as away while they are online.
#![allow(clippy::panic)]

mod support;

use std::sync::{Arc, Mutex, PoisonError};

use elementium_client::OwnPresence;
use photon_iced::shell::Message;
use support::{client, send, shell};

#[test]
fn going_idle_shows_away_and_coming_back_shows_online() {
    let server = client();
    let news: Arc<Mutex<Option<bool>>> = Arc::new(Mutex::new(None));
    let taken = Arc::clone(&news);
    let mut shell = shell(server.clone())
        .with_idle(move || taken.lock().unwrap_or_else(PoisonError::into_inner).take());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(
        server.own_presence(),
        None,
        "nothing is sent before a change"
    );

    *news.lock().unwrap_or_else(PoisonError::into_inner) = Some(true);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(server.own_presence(), Some(OwnPresence::Unavailable));

    *news.lock().unwrap_or_else(PoisonError::into_inner) = Some(false);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(server.own_presence(), Some(OwnPresence::Online));
}
