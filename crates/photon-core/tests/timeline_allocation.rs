//! A timeline update copies no message text (spec 016 T053, US5).
//!
//! When one message arrives in an open room, the rows of the messages already shown keep the
//! strings they had. Building every row again would cost a handful of allocations per message
//! on every update, and every other test would still pass.
//!
//! A separate test binary with one test: dhat's allocator is global, so other tests running
//! beside it would be counted too.

#![cfg(feature = "fake")]
#![allow(clippy::expect_used, reason = "a test that cannot set up should stop")]

mod support;

use photon_api::timeline::TimelineApi;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::{
    block_on, fake_client, fake_core, fresh_signed_in, message_from_other, room_summary,
};

#[global_allocator]
static ALLOCATOR: dhat::Alloc = dhat::Alloc;

/// Open a room of `messages` messages and return the core showing it.
fn showing(messages: usize) -> (FakeCore, String) {
    let client = fake_client();
    let core = fake_core(&client);
    let _session = fresh_signed_in(&core);
    let id = format!("!room{messages}:example.org");
    let items = (0..messages)
        .map(|n| message_from_other(&format!("{id}-n{n}"), &format!("message number {n}")))
        .collect();
    let _ = client.with_room(room_summary(&id), items);
    block_on(core.port().open_room(id.clone())).expect("the room opens");
    core.show_room(Some(&id));
    core.pump();
    assert_eq!(core.timeline().snapshot().rows.len(), messages);
    (core, id)
}

/// Heap blocks allocated while one message arrives and the timeline is published again.
fn blocks_for_one_more(core: &FakeCore, room: &str) -> u64 {
    // Warm up anything lazy with one update first.
    core.port()
        .deliver(room, message_from_other(&format!("{room}-warm"), "warm"));
    core.pump();
    let before = dhat::HeapStats::get().total_blocks;
    core.port()
        .deliver(room, message_from_other(&format!("{room}-new"), "new"));
    core.pump();
    dhat::HeapStats::get().total_blocks.saturating_sub(before)
}

#[test]
fn one_new_message_costs_the_same_in_a_short_and_a_long_timeline() {
    let _profiler = dhat::Profiler::builder()
        .testing()
        .file_name(concat!(
            env!("CARGO_TARGET_TMPDIR"),
            "/timeline-dhat-heap.json"
        ))
        .build();
    let (short, short_room) = showing(20);
    let (long, long_room) = showing(400);

    let few = blocks_for_one_more(&short, &short_room);
    let many = blocks_for_one_more(&long, &long_room);

    // A few blocks of slack for collections whose growth steps differ by length.
    assert!(
        many <= few.saturating_add(8),
        "one message cost {few} blocks beside 20 messages but {many} beside 400: \
         the rows already shown were built again"
    );
}
