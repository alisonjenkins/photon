//! What telling the GUI of a change in the open room costs, at several lengths of loaded
//! history: someone typing, a read receipt, a page of history with nothing in it, a message's send
//! status and a message received, with no hidden words and with some. No GUI, so the numbers are the core's own.
//!
//! `cargo run --release -p photon-core --features fake --example timeline_cost`
#![allow(clippy::print_stdout, reason = "the numbers are what it is run for")]
#![allow(clippy::expect_used, reason = "a benchmark that cannot set up should stop")]

#[path = "../tests/support/mod.rs"]
mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use photon_api::Millis;
use photon_api::invite_block::InviteBlockApi;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::timeline::TimelineApi;
use photon_client::ItemBody;
use photon_client::ListDiff;
use photon_client::QuotedEvent;
use photon_client::ReplyQuote;
use photon_client::SendState;
use photon_client::TimelineItem;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use photon_core::client_port::TimelineUpdate;
use photon_core::settings::MemoryStorage;
use photon_core::settings::SettingsService;
use photon_core::settings::SettingsStorage;
use photon_core::timeline::Receipting;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::own_message;
use support::room_summary;

const ROOM: &str = "!room:example.org";

/// How many times each change is made; the middle time is reported.
const TIMES: u64 = 201;

/// A room's usual mix: mostly plain text, with links, formatting, replies and own messages.
fn message(at: usize) -> TimelineItem {
    let id = format!("m{at}");
    let text = format!("Message {at}: screen sharing with audio worked first time for me.");
    let mut item = match at % 10 {
        0 => own_message(&id, &text),
        1 => message_from_other(&id, &format!("{text} See https://example.org/{at}")),
        2 => message_from_other(&id, &format!("{text} Ask in https://matrix.to/#/%23lounge:example.org")),
        _ => message_from_other(&id, &text),
    };
    if let ItemBody::Event(event) = &mut item.body {
        if at % 10 == 3 {
            event.formatted = Some(format!("<p><b>Message {at}</b>: <em>sharing</em> a <code>screen</code></p>"));
        }
        if at % 10 == 4 {
            event.in_reply_to = Some(ReplyQuote {
                event_id: format!("$m{}", at.saturating_sub(1)),
                quoted: Some(QuotedEvent {
                    sender: event.sender.clone(),
                    content: event.content.clone(),
                    decryption: event.decryption.clone(),
                }),
            });
        }
    }
    item
}

/// The open room with `count` messages, and a client that says who types.
fn showing(count: usize, words: &str) -> (FakeCore, photon_client::fake::FakeClient) {
    let items = (0..count).map(message).collect();
    let client = fake_client().with_room(room_summary(ROOM), items);
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let settings = SettingsService::new(storage, Some(PathBuf::from("/data")), || {});
    let core = fake_core(&client).with_settings(settings);
    let session = fresh_signed_in(&core);
    block_on(core.read_invite_block(&session));
    core.edit_setting("privacy", "hidden-words", Edit::Text(words.to_owned()))
        .expect("the words are taken");
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    assert_eq!(core.timeline().snapshot().rows.len(), count);
    (core, client)
}

/// The middle time of a `change`, which is told its turn.
fn middle(mut change: impl FnMut(u64)) -> Duration {
    let mut times: Vec<Duration> = (0..TIMES)
        .map(|turn| {
            let started = Instant::now();
            change(turn);
            started.elapsed()
        })
        .collect();
    times.sort_unstable();
    times.get(times.len() / 2).copied().unwrap_or_default()
}

fn batch(diffs: Vec<ListDiff<TimelineItem>>) -> TimelineUpdate {
    TimelineUpdate {
        room_id: ROOM.to_owned(),
        around: None,
        unread_from: None,
        diffs,
    }
}

fn report(count: usize, words: &str) {
    let (core, client) = showing(count, words);
    let timeline = core.timeline_service();
    let typing = middle(|turn| {
        let names: &[&str] = if turn % 2 == 0 { &["Bob"] } else { &[] };
        client.set_others_typing(ROOM, names);
        core.pump();
    });
    let receipt = middle(|turn| {
        let now = Millis(turn.saturating_mul(3_600_000));
        // A refused receipt is told like one that is taken, and may be sent again.
        if let Receipting::Send { showing, latest } = timeline.begin_receipt(now) {
            let refused = Err(photon_core::client_port::ClientPortError::Superseded);
            timeline.receipt_done(&showing, latest, refused);
        }
    });
    // Told twice: that history loads, and that it has.
    let history = middle(|_| {
        let asked = timeline.begin_older().expect("history can be asked for");
        timeline.older_done(&asked, Ok(false), core.port());
    });
    let mut state = own_message("m0", "Sent by me");
    let status = middle(|turn| {
        if let ItemBody::Event(event) = &mut state.body {
            event.send_state = Some(if turn % 2 == 0 { SendState::Sending } else { SendState::Sent });
        }
        timeline.apply_batch(batch(vec![ListDiff::Set { index: 0, value: state.clone() }]));
    });
    let received = middle(|turn| {
        let value = message_from_other(&format!("new{turn}"), "One more message");
        timeline.apply_batch(batch(vec![ListDiff::PushBack { value }]));
    });
    let hidden = if words.is_empty() { "no words" } else { "5 words" };
    println!(
        "{count:5} messages, {hidden}: typing {typing:>9.2?}, receipt {receipt:>9.2?}, \
         history {history:>9.2?}, status {status:>9.2?}, received {received:>9.2?}"
    );
}

fn main() {
    for words in ["", "finale, spoiler, red wedding, election, final score"] {
        for count in [50, 200, 1000, 4000] {
            report(count, words);
        }
    }
}
