//! What others said in the open room or thread since it was last asked, for a screen reader to
//! say.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::read_aloud::InFront;
use photon_api::timeline::RowKind;
use photon_api::timeline::ThreadVm;
use photon_api::timeline::TimelineRow;
use photon_api::timeline::TimelineVm;
use photon_text::trn;

use crate::read_aloud::words_unopened;

/// The most messages said one by one. More came in while the network was away, or belong to a
/// busy room, and are only counted.
const MOST: usize = 3;

/// The four places that show messages.
#[derive(Debug, Default)]
pub struct NewlySaid(Mutex<Places>);

#[derive(Debug, Default)]
struct Places {
    room: Newest,
    thread: Newest,
    own_room: Newest,
    own_thread: Newest,
}

/// What the four places show now.
pub struct OnShow<'a> {
    pub room: &'a TimelineVm,
    pub thread: &'a ThreadVm,
    pub own_room: &'a TimelineVm,
    pub own_thread: &'a ThreadVm,
}

impl NewlySaid {
    /// What came in below the newest row of the time before in what `front` shows, as it is
    /// read aloud: who wrote it and what. What `me` wrote is left out.
    pub fn take(
        &self,
        front: Option<InFront>,
        now: &OnShow<'_>,
        me: Option<&UserId>,
    ) -> Vec<String> {
        let mut places = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // All of them go on, so what came in unseen is not said when its window comes to the
        // front.
        let room = places.room.go_on(in_room(now.room));
        let thread = places.thread.go_on(in_thread(now.thread));
        let own_room = places.own_room.go_on(in_room(now.own_room));
        let own_thread = places.own_thread.go_on(in_thread(now.own_thread));
        drop(places);
        let new = match front {
            Some(InFront::Main) if now.thread.root.is_some() => thread,
            Some(InFront::Main) => room,
            Some(InFront::Room) => own_room,
            Some(InFront::Thread) => own_thread,
            None => return Vec::new(),
        };
        let new: Vec<&TimelineRow> = new
            .iter()
            .filter(|row| matches!(row.kind, RowKind::Message) && Some(&row.sender_id) != me)
            .collect();
        if new.len() > MOST {
            return vec![trn!(new.len(), "One new message", "{n} new messages")];
        }
        new.into_iter().map(words_unopened).collect()
    }
}

/// A room, or a thread by its root.
type Where = (RoomId, Option<EventId>);

/// The room of `vm` and its rows; `None` while an older part of it is on show.
fn in_room(vm: &TimelineVm) -> Option<(Where, &[TimelineRow])> {
    let room = vm.room.clone().filter(|_| vm.past.is_none())?;
    Some(((room, None), &vm.rows))
}

/// The thread of `vm` and its rows; `None` until they are there.
fn in_thread(vm: &ThreadVm) -> Option<(Where, &[TimelineRow])> {
    let room = vm.room.clone().filter(|_| !vm.loading)?;
    Some(((room, vm.root.clone()), &vm.rows))
}

/// Where a place was the time before, and its newest row.
#[derive(Debug, Default)]
struct Newest(Option<(Where, Arc<str>)>);

impl Newest {
    /// The rows below the newest one of the time before; none for a room or thread that was
    /// not on show then.
    fn go_on<'a>(&mut self, now: Option<(Where, &'a [TimelineRow])>) -> &'a [TimelineRow] {
        let Some((at, rows)) = now else {
            self.0 = None;
            return &[];
        };
        let newest = rows.last().map(|row| Arc::clone(&row.id));
        let before = std::mem::replace(&mut self.0, newest.map(|newest| (at.clone(), newest)));
        let Some((_, last)) = before.filter(|(last, _)| *last == at) else {
            return &[];
        };
        // The rows are looked through from the newest, so a wake with nothing new costs little.
        // A row that is gone says nothing of what came after it.
        rows.iter()
            .rposition(|row| row.id == last)
            .and_then(|at| rows.get(at.saturating_add(1)..))
            .unwrap_or_default()
    }
}
