//! [`ModerationApi`](photon_api) for [`Core`].

use super::scheduled::until;
use crate::Core;
use crate::client_port::MessagesPort;
use crate::client_port::RoomsPort;
use crate::moderation::Confirmed;
use crate::moderation::Person;
use crate::moderation::Work;
use crate::rooms::failure_of;
use crate::timeouts::Following;
use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::moderation::ModerationApi;
use photon_api::moderation::ModerationStep;
use photon_api::moderation::ModerationVm;
use photon_api::rooms::RoomsFailure;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::Moderation;
use photon_client::Standing;
use std::sync::Arc;
use std::time::Duration;
use tracing::Instrument;

impl<P: RoomsPort + MessagesPort + Clone + Send + Sync + 'static> ModerationApi for Core<P> {
    fn moderation(&self) -> &Observable<Option<ModerationVm>> {
        self.moderation.vm()
    }

    #[tracing::instrument(name = "moderation.open", skip_all, fields(%room))]
    fn open_moderation(
        &self,
        session: &Session<SignedIn>,
        room: RoomId,
        user: UserId,
    ) -> Option<BoxFuture<()>> {
        let rows = self.rooms.list().snapshot();
        let Some(row) = rows.iter().find(|row| row.id == room) else {
            tracing::debug!("the room is not in the list; nobody to moderate in it");
            return None;
        };
        let generation = self.moderation.open(Person {
            room_name: Arc::clone(&row.name),
            is_me: user == session.user().user_id,
            messages: self.deletable_from(&room, &user),
            elsewhere: self.rooms.moderated_beside(&room),
            timeout: self.following().of(&room, &user),
            room: room.clone(),
            user: user.clone(),
        })?;
        let read = self.port.member_powers(room.to_string(), user.to_string());
        let shared = Arc::clone(&self.moderation);
        Some(Box::pin(
            async move {
                match read.await {
                    Ok(powers) => shared.arrived(generation, powers),
                    Err(error) => {
                        tracing::warn!(%error, "place in the room not read; nothing is offered");
                    }
                }
            }
            .instrument(tracing::info_span!("moderation.read")),
        ))
    }

    fn ask_moderation(&self, step: ModerationStep) {
        self.moderation.ask(step);
    }

    fn confirm_moderation(&self, _: &Session<SignedIn>, reason: &str) -> Option<BoxFuture<()>> {
        let confirmed = self.moderation.confirm(reason, self.scheduled.now())?;
        let span = tracing::info_span!("moderation.step", room = %confirmed.room);
        let moderation = match &confirmed.work {
            Work::Moderate(moderation) => moderation.clone(),
            Work::Delete(messages) => {
                let deleting = self.delete_messages(messages.clone(), confirmed);
                return Some(Box::pin(deleting.instrument(span)));
            }
            Work::Everywhere(moderation, rooms) => {
                let (moderation, rooms) = (moderation.clone(), rooms.clone());
                let going = self.moderate_everywhere(moderation, rooms, confirmed);
                return Some(Box::pin(going.instrument(span)));
            }
        };
        if matches!(moderation, Moderation::TimeOut { .. } | Moderation::EndTimeout) {
            let changing = self.change_timeout(confirmed, moderation);
            return Some(Box::pin(changing.instrument(span)));
        }
        let answer = self.port.moderate(
            confirmed.room.to_string(),
            confirmed.user.to_string(),
            moderation.clone(),
        );
        let shared = Arc::clone(&self.moderation);
        let members = Arc::clone(&self.members);
        Some(Box::pin(
            async move {
                let failure = answer.await.err().map(|error| failure_of(&error, HERE));
                if failure.is_none() {
                    members.moderated(&confirmed.room, &confirmed.user, &moderation);
                }
                shared.ended(&confirmed, failure);
            }
            .instrument(span),
        ))
    }

    fn drop_moderation(&self) {
        self.moderation.drop_question();
    }

    fn close_moderation(&self) {
        self.moderation.close();
    }

    fn read_timeouts(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let following = self.following();
        let session = following.timeouts.session();
        let port = self.port.clone();
        Box::pin(
            async move {
                // Not while one changes, or the older list would replace the new one.
                let _turn = following.timeouts.turn.lock().await;
                match port.timeouts().await {
                    Ok(people) => following.known(session, people),
                    Err(error) => tracing::warn!(%error, "timeouts not read"),
                }
            }
            .instrument(tracing::info_span!("timeouts.read")),
        )
    }

    fn next_timeout(&self) -> Option<Duration> {
        Some(until(self.timeouts.next()?, self.scheduled.now()))
    }

    fn end_timeouts(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let following = self.following();
        let session = following.timeouts.session();
        let port = self.port.clone();
        Box::pin(
            async move {
                let _turn = following.timeouts.turn.lock().await;
                let now = following.scheduled.now();
                let due = following.timeouts.next().is_some_and(|next| next <= now);
                if !due || following.timeouts.session() != session {
                    return;
                }
                match port.end_due_timeouts(now).await {
                    Ok(people) => {
                        if people.iter().any(|one| one.until <= now) {
                            following.timeouts.try_later(session, now);
                        }
                        following.known(session, people);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "timeouts not ended; trying again later");
                        following.timeouts.try_later(session, now);
                    }
                }
            }
            .instrument(tracing::info_span!("timeouts.end")),
        )
    }
}

