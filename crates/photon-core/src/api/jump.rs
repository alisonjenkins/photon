//! [`JumpApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::jump::JumpApi;
use photon_api::jump::JumpFailed;
use photon_api::rooms::RoomsFailure;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::TimelineApi;
use tracing::Instrument;

use crate::Core;
use crate::client_port::RoomsPort;
use crate::rooms::RoomsShared;
use crate::rooms::failure_of;
use crate::settings::sections::appearance;
use crate::thread::ThreadRef;
use crate::thread::ThreadShared;
use crate::timeline::Asked;
use crate::timeline::Jumping;
use crate::timeline::TimelinePort;
use crate::timeline::TimelineShared;

/// What going to a message needs once its future runs.
#[derive(Clone)]
struct Journey<P> {
    port: P,
    timeline: Arc<TimelineShared>,
    thread: Arc<ThreadShared>,
}

impl<P: RoomsPort + TimelinePort + Send> Journey<P> {
    /// Open the timeline of `asked` around `event`, and the thread the event is in.
    async fn find(self, asked: Asked, event: EventId) -> Result<(), JumpFailed> {
        let opened = self
            .port
            .open_room_at(asked.room.clone(), event.to_string())
            .await;
        let root = self.timeline.found(&asked, &event, opened, &self.port)?;
        // The room is what shows the message, unless it is in a thread.
        self.port.close_thread();
        self.thread.close();
        let Some(root) = root else {
            return Ok(());
        };
        let opening = self.thread.begin(ThreadRef {
            room: asked.room.clone(),
            root: root.to_string(),
        });
        let opened = self.port.open_thread(asked.room, root.to_string()).await;
        // A thread that does not open says so itself, and its root is on screen.
        let _ = self.thread.opened(&opening, opened);
        Ok(())
    }

    async fn go_live(self, asked: Asked) {
        let opened = self.port.open_room(asked.room.clone()).await;
        self.timeline
            .latest_done(&asked, opened.map(drop), &self.port);
    }
}

impl<P: RoomsPort + TimelinePort + Clone + Send + 'static> Core<P> {
    fn journey(&self) -> Journey<P> {
        Journey {
            port: self.port.clone(),
            timeline: Arc::clone(&self.timeline),
            thread: Arc::clone(&self.thread),
        }
    }

    /// Show `room` around `event`. The room opens at its newest messages when `event` is not
    /// found, so the user is not left in an empty one.
    fn open_at(&self, room: RoomId, event: &EventId) -> BoxFuture<Result<(), JumpFailed>> {
        let rooms: Arc<RoomsShared> = Arc::clone(&self.rooms);
        self.note_opening(&room);
        let (seq, invited) = rooms.begin_open(&room);
        self.show_room(Some(room.as_str()));
        if invited {
            return Box::pin(std::future::ready(Err(JumpFailed::NotFound)));
        }
        let Some(asked) = self.timeline.begin_find(event) else {
            return Box::pin(std::future::ready(Err(JumpFailed::Superseded)));
        };
        self.port
            .show_replies_in_rooms(appearance::shows_replies(&self.settings));
        self.calls.follow_room(Some(&room));
        let calls = Arc::clone(&self.calls);
        let journey = self.journey();
        let event = event.clone();
        Box::pin(async move {
            let port = journey.port.clone();
            let found = journey.find(asked, event).await;
            let opened = match found {
                Ok(()) => Ok(room.clone()),
                Err(JumpFailed::Superseded) => Err(RoomsFailure::Superseded),
                Err(JumpFailed::NotFound) => port
                    .open_room(room.to_string())
                    .await
                    .map(|opened| RoomId::new(opened.room_id))
                    .map_err(|error| failure_of(&error, "Opening the room")),
            };
            if let Err(failure) = &opened
                && *failure != RoomsFailure::Superseded
            {
                tracing::warn!(%failure, "room not opened");
                calls.forget_room(&room);
            }
            rooms.end_open(seq, &room, &opened);
            found
        })
    }

    fn go_to(&self, room: RoomId, event: &EventId) -> BoxFuture<Result<(), JumpFailed>> {
        let span = tracing::info_span!("jump.show_message", %room, %event);
        if let Some(root) = self.thread.root_with(&room, event) {
            self.timeline.jump_in_thread(event, root);
            return Box::pin(std::future::ready(Ok(())));
        }
        match self.timeline.begin_jump(&room, event, false) {
            Jumping::Loaded => {
                self.close_thread();
                Box::pin(std::future::ready(Ok(())))
            }
            Jumping::Find(asked) => {
                let journey = self.journey();
                let event = event.clone();
                Box::pin(async move { journey.find(asked, event).await }.instrument(span))
            }
            Jumping::OtherRoom => Box::pin(self.open_at(room, event).instrument(span)),
        }
    }
}

