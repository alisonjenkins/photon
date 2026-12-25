//! [`PlannedCallsApi`](photon_api) for [`Core`].

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::planned_calls::Attendance;
use photon_api::planned_calls::NewPlannedCall;
use photon_api::planned_calls::NotPlanned;
use photon_api::planned_calls::PlannedCallsApi;
use photon_api::reminders::RemindersApi;
use photon_api::scheduled::SendAt;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineError;
use photon_client::EventItem;
use photon_client::EventRef;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::PlannedCall;
use photon_client::SavedRef;
use tracing::Instrument;

use crate::Core;
use crate::client_port::MessagesPort;
use crate::client_port::RemindersPort;
use crate::planned_calls;

impl<P> Core<P> {
    /// The message `event` of the open room, if it plans a call.
    fn planned_call(&self, event: &EventId) -> Option<Box<EventItem>> {
        self.timeline
            .items()
            .into_iter()
            .find_map(|item| match item.body {
                ItemBody::Event(message)
                    if matches!(&message.event_ref, EventRef::Remote { event_id }
                        if event_id == event.as_str())
                        && matches!(message.content, ItemContent::PlannedCall(_)) =>
                {
                    Some(message)
                }
                _ => None,
            })
    }
}

impl<P: MessagesPort + RemindersPort + Clone + Send + Sync + 'static> PlannedCallsApi for Core<P> {
    fn plan_call(
        &self,
        _: &Session<SignedIn>,
        call: &NewPlannedCall,
    ) -> Result<BoxFuture<Result<(), NotPlanned>>, NotPlanned> {
        let clock = self.scheduled.clock();
        let starts_ms = crate::scheduled::resolve(&call.at, self.scheduled.now(), clock.zone())
            .map_err(NotPlanned::Time)?;
        let showing = self.timeline.open().ok_or(NotPlanned::NotSent)?;
        let plan = PlannedCall {
            title: planned_calls::title(&call.title),
            starts_ms,
            minutes: call.minutes,
        };
        let words = planned_calls::words(&plan, &clock);
        let asked = self.port.plan_call(showing.room, plan, words);
        Ok(Box::pin(
            async move {
                asked.await.map_err(|error| {
                    tracing::warn!(%error, cause = ?std::error::Error::source(&error), "call not planned");
                    NotPlanned::NotSent
                })
            }
            .instrument(tracing::info_span!("planned_calls.plan")),
        ))
    }

    fn answer_planned_call(
        &self,
        session: &Session<SignedIn>,
        event: &EventId,
        answer: Attendance,
    ) -> Option<BoxFuture<Result<(), TimelineError>>> {
        let showing = self.timeline.open()?;
        let message = self.planned_call(event)?;
        let ItemContent::PlannedCall(plan) = &message.content else {
            return None;
        };
        let id = SavedRef {
            room_id: showing.room.clone(),
            event_id: event.to_string(),
        };
        let kept = self.reminders.waits(&id);
        let now = self.scheduled.now();
        let going = planned_calls::will_go(&message.reactions, answer);
        let remind = planned_calls::reminder(plan, going, kept, now).map(|at| {
            let room = RoomId::new(showing.room.as_str());
            self.set_reminder(session, &room, event, at.map(SendAt::At).as_ref())
        });
        // Each waits for the one before, so nobody sees both answers for longer than it takes.
        let asked: Vec<_> = planned_calls::toggles(&message.reactions, answer)
            .into_iter()
            .map(|key| {
                self.port
                    .toggle_reaction(showing.room.clone(), event.to_string(), key.to_owned())
            })
            .collect();
        Some(Box::pin(
            async move {
                for toggled in asked {
                    toggled.await.map_err(|error| {
                        tracing::warn!(%error, cause = ?std::error::Error::source(&error), "planned call not answered");
                        TimelineError::Failed {
                            operation: "Answering the planned call",
                        }
                    })?;
                }
                // The answer is given; a reminder that fails does not make it wrong.
                if let Some(Err(why)) = match remind {
                    Some(remind) => Some(remind.await),
                    None => None,
                } {
                    tracing::warn!(?why, "no reminder set for a planned call");
                }
                Ok(())
            }
            .instrument(tracing::info_span!("planned_calls.answer")),
        ))
    }
}
