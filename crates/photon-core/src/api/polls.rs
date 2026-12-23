//! [`PollsApi`](photon_api) for [`Core`].

use photon_api::EventId;
use photon_api::polls::NewPoll;
use photon_api::polls::PollsApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineError;
use photon_client::EventItem;
use photon_client::EventRef;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Poll;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::MessagesPort;

/// Wait for `asked`, logging why it failed.
async fn answered(
    operation: &'static str,
    asked: BoxFuture<Result<(), ClientPortError>>,
) -> Result<(), TimelineError> {
    asked.await.map_err(|error| {
        tracing::warn!(%error, cause = ?std::error::Error::source(&error), operation, "poll not changed");
        TimelineError::Failed { operation }
    })
}

impl<P> Core<P> {
    /// The message `event` of the open room with its poll, if it is one.
    fn poll(&self, event: &EventId) -> Option<(Box<EventItem>, Poll)> {
        let found = self
            .timeline
            .items()
            .into_iter()
            .find_map(|item| match item.body {
                ItemBody::Event(message)
                    if matches!(&message.event_ref, EventRef::Remote { event_id }
                        if event_id == event.as_str()) =>
                {
                    Some(message)
                }
                _ => None,
            })?;
        let ItemContent::Poll(poll) = &found.content else {
            return None;
        };
        let poll = poll.clone();
        Some((found, poll))
    }
}

impl<P: MessagesPort> PollsApi for Core<P> {
    fn vote(
        &self,
        _: &Session<SignedIn>,
        event: &EventId,
        answer: &str,
    ) -> Option<BoxFuture<Result<(), TimelineError>>> {
        let showing = self.timeline.open()?;
        let (_, poll) = self.poll(event)?;
        let picked = crate::polls::vote_after(&poll, answer)?;
        let asked = self.port.vote_poll(showing.room, event.to_string(), picked);
        Some(Box::pin(
            answered("Voting in the poll", asked).instrument(tracing::info_span!("polls.vote")),
        ))
    }

    fn end_poll(
        &self,
        _: &Session<SignedIn>,
        event: &EventId,
    ) -> Option<BoxFuture<Result<(), TimelineError>>> {
        let showing = self.timeline.open()?;
        let (message, poll) = self.poll(event)?;
        if message.send_state.is_none() || poll.ended {
            return None;
        }
        let asked = self.port.end_poll(showing.room, event.to_string());
        Some(Box::pin(
            answered("Ending the poll", asked).instrument(tracing::info_span!("polls.end")),
        ))
    }

    fn create_poll(
        &self,
        _: &Session<SignedIn>,
        poll: &NewPoll,
    ) -> Option<BoxFuture<Result<(), TimelineError>>> {
        let showing = self.timeline.open()?;
        if !poll.is_ready() {
            return None;
        }
        let asked = self
            .port
            .create_poll(showing.room, crate::polls::poll_to_send(poll));
        Some(Box::pin(
            answered("Starting the poll", asked).instrument(tracing::info_span!("polls.create")),
        ))
    }
}