impl<P> Core<P> {
    /// Tells whether the account now in use still is. What goes on for a while asks before each
    /// request, which would otherwise go out as the next account.
    pub(crate) fn session_lasts(&self) -> impl Fn() -> bool + Send + Sync + 'static {
        let timeouts = Arc::clone(&self.timeouts);
        let session = timeouts.session();
        move || timeouts.session() == session
    }

    fn following(&self) -> Following {
        Following {
            timeouts: Arc::clone(&self.timeouts),
            moderation: Arc::clone(&self.moderation),
            members: Arc::clone(&self.members),
            scheduled: Arc::clone(&self.scheduled),
        }
    }
}

impl<P: RoomsPort + Clone + Send + Sync + 'static> Core<P> {
    /// Start, change or end a timeout as `confirmed`, and read the list it is then on.
    fn change_timeout(&self, confirmed: Confirmed, moderation: Moderation) -> BoxFuture<()> {
        let following = self.following();
        let session = following.timeouts.session();
        let port = self.port.clone();
        Box::pin(async move {
            let _turn = following.timeouts.turn.lock().await;
            if following.timeouts.session() != session {
                return;
            }
            let (room, user) = (confirmed.room.to_string(), confirmed.user.to_string());
            let changed = match port.moderate(room, user, moderation).await {
                Ok(()) => port.timeouts().await,
                Err(error) => Err(error),
            };
            let failure = match changed {
                Ok(people) => {
                    following.known(session, people);
                    None
                }
                Err(error) => Some(failure_of(&error, "Changing their timeout")),
            };
            following.moderation.ended(&confirmed, failure);
        })
    }
}

const HERE: &str = "Changing their place in the room";
const ELSEWHERE: &str = "Changing their place in some of the other rooms";

impl<P: RoomsPort + Clone + Send + Sync + 'static> Core<P> {
    /// Do `moderation` in the room shown and then in `rooms`. When the first is refused the rest
    /// are left alone, but one refusal among the rest does not stop the others.
    fn moderate_everywhere(
        &self,
        moderation: Moderation,
        rooms: Vec<RoomId>,
        confirmed: Confirmed,
    ) -> BoxFuture<()> {
        let port = self.port.clone();
        let shared = Arc::clone(&self.moderation);
        let members = Arc::clone(&self.members);
        let lasts = self.session_lasts();
        Box::pin(async move {
            let user = &confirmed.user;
            let here = settle(&port, &confirmed.room, user, &moderation, HERE, &lasts).await;
            if !lasts() {
                return;
            }
            if let Err(failure) = here {
                shared.ended(&confirmed, Some(failure));
                return;
            }
            members.moderated(&confirmed.room, user, &moderation);
            shared.done_here(&confirmed, &moderation);
            let mut failure = None;
            for room in rooms {
                if let Err(refused) =
                    settle(&port, &room, user, &moderation, ELSEWHERE, &lasts).await
                {
                    tracing::warn!(%room, "not done in this room");
                    failure = Some(refused);
                }
            }
            shared.ended(&confirmed, failure);
        })
    }
}

/// Ban `user` from `room` or lift the ban, unless that is how it is there already, or the
/// account that wanted it no longer `lasts`.
async fn settle<P: RoomsPort + Sync>(
    port: &P,
    room: &RoomId,
    user: &UserId,
    moderation: &Moderation,
    operation: &'static str,
    lasts: &(impl Fn() -> bool + Sync),
) -> Result<(), RoomsFailure> {
    if !lasts() {
        return Ok(());
    }
    let powers = port
        .member_powers(room.to_string(), user.to_string())
        .await
        .map_err(|error| failure_of(&error, operation))?;
    let banned = powers.standing == Standing::Banned;
    let (settled, may) = if *moderation == Moderation::Unban {
        (!banned, powers.may_unban)
    } else {
        (banned, powers.may_ban)
    };
    if settled || !lasts() {
        return Ok(());
    }
    if !may {
        return Err(RoomsFailure::Failed { operation });
    }
    port.moderate(room.to_string(), user.to_string(), moderation.clone())
        .await
        .map_err(|error| failure_of(&error, operation))
}

impl<P: MessagesPort> Core<P> {
    /// The messages of `user` that are loaded in `room` and that this account may delete.
    fn deletable_from(&self, room: &RoomId, user: &UserId) -> Vec<EventId> {
        let timeline = self.timeline.vm().snapshot();
        if timeline.room.as_ref() != Some(room) {
            return Vec::new();
        }
        timeline
            .rows
            .iter()
            .filter(|row| row.sender_id == *user && row.redact.is_some())
            .filter_map(|row| row.event_id.clone())
            .collect()
    }

    /// Delete `messages`, one after another. One that is refused does not stop the rest, and
    /// is among those left to try again.
    fn delete_messages(&self, messages: Vec<EventId>, confirmed: Confirmed) -> BoxFuture<()> {
        // Each request is only sent once it is awaited, so the homeserver gets one at a time.
        let asked: Vec<_> = messages
            .into_iter()
            .map(|event| {
                let room = confirmed.room.to_string();
                (
                    self.port.delete_message(room, event.to_string(), None),
                    event,
                )
            })
            .collect();
        let shared = Arc::clone(&self.moderation);
        let lasts = self.session_lasts();
        Box::pin(async move {
            let mut failure = None;
            for (asked, event) in asked {
                if !lasts() {
                    return;
                }
                match asked.await {
                    Ok(()) => shared.deleted(&confirmed, &event),
                    Err(error) => {
                        tracing::warn!(%error, %event, "message not deleted");
                        failure = Some(failure_of(&error, "Deleting some of the messages"));
                    }
                }
            }
            shared.ended(&confirmed, failure);
        })
    }
}
