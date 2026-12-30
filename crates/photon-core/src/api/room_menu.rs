//! [`RoomMenuApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::RoomsPort;
use crate::rail::heading_order;
use crate::room_order::Step;
use crate::room_label::is_unread;
use crate::rooms::RoomsShared;
use crate::rooms::failure_of;
use crate::rooms::port_tag;
use crate::timeline::TimelineShared;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::room_menu::OWN_SECTION_MAX_CHARS;
use photon_api::room_menu::RoomMenuApi;
use photon_api::room_menu::RoomMenuVm;
use photon_api::room_menu::DropAt;
use photon_api::room_menu::RoomMove;
use photon_api::room_menu::RoomTag;
use photon_api::room_menu::Snooze;
use photon_api::room_notify::NotifyMode;
use photon_api::rooms::Membership;
use photon_api::rooms::RoomRow;
use photon_api::rooms::RoomsFailure;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::RoomMarks;
use photon_client::RoomTag as PortTag;
use std::sync::Arc;
use tracing::Instrument;

/// Mark `room` and its threads read. What is asked for goes out once this is awaited.
pub(super) fn read_all<P: RoomsPort>(
    port: &P,
    room: String,
    private: bool,
) -> BoxFuture<Result<(), ClientPortError>> {
    let threads = port.mark_threads_read(room.clone(), private);
    let marking = port.mark_room_read(room, private);
    Box::pin(async move {
        marking.await?;
        threads.await
    })
}

/// Mark `room` read to its end with no menu open; its threads stay as they are. One that fails leaves it unread in the list.
pub(super) async fn read_to_end<P: RoomsPort>(
    port: P,
    rooms: &RoomsShared,
    timeline: &TimelineShared,
    room: &RoomId,
    private: bool,
) {
    match port.mark_room_read(room.to_string(), private).await {
        Ok(()) => {
            rooms.mark(room, |marks| marks.unread = false);
            timeline.let_read(room);
        }
        Err(error) => tracing::warn!(%error, "the room is still unread"),
    }
}

