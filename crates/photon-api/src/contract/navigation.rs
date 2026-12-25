//! The contract of [`NavigationApi`]: the rail slices the list, moves stop at its ends, the
//! room steps walk the shown rooms, and the switcher starts on the open room.

use super::{Contract, Failures, expect_eq};
use crate::RoomId;
use crate::navigation::{NavigationApi, RailEntry, RoomStep};
use crate::rooms::RoomsApi;
use crate::session::{BoxFuture, Session, SignedIn};

/// The rooms a subject is seeded with, in this list order:
///
/// 1. `lone`: a room in no space, nothing unread.
/// 2. `space`: a top-level space whose children are `team` and `subspace`.
/// 3. `team`: a room with 2 notifying messages, one of them a mention.
/// 4. `subspace`: a space whose child is `design`.
/// 5. `design`: a room with 4 notifying messages and no mention.
/// 6. `direct`: a direct message, nothing unread.
#[derive(Debug, Clone, Copy)]
pub struct NavSeed {
    pub lone: &'static str,
    pub space: &'static str,
    pub team: &'static str,
    pub subspace: &'static str,
    pub design: &'static str,
    pub direct: &'static str,
}

/// A core to test, plus what a suite needs that the contract cannot say.
pub trait NavigationSubject {
    type Core: RoomsApi + NavigationApi;
    fn core(&self) -> &Self::Core;
    /// Run `future` to completion. The subject's futures need no timers or I/O.
    fn block_on<T>(&self, future: BoxFuture<T>) -> T;
    /// A signed-in session of the seeded account.
    fn signed_in(&self) -> Session<SignedIn>;
    fn seed(&self) -> NavSeed;
}

/// Run the checks every `NavigationApi` must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn navigation_contract<C: NavigationSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: NavigationSubject>() -> Contract<C> {
    Contract::new("navigation")
        .check("the_rail_holds_people_home_and_top_level_spaces", rail)
        .check("home_lists_the_rooms_in_no_space", home)
        .check("a_space_lists_its_rooms_and_its_subspaces_rooms", space)
        .check("people_lists_the_direct_messages", people)
        .check("an_entry_not_on_the_rail_is_ignored", not_on_rail)
        .check("moving_the_rail_stops_at_its_ends", move_rail)
        .check("a_space_badge_sums_its_rooms", badge)
        .check("the_room_steps_walk_the_shown_rooms", steps)
        .check("the_unread_steps_skip_read_rooms", unread_steps)
        .check(
            "the_switcher_lists_rooms_and_starts_on_another_than_the_open_one",
            switcher,
        )
        .check("the_switcher_finds_rooms_by_what_is_typed", switcher_search)
}

fn id<C: NavigationSubject>(subject: &C, text: &str) -> Result<RoomId, String> {
    subject
        .core()
        .parse_room_id(text)
        .map_err(|failure| failure.to_string())
}

fn ids<C: NavigationSubject>(subject: &C, texts: &[&str]) -> Result<Vec<RoomId>, String> {
    texts.iter().map(|text| id(subject, text)).collect()
}

fn loaded<C: NavigationSubject>(subject: &C) -> Result<Session<SignedIn>, String> {
    let session = subject.signed_in();
    let core = subject.core();
    subject
        .block_on(core.start_room_list(&session))
        .map_err(|failure| format!("the list did not open: {failure}"))?;
    for _ in 0..1000 {
        core.poll_room_list(&session);
        if core.rooms().snapshot().loaded {
            return Ok(session);
        }
        std::thread::yield_now();
    }
    Err("the list never reported its first batch".to_owned())
}

fn visible<C: NavigationSubject>(subject: &C) -> Vec<RoomId> {
    subject.core().navigation().snapshot().visible.to_vec()
}

fn shown<C: NavigationSubject>(subject: &C) -> RailEntry {
    subject.core().navigation().snapshot().shown.clone()
}

fn rail<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    loaded(subject)?;
    let seed = subject.seed();
    let entries: Vec<RailEntry> = subject
        .core()
        .navigation()
        .snapshot()
        .rail
        .iter()
        .map(|item| item.entry.clone())
        .collect();
    let wanted = vec![
        RailEntry::People,
        RailEntry::Home,
        RailEntry::Space(id(subject, seed.space)?),
    ];
    expect_eq("rail", &entries, &wanted)
}

fn home<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    loaded(subject)?;
    let nav = subject.core().navigation().snapshot();
    expect_eq("shown", &nav.shown, &RailEntry::Home)?;
    expect_eq("empty", &nav.empty, &None)?;
    expect_eq(
        "visible",
        &visible(subject),
        &ids(subject, &[subject.seed().lone])?,
    )
}

fn space<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    loaded(subject)?;
    let seed = subject.seed();
    let entry = RailEntry::Space(id(subject, seed.space)?);
    subject.core().show_rail_entry(entry.clone());
    let nav = subject.core().navigation().snapshot();
    expect_eq("shown", &nav.shown, &entry)?;
    let title = nav.rail.iter().find(|item| item.entry == entry);
    expect_eq("title", &Some(&nav.title), &title.map(|item| &item.title))?;
    expect_eq(
        "visible",
        &visible(subject),
        &ids(subject, &[seed.team, seed.design])?,
    )
}

fn people<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    loaded(subject)?;
    subject.core().show_rail_entry(RailEntry::People);
    expect_eq("shown", &shown(subject), &RailEntry::People)?;
    expect_eq(
        "visible",
        &visible(subject),
        &ids(subject, &[subject.seed().direct])?,
    )
}

