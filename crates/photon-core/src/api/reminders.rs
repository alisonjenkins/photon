//! [`RemindersApi`](photon_api) for [`Core`].

use std::sync::Arc;
use std::time::Duration;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::reminders::ReminderFailed;
use photon_api::reminders::RemindersApi;
use photon_api::reminders::RemindersVm;
use photon_api::saved::SaveFailed;
use photon_api::scheduled::SendAt;
use photon_api::scheduled::SendChoice;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::MOST_SAVED;
use photon_client::SavedRef;
use tracing::Instrument;

use super::scheduled::until;
use crate::Core;
use crate::client_port::RemindersPort;
use crate::scheduled::times;

impl<P: RemindersPort + Clone + Send + Sync + 'static> RemindersApi for Core<P> {
    fn reminders(&self) -> &Observable<RemindersVm> {
        self.reminders.vm()
    }

    fn read_reminders(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let shared = Arc::clone(&self.reminders);
        let session = shared.session();
        let port = self.port.clone();
        let saved = Arc::clone(&self.saved);
        Box::pin(
            async move {
                // Not while one is set, or the older list would replace the new one.
                let _turn = saved.turn.lock().await;
                match port.reminders().await {
                    Ok(reminders) => shared.known(session, reminders),
                    Err(error) => tracing::warn!(%error, "reminders not read"),
                }
            }
            .instrument(tracing::info_span!("reminders.read")),
        )
    }

    fn remind_choices(&self) -> Vec<SendChoice> {
        times::choices(self.scheduled.now(), &self.scheduled.clock())
    }

    fn set_reminder(
        &self,
        _: &Session<SignedIn>,
        room: &RoomId,
        event: &EventId,
        at: Option<&SendAt>,
    ) -> BoxFuture<Result<(), ReminderFailed>> {
        let now = self.scheduled.now();
        let at = at.map(|at| times::resolve(at, now, self.scheduled.clock().zone()));
        let at = match at.transpose() {
            Ok(at) => at,
            Err(why) => return Box::pin(std::future::ready(Err(ReminderFailed::Time(why)))),
        };
        let id = SavedRef {
            room_id: room.to_string(),
            event_id: event.to_string(),
        };
        let event = event.clone();
        let port = self.port.clone();
        let saved = Arc::clone(&self.saved);
        let shared = Arc::clone(&self.reminders);
        let session = shared.session();
        Box::pin(
            async move {
                // The reminders are in the list of saved messages, which is written back whole.
                let _turn = saved.turn.lock().await;
                let known = saved.vm().snapshot();
                if at.is_some() && known.events.len() >= MOST_SAVED && !known.is_saved(&event) {
                    let full = SaveFailed::Full { most: MOST_SAVED };
                    return Err(ReminderFailed::Saved(full));
                }
                let generation = saved.generation();
                match port.set_reminder(id, at).await {
                    Ok(kept) => {
                        saved.changed(generation, &kept.saved);
                        shared.known(session, kept.reminders);
                        Ok(())
                    }
                    Err(error) => {
                        tracing::warn!(%error, "reminder not set");
                        Err(ReminderFailed::Saved(SaveFailed::Refused))
                    }
                }
            }
            .instrument(tracing::info_span!("reminders.set")),
        )
    }

    fn next_reminder(&self) -> Option<Duration> {
        Some(until(self.reminders.next()?, self.scheduled.now()))
    }

    fn give_reminders(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let port = self.port.clone();
        let saved = Arc::clone(&self.saved);
        let scheduled = Arc::clone(&self.scheduled);
        let shared = Arc::clone(&self.reminders);
        let rooms = Arc::clone(&self.rooms);
        let events = Arc::clone(&self.events);
        let session = shared.session();
        Box::pin(
            async move {
                let _turn = saved.turn.lock().await;
                let now = scheduled.now();
                let mut due = shared.due(now);
                if due.is_empty() || shared.session() != session {
                    return;
                }
                match port.take_reminders(now).await {
                    // Dropped, moved or given long ago on another device: not given here.
                    Ok(taken) => {
                        due.retain(|id| taken.due.contains(id));
                        shared.known(session, taken.reminders);
                    }
                    Err(error) => tracing::warn!(%error, "reminders given as last known"),
                }
                shared.were_given(session, now);
                if shared.session() != session {
                    return;
                }
                tracing::info!(reminders = due.len(), "reminding of messages");
                for id in due {
                    let room = rooms.name_of(&id.room_id);
                    events.notify(shared.notice(id, room.as_deref()));
                }
            }
            .instrument(tracing::info_span!("reminders.give")),
        )
    }
}
