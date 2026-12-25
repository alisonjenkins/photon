//! [`ScheduledApi`](photon_api) for [`Core`].

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::Either;
use futures_util::future::select;
use photon_api::DraftId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::scheduled::NotScheduled;
use photon_api::scheduled::ScheduledApi;
use photon_api::scheduled::ScheduledId;
use photon_api::scheduled::ScheduledVm;
use photon_api::scheduled::SendAt;
use photon_api::scheduled::SendChoice;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ScheduledPort;
use crate::commands;
use crate::drafts;
use crate::drafts::DraftStore;
use crate::kept_drafts::KeptDraft;
use crate::kept_drafts::KeptDraftsShared;
use crate::mentions::MentionsShared;
use crate::mentions::room_of;
use crate::replies::ReplyStore;
use crate::runtime::sleep;
use crate::scheduled::ScheduledShared;
use crate::scheduled::Written;
use crate::scheduled::times;
use crate::timeline::outgoing_text;

/// The longest a write may take before it counts as failed.
const WRITE_LIMIT: Duration = Duration::from_secs(5);
/// The longest wait at once. A computer that slept does not count that time as waited, so the
/// clock is looked at again this often.
const LONGEST_WAIT: Duration = Duration::from_mins(1);
/// The shortest wait, as no timer can wait for nothing.
const SHORTEST_WAIT: Duration = Duration::from_millis(50);

/// How long to wait at `now` before looking whether what is due `at` is.
pub(super) fn until(at: u64, now: u64) -> Duration {
    Duration::from_millis(at.saturating_sub(now)).clamp(SHORTEST_WAIT, LONGEST_WAIT)
}

/// Write down what waits. `false` when that failed; an account that signed out needs nothing.
async fn write_down<P: ScheduledPort + Sync>(shared: &ScheduledShared, port: &P, session: u64) -> bool {
    let writing = shared.writing.lock().await;
    let Some(Written(kept)) = shared.written(session) else {
        return true;
    };
    let limit = std::pin::pin!(sleep(WRITE_LIMIT));
    let written = select(port.keep_scheduled(kept), limit).await;
    drop(writing);
    match written {
        Either::Left((Ok(()), _)) => true,
        Either::Left((Err(error), _)) => {
            tracing::warn!(%error, cause = ?std::error::Error::source(&error), "messages to send later not kept");
            false
        }
        Either::Right(_) => {
            tracing::warn!("messages to send later not kept in time");
            false
        }
    }
}

/// Send message `id` now, if it is still there.
async fn send<P: ScheduledPort + Sync>(
    shared: &ScheduledShared,
    port: &P,
    session: u64,
    id: ScheduledId,
    message: &KeptDraft,
) {
    // Written down first: if the app ends half way, the next launch asks rather than sending
    // it twice.
    let kept = write_down(shared, port, session).await;
    if shared.session() != session {
        // Another account may be in use by now, and this is not its message.
        return;
    }
    let sent = kept
        && match (room_of(&message.id()), message.outgoing()) {
            (Some(room), Some(outgoing)) => {
                let outgoing = outgoing_text(room.to_string(), outgoing);
                match port.send_to_room(outgoing).await {
                    Ok(()) => true,
                    Err(error) => {
                        tracing::warn!(%room, %error, cause = ?std::error::Error::source(&error), "a message was not sent at its time");
                        false
                    }
                }
            }
            _ => false,
        };
    if shared.session() == session {
        shared.ended(id, sent);
        write_down(shared, port, session).await;
    }
}

/// Where a message goes when it is not to be sent after all.
pub(super) struct Composer {
    drafts: Arc<DraftStore>,
    kept: Arc<KeptDraftsShared>,
    mentions: Arc<MentionsShared>,
    replies: Arc<ReplyStore>,
}

impl Composer {
    /// Add `text` to what is written for `room`.
    pub(super) fn put_text(&self, room: RoomId, text: &str) {
        self.drafts.add_line(&DraftId::Composer(room), text);
        self.kept.mark(self.drafts.rooms());
    }

    /// Put `message` back in the draft it came from.
    fn put_back(&self, message: &KeptDraft) -> DraftId {
        let id = message.id();
        self.drafts.add_line(&id, &message.text);
        self.mentions.add_picks(&id, message.people());
        if let Some(reply) = message.reply()
            && self.replies.get(&id).is_none()
        {
            self.replies.set(&id, reply);
        }
        self.kept.mark(self.drafts.rooms());
        id
    }
}

impl<P> Core<P> {
    pub(super) fn composer(&self) -> Composer {
        Composer {
            drafts: Arc::clone(&self.drafts),
            kept: Arc::clone(&self.kept_drafts),
            mentions: Arc::clone(&self.mentions),
            replies: Arc::clone(&self.replies),
        }
    }
}