fn not_on_rail<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    loaded(subject)?;
    subject.core().show_rail_entry(RailEntry::People);
    let subspace = id(subject, subject.seed().subspace)?;
    subject.core().show_rail_entry(RailEntry::Space(subspace));
    expect_eq("shown", &shown(subject), &RailEntry::People)
}

fn move_rail<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    loaded(subject)?;
    let core = subject.core();
    core.move_rail(false);
    expect_eq("up from Home", &shown(subject), &RailEntry::People)?;
    core.move_rail(false);
    expect_eq("up from the top", &shown(subject), &RailEntry::People)?;
    let space = RailEntry::Space(id(subject, subject.seed().space)?);
    core.move_rail(true);
    core.move_rail(true);
    expect_eq("down twice", &shown(subject), &space)?;
    core.move_rail(true);
    expect_eq("down from the bottom", &shown(subject), &space)
}

fn badge<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    loaded(subject)?;
    let space = RailEntry::Space(id(subject, subject.seed().space)?);
    let nav = subject.core().navigation().snapshot();
    let unread = |entry: &RailEntry| {
        nav.rail
            .iter()
            .find(|item| &item.entry == entry)
            .map(|item| item.unread)
    };
    let space = unread(&space).ok_or("the space is not on the rail")?;
    expect_eq("space count", &space.count, &6)?;
    expect_eq("space mentioned", &space.mentioned, &true)?;
    expect_eq("space unread", &space.unread, &true)?;
    let home = unread(&RailEntry::Home).ok_or("Home is not on the rail")?;
    expect_eq("home count", &home.count, &0)?;
    expect_eq("home unread", &home.unread, &false)
}

fn open<C: NavigationSubject>(
    subject: &C,
    session: &Session<SignedIn>,
    room: &str,
) -> Result<(), String> {
    let room = id(subject, room)?;
    subject
        .block_on(subject.core().open_room(session, room))
        .map(drop)
        .map_err(|failure| failure.to_string())
}

fn steps<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    let session = loaded(subject)?;
    let seed = subject.seed();
    let core = subject.core();
    core.show_rail_entry(RailEntry::Space(id(subject, seed.space)?));
    let (team, design) = (id(subject, seed.team)?, id(subject, seed.design)?);
    expect_eq(
        "next, none open",
        &core.step_room(RoomStep::Next),
        &Some(team.clone()),
    )?;
    expect_eq(
        "previous, none open",
        &core.step_room(RoomStep::Previous),
        &Some(design.clone()),
    )?;
    open(subject, &session, seed.team)?;
    expect_eq("next", &core.step_room(RoomStep::Next), &Some(design))?;
    expect_eq(
        "previous at the top",
        &core.step_room(RoomStep::Previous),
        &None,
    )?;
    open(subject, &session, seed.design)?;
    expect_eq("next at the bottom", &core.step_room(RoomStep::Next), &None)?;
    open(subject, &session, seed.lone)?;
    expect_eq(
        "next from a room not shown",
        &core.step_room(RoomStep::Next),
        &Some(team),
    )
}

fn unread_steps<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    let session = loaded(subject)?;
    let seed = subject.seed();
    let core = subject.core();
    expect_eq(
        "home has nothing unread",
        &core.step_room(RoomStep::NextUnread),
        &None,
    )?;
    core.show_rail_entry(RailEntry::Space(id(subject, seed.space)?));
    open(subject, &session, seed.team)?;
    let design = id(subject, seed.design)?;
    expect_eq(
        "next unread",
        &core.step_room(RoomStep::NextUnread),
        &Some(design),
    )?;
    expect_eq(
        "previous unread at the top",
        &core.step_room(RoomStep::PreviousUnread),
        &None,
    )
}

fn switcher<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    let session = loaded(subject)?;
    let seed = subject.seed();
    let core = subject.core();
    let listed = core.switcher("");
    let mut rows: Vec<RoomId> = listed.rows.iter().map(|row| row.room.clone()).collect();
    expect_eq("first, none open", &listed.first, &rows.first().cloned())?;
    rows.sort_unstable();
    let mut rooms = ids(subject, &[seed.lone, seed.team, seed.design, seed.direct])?;
    rooms.sort_unstable();
    expect_eq("rows, spaces left out", &rows, &rooms)?;
    open(subject, &session, seed.design)?;
    let listed = core.switcher("");
    expect_eq(
        "last, a room open",
        &listed.rows.last().map(|row| row.room.clone()),
        &Some(id(subject, seed.design)?),
    )?;
    expect_eq(
        "first, a room open",
        &listed.first,
        &listed.rows.first().map(|row| row.room.clone()),
    )
}

fn switcher_search<C: NavigationSubject>(subject: &C) -> Result<(), String> {
    let session = loaded(subject)?;
    let seed = subject.seed();
    let core = subject.core();
    open(subject, &session, seed.lone)?;
    for wanted in [seed.team, seed.direct] {
        let wanted = id(subject, wanted)?;
        let rows = core.room_list().snapshot();
        let name = rows
            .iter()
            .find(|row| row.id == wanted)
            .map(|row| row.name.to_uppercase())
            .ok_or("a seeded room is not listed")?;
        let found = core.switcher(&name);
        expect_eq(
            "the best match for a room's name",
            &found.rows.first().map(|row| &row.room),
            &Some(&wanted),
        )?;
        expect_eq("the row to start on", &found.first, &Some(wanted))?;
    }
    let nothing = core.switcher("no room is called this");
    expect_eq("rows for a name no room has", &nothing.rows.len(), &0)?;
    expect_eq("first of no rows", &nothing.first, &None)
}
