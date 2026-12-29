//! What one sync costs the core's room list: a room that changes where it is, and one that a
//! message moves to the top. A tenth as many spaces as rooms hold them, each room in one.
//!
//! `cargo run --release -p photon-core --features fake --example room_list_cost`
#![allow(
    clippy::expect_used,
    clippy::print_stdout,
    reason = "a program run by hand, for the numbers it prints"
)]

#[path = "../tests/support/mod.rs"]
mod support;

use std::time::{Duration, Instant};

use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SignedIn};
use photon_client::fake::FakeClient;
use photon_client::{
    CallIntent, ListDiff, Membership, RoomKind, RoomMarks, RoomPowers, RoomSummary, RoomVersions,
    UnreadCounts,
};
use photon_core::FakeCore;
use support::{SECRET, USER, block_on, signed_in_core};

/// How many syncs each number averages.
const SYNCS: u32 = 2000;

fn room(room_id: String, display_name: String, kind: RoomKind) -> RoomSummary {
    RoomSummary {
        room_id,
        display_name,
        encrypted: true,
        unread: UnreadCounts::default(),
        membership: Membership::Joined,
        kind,
        avatar: None,
        call: Vec::new(),
        call_intent: CallIntent::Unspecified,
        powers: RoomPowers::default(),
        topic: None,
        public: false,
        marks: RoomMarks::default(),
        versions: RoomVersions::default(),
    }
}

/// `count` rooms, and the spaces that hold them.
fn rooms(count: usize) -> Vec<RoomSummary> {
    let id = |at: usize| format!("!room{at}:example.org");
    let chats = (0..count).map(|at| room(id(at), format!("Room {at}"), RoomKind::Room));
    let of = count.div_euclid(10);
    let spaces = (0..of).map(|space| {
        let children = (0..count).filter(|at| at.rem_euclid(of) == space).map(id).collect();
        room(
            format!("!space{space}:example.org"),
            format!("Space {space}"),
            RoomKind::Space { children },
        )
    });
    chats.chain(spaces).collect()
}

/// The memory this program holds now, in KiB.
fn resident() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"))?;
            line.trim().trim_end_matches(" kB").parse().ok()
        })
        .unwrap_or_default()
}

/// The mean time the core takes to show each of [`SYNCS`] syncs that `change` makes.
fn sync(
    core: &FakeCore,
    session: &Session<SignedIn>,
    mut change: impl FnMut(u64) -> Vec<ListDiff<RoomSummary>>,
) -> Duration {
    let mut spent = Duration::ZERO;
    for at in 0..SYNCS {
        core.port().report_room_changes(change(u64::from(at)));
        let started = Instant::now();
        core.poll_room_list(session);
        spent = spent.saturating_add(started.elapsed());
    }
    spent.checked_div(SYNCS).unwrap_or_default()
}

fn main() {
    for count in [30_usize, 300, 1000] {
        let mut list = rooms(count);
        let (core, session) = signed_in_core(&FakeClient::new().with_account(USER, SECRET));
        block_on(core.start_room_list(&session)).expect("the list opens");
        core.port().report_rooms(list.clone());
        core.poll_room_list(&session);
        let before = resident();

        let middle = count.div_euclid(2);
        let mut changing = list.get(middle).expect("there is a middle").clone();
        let stays = sync(&core, &session, |at| {
            changing.unread.messages = at.saturating_add(1);
            vec![ListDiff::Set { index: middle, value: changing.clone() }]
        });
        let moves = sync(&core, &session, |at| {
            let bottom = count.saturating_sub(1);
            let mut value = list.remove(bottom);
            value.unread.messages = at.saturating_add(1);
            list.insert(0, value.clone());
            vec![ListDiff::Remove { index: bottom }, ListDiff::Insert { index: 0, value }]
        });
        let kept = resident().saturating_sub(before);
        println!(
            "{count:5} rooms: {stays:>10.2?} a change in place, {moves:>10.2?} a move to the top, \
             {kept:>7} KiB more held after"
        );
    }
}