impl<P: RoomsPort + Clone + Send + Sync + 'static> RoomMenuApi for Core<P> {
    fn room_menu(&self) -> &Observable<Option<RoomMenuVm>> {
        self.room_menu.vm()
    }

    #[tracing::instrument(name = "room_menu.open", skip_all, fields(%room))]
    fn open_room_menu(&self, room: &RoomId) {
        let rows = self.rooms.list().snapshot();
        let Some(row) = rows
            .iter()
            .find(|row| row.id == *room && row.membership == Membership::Joined)
        else {
            tracing::debug!("menu ignored: the user is not in the room");
            return;
        };
        self.room_menu.open(RoomMenuVm {
            room: room.clone(),
            tag: row.tag,
            archived: row.archived,
            own_section: row.own_section.clone(),
            own_sections: own_sections(&rows),
            may_move_up: self.step(&rows, room, RoomMove::Up).is_some(),
            may_move_down: self.step(&rows, room, RoomMove::Down).is_some(),
            may_invite: false,
            unread: is_unread(row),
            muted: false,
            snoozed: self.events.snoozer().room_until(room),
            busy: false,
            failure: None,
        });
    }

    fn read_room_menu(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let (generation, room) = self.room_menu.asked()?;
        let span = tracing::info_span!("room_menu.read", %room);
        let read = self.port.room_details(room.to_string(), None);
        let menu = Arc::clone(&self.room_menu);
        Some(Box::pin(
            async move {
                match read.await {
                    Ok(details) => {
                        let muted = details.notify.mode() == NotifyMode::Mute;
                        menu.read(generation, muted, details.may_invite);
                    }
                    // The menu then offers to mute, which does no harm to a muted room.
                    Err(error) => tracing::warn!(%error, "room notifications not read"),
                }
            }
            .instrument(span),
        ))
    }

    fn close_room_menu(&self) {
        self.room_menu.close();
    }

    fn tag_room(&self, _: &Session<SignedIn>, tag: RoomTag) -> Option<BoxFuture<()>> {
        let tag = port_tag(tag);
        self.mark_room(
            "Moving the room in the list",
            |port, room| port.set_room_tag(room, tag),
            move |marks| {
                marks.tag = tag;
                marks.place = None;
            },
            false,
        )
    }

    fn archive_room(&self, _: &Session<SignedIn>, archived: bool) -> Option<BoxFuture<()>> {
        self.mark_room(
            "Archiving the room",
            |port, room| port.set_room_archived(room, archived),
            move |marks| marks.archived = archived,
            false,
        )
    }

    fn set_own_section(
        &self,
        _: &Session<SignedIn>,
        section: Option<&str>,
    ) -> Option<BoxFuture<()>> {
        let section = match section.map(str::trim) {
            Some(name) if name.is_empty() || name.chars().count() > OWN_SECTION_MAX_CHARS => {
                return None;
            }
            name => name.map(ToOwned::to_owned),
        };
        let shown = section.clone();
        self.mark_room(
            "Moving the room in the list",
            |port, room| port.set_own_section(room, section),
            move |marks| {
                marks.own_section = shown;
                // A favourite's place is the one among the favourites.
                if marks.tag != PortTag::Favourite {
                    marks.place = None;
                }
            },
            false,
        )
    }

    fn move_room(&self, _: &Session<SignedIn>, step: RoomMove) -> Option<BoxFuture<()>> {
        let (_, room) = self.room_menu.asked()?;
        let rows = self.rooms.list().snapshot();
        let step = self.step(&rows, &room, step)?;
        let (generation, room) = self.room_menu.begin()?;
        let places = step.places();
        let span = tracing::info_span!("room_menu.move", %room, places = places.len());
        // One after the other: each is a room of its own to the homeserver, and one that fails
        // leaves those before it in the order they were given.
        let asked: Vec<_> = places
            .into_iter()
            .map(|(room, place)| {
                let asked = self.port.place_room(room.to_string(), place);
                (room, place, asked)
            })
            .collect();
        let menu = Arc::clone(&self.room_menu);
        let rooms = Arc::clone(&self.rooms);
        Some(Box::pin(
            async move {
                for (room, place, asked) in asked {
                    if let Err(error) = asked.await {
                        let failure = failure_of(&error, "Moving the room in the list");
                        menu.ended(generation, Some(failure));
                        return;
                    }
                    rooms.mark(&room, |marks| marks.place = Some(place));
                }
                menu.ended(generation, None);
            }
            .instrument(span),
        ))
    }

    fn drop_room(
        &self,
        _: &Session<SignedIn>,
        room: &RoomId,
        onto: &RoomId,
        at: DropAt,
    ) -> Option<BoxFuture<Result<(), RoomsFailure>>> {
        let sort = self.rooms.nav().snapshot().sort;
        let step = Step::beside(&self.rooms.list().snapshot(), sort, room, onto, at)?;
        // One drag at a time, of a room or a space: the next is worked out from what this gives.
        let moving = self.space_folders.begin_move()?;
        let places = step.places();
        let span = tracing::info_span!("rooms.drop", %room, places = places.len());
        let asked: Vec<_> = places
            .into_iter()
            .map(|(room, place)| {
                let asked = self.port.place_room(room.to_string(), place);
                (room, place, asked)
            })
            .collect();
        let rooms = Arc::clone(&self.rooms);
        Some(Box::pin(
            async move {
                // Held until the future ends or is dropped.
                let _moving = moving;
                for (room, place, asked) in asked {
                    asked
                        .await
                        .map_err(|error| failure_of(&error, "Moving the room in the list"))?;
                    rooms.mark(&room, |marks| marks.place = Some(place));
                }
                Ok(())
            }
            .instrument(span),
        ))
    }

    fn mute_room(&self, _: &Session<SignedIn>, muted: bool) -> Option<BoxFuture<()>> {
        let choice = muted.then_some(NotifyMode::Mute);
        self.mark_room(
            "Changing the room's notifications",
            |port, room| port.set_room_notify(room, choice),
            // The list does not say which rooms are muted.
            |_| {},
            false,
        )
    }

    fn snooze_room(&self, snooze: Option<Snooze>) {
        let Some((generation, room)) = self.room_menu.begin() else {
            tracing::debug!("snooze ignored: no menu is open, or it is busy");
            return;
        };
        self.events.snoozer().set_room(&room, snooze);
        self.room_menu.ended(generation, None);
    }

    fn mark_notified_read(&self, _: &Session<SignedIn>, room: &RoomId) -> Option<BoxFuture<()>> {
        let rows = self.rooms.list().snapshot();
        rows.iter()
            .find(|row| row.id == *room && row.membership == Membership::Joined)?;
        let span = tracing::info_span!("notification.mark_read", %room);
        let private = !self.read_receipts_shown();
        let port = self.port.clone();
        let rooms = Arc::clone(&self.rooms);
        let timeline = Arc::clone(&self.timeline);
        let room = room.clone();
        Some(Box::pin(
            async move {
                read_to_end(port, &rooms, &timeline, &room, private).await;
            }
            .instrument(span),
        ))
    }

    fn mark_room_read(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let private = !self.read_receipts_shown();
        self.mark_room(
            "Marking the room read",
            |port, room| read_all(port, room, private),
            |marks| marks.unread = false,
            true,
        )
    }

    fn mark_room_unread(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        self.mark_room(
            "Marking the room unread",
            RoomsPort::mark_room_unread,
            |marks| marks.unread = true,
            false,
        )
    }
}

/// The user's own headings over `rows`, each once, by name.
fn own_sections(rows: &[RoomRow]) -> Arc<[Arc<str>]> {
    let mut names: Vec<Arc<str>> = rows
        .iter()
        .filter_map(|row| row.own_section.clone())
        .collect();
    names.sort_by_cached_key(heading_order);
    names.dedup();
    names.into()
}

impl<P: RoomsPort> Core<P> {
    /// `room` one `step` on under its heading, or `None` when it cannot go there.
    fn step(&self, rows: &[RoomRow], room: &RoomId, step: RoomMove) -> Option<Step> {
        let nav = self.rooms.nav().snapshot();
        Step::of(rows, &nav.visible, nav.sort, room, step)
    }

    /// Ask `request` of the port for the menu's room. Once it is done `mark` shows in the list,
    /// which the homeserver reports only with a later sync. The request `reads` the room when
    /// it takes away whatever kept it unread.
    fn mark_room(
        &self,
        operation: &'static str,
        request: impl FnOnce(&P, String) -> BoxFuture<Result<(), ClientPortError>>,
        mark: impl FnOnce(&mut RoomMarks) + Send + 'static,
        reads: bool,
    ) -> Option<BoxFuture<()>> {
        let (generation, room) = self.room_menu.begin()?;
        let span = tracing::info_span!("room_menu.mark", %room, operation);
        let asked = request(&self.port, room.to_string());
        let menu = Arc::clone(&self.room_menu);
        let rooms = Arc::clone(&self.rooms);
        let timeline = Arc::clone(&self.timeline);
        Some(Box::pin(
            async move {
                match asked.await {
                    Ok(()) => {
                        rooms.mark(&room, mark);
                        if reads {
                            timeline.let_read(&room);
                        }
                        menu.ended(generation, None);
                    }
                    Err(error) => menu.ended(generation, Some(failure_of(&error, operation))),
                }
            }
            .instrument(span),
        ))
    }
}