impl<P: ScheduledPort + Clone + Send + Sync + 'static> Core<P> {
    /// Write down what waits, once something changed.
    fn keep_scheduled(&self) -> BoxFuture<()> {
        let shared = Arc::clone(&self.scheduled);
        let port = self.port.clone();
        let session = shared.session();
        Box::pin(
            async move {
                write_down(&shared, &port, session).await;
            }
            .instrument(tracing::info_span!("scheduled.keep")),
        )
    }
}

impl<P: ScheduledPort + Clone + Send + Sync + 'static> ScheduledApi for Core<P> {
    fn scheduled(&self) -> &Observable<ScheduledVm> {
        self.scheduled.vm()
    }

    fn send_choices(&self) -> Vec<SendChoice> {
        times::choices(self.scheduled.now(), &self.scheduled.clock())
    }

    #[tracing::instrument(name = "scheduled.schedule", skip_all)]
    fn schedule(
        &self,
        _: &Session<SignedIn>,
        draft: &DraftId,
        at: &SendAt,
    ) -> Result<BoxFuture<Result<(), NotScheduled>>, NotScheduled> {
        let written = self.drafts.get(draft);
        if written.attachment.is_some() {
            return Err(NotScheduled::HasFile);
        }
        if written.text.trim().is_empty() {
            return Err(NotScheduled::Empty);
        }
        let mentions = self.mentions.outgoing(draft, &written.text);
        if let (Some(room), Some(message)) =
            (room_of(draft), drafts::outgoing(draft, &written.text, mentions))
            && commands::read(&message, room, true).is_some()
        {
            return Err(NotScheduled::Command);
        }
        let shared = Arc::clone(&self.scheduled);
        let at = times::resolve(at, shared.now(), shared.clock().zone())?;
        shared.check_room()?;
        let reply = self.replies.get(draft);
        let people = self.mentions.picks(draft);
        let message = KeptDraft::new(draft, &written.text, reply, people)
            .ok_or(NotScheduled::Empty)?;
        let session = shared.session();
        let id = shared.add(message, at);
        self.drafts.clear(draft);
        self.mentions.forget(draft);
        self.replies.cancel(draft);
        self.mark_drafted_rooms();
        tracing::info!("a message waits to be sent later");
        let port = self.port.clone();
        let composer = self.composer();
        Ok(Box::pin(
            async move {
                if write_down(&shared, &port, session).await {
                    return Ok(());
                }
                // Gone or on its way already: then nothing is lost.
                if let Some(message) = shared.take(id) {
                    composer.put_back(&message);
                    return Err(NotScheduled::NotKept);
                }
                Ok(())
            }
            .instrument(tracing::info_span!("scheduled.keep")),
        ))
    }

    fn read_scheduled(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let shared = Arc::clone(&self.scheduled);
        let session = shared.session();
        let reading = self.port.kept_scheduled();
        Box::pin(
            async move {
                let kept = reading.await.unwrap_or_else(|error| {
                    tracing::warn!(%error, cause = ?std::error::Error::source(&error), "messages to send later not read");
                    None
                });
                shared.was_read(session, kept.as_deref());
            }
            .instrument(tracing::info_span!("scheduled.read_kept")),
        )
    }

    fn next_scheduled(&self) -> Option<Duration> {
        Some(until(self.scheduled.next()?, self.scheduled.now()))
    }

    fn send_due(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let shared = Arc::clone(&self.scheduled);
        let session = shared.session();
        let port = self.port.clone();
        Box::pin(
            async move {
                for id in shared.due() {
                    // One at a time, so that two for the same room go in order.
                    if let Some(message) = shared.begin(id) {
                        send(&shared, &port, session, id, &message).await;
                    }
                }
            }
            .instrument(tracing::info_span!("scheduled.send_due")),
        )
    }

    fn send_scheduled_now(&self, _: &Session<SignedIn>, id: ScheduledId) -> Option<BoxFuture<()>> {
        let shared = Arc::clone(&self.scheduled);
        let session = shared.session();
        let message = shared.begin(id)?;
        let port = self.port.clone();
        Some(Box::pin(
            async move { send(&shared, &port, session, id, &message).await }
                .instrument(tracing::info_span!("scheduled.send_now")),
        ))
    }

    #[tracing::instrument(name = "scheduled.take_back", skip_all)]
    fn take_back_scheduled(
        &self,
        _: &Session<SignedIn>,
        id: ScheduledId,
    ) -> Option<(DraftId, BoxFuture<()>)> {
        let message = self.scheduled.take(id)?;
        let draft = self.composer().put_back(&message);
        Some((draft, self.keep_scheduled()))
    }

    #[tracing::instrument(name = "scheduled.drop", skip_all)]
    fn drop_scheduled(&self, _: &Session<SignedIn>, id: ScheduledId) -> Option<BoxFuture<()>> {
        self.scheduled.take(id)?;
        Some(self.keep_scheduled())
    }
}