impl<P: RoomsPort + TimelinePort + Clone + Send + 'static> JumpApi for Core<P> {
    fn show_message(
        &self,
        _: &Session<SignedIn>,
        room: RoomId,
        event: &EventId,
    ) -> BoxFuture<Result<(), JumpFailed>> {
        self.timeline.forget_replies();
        self.go_to(room, event)
    }

    fn show_answered(
        &self,
        _: &Session<SignedIn>,
        room: RoomId,
        reply: &EventId,
        answered: &EventId,
    ) -> BoxFuture<Result<(), JumpFailed>> {
        self.timeline.leave_reply(&room, reply);
        let timeline = Arc::clone(&self.timeline);
        let reply = reply.clone();
        let going = self.go_to(room, answered);
        Box::pin(async move {
            let shown = going.await;
            if shown == Err(JumpFailed::NotFound) {
                timeline.stayed_at(&reply);
            }
            shown
        })
    }

    fn back_to_reply(
        &self,
        _: &Session<SignedIn>,
    ) -> Option<BoxFuture<Result<(), JumpFailed>>> {
        let (room, reply) = self.timeline.take_reply()?;
        Some(self.go_to(room, &reply))
    }

    fn notified_message(&self, room: &RoomId, kind: NotificationKind) -> Option<EventId> {
        let mention = match kind {
            NotificationKind::Mention => true,
            NotificationKind::Reaction => {
                return self.reacted.message(room.as_str()).map(EventId::new);
            }
            NotificationKind::Reminder => {
                return self.reminders.message(room.as_str()).map(EventId::new);
            }
            NotificationKind::Messages(_) => false,
            NotificationKind::Call
            | NotificationKind::File
            | NotificationKind::Invite
            | NotificationKind::Online
            | NotificationKind::Removed => return None,
        };
        self.port
            .notified_message(room.as_str(), mention)
            .map(EventId::new)
    }

    fn leave_at(&self, room: &RoomId, event: Option<&EventId>) {
        self.left_places.leave(room, event);
    }

    fn back_to_place(
        &self,
        _: &Session<SignedIn>,
        room: &RoomId,
    ) -> Option<BoxFuture<Result<(), JumpFailed>>> {
        let event = self.left_places.take(room)?;
        match self.timeline.begin_jump(room, &event, true) {
            Jumping::Loaded => Some(Box::pin(std::future::ready(Ok(())))),
            Jumping::Find(asked) => {
                let span = tracing::info_span!("jump.back_to_place", %room);
                Some(Box::pin(self.journey().find(asked, event).instrument(span)))
            }
            // The user is in another room by now.
            Jumping::OtherRoom => None,
        }
    }

    fn load_newer(&self) -> Option<BoxFuture<()>> {
        let showing = self.timeline.begin_newer()?;
        let journey = self.journey();
        let loading = self.port.paginate_forward(showing.room.clone());
        Some(Box::pin(
            async move {
                let result = loading.await;
                let live = journey
                    .timeline
                    .newer_done(&showing, result, &journey.port);
                if let Some(asked) = live {
                    journey.go_live(asked).await;
                }
            }
            .instrument(tracing::info_span!("jump.load_newer")),
        ))
    }

    fn show_latest(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        self.timeline.forget_replies();
        let asked = self.timeline.begin_latest()?;
        let journey = self.journey();
        Some(Box::pin(
            async move { journey.go_live(asked).await }
                .instrument(tracing::info_span!("jump.show_latest")),
        ))
    }
}
