//! Who else is in the call, read from the room's call membership state events.
//!
//! Decided overnight, review: the feed reads the memberships sync has stored
//! ([`CallMemberSource`], the account's member watch in the app) and reads again only when sync
//! delivers a membership event or when the first membership it counted expires. Nothing is asked
//! of the homeserver, and nothing runs while nobody joins, leaves or lapses.

use std::time::Duration;

use photon_client::CallMemberWatch;
use photon_matrixrtc::call_lock::{self, CallLock};
use photon_matrixrtc::membership::{Form, Membership, StateEvent, active_members};
use photon_matrixrtc::topic::CallTopic;
use photon_platform::call_media::{ParticipantId, SfuAddress};
use photon_platform::{BoxFuture, MaybeSend, MaybeSync};
use futures_util::future::{Either, select};
use serde_json::Value;

use super::door::{Door, DoorChange, DoorState, Present, changed_content};
use crate::runtime::{sleep, unix_now_ms};

/// Which of a device's joins a membership is. A device that leaves and joins again (a reload,
/// a crash) is the same device with a different epoch.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct JoinEpoch {
    /// When this join was made, in Unix milliseconds. 0 when the membership does not say.
    pub created_ts_ms: u64,
    /// The member id this join was announced under, when sent.
    pub member_id: Option<String>,
}

/// One other device in the call, as its membership stands now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joined {
    pub participant: ParticipantId,
    pub epoch: JoinEpoch,
    /// What its membership says the call is about.
    pub topic: Option<CallTopic>,
    /// Whether the call's lock keeps it and this device apart.
    pub door: Door,
    /// The SFU identities this join may use. Sorted.
    pub identities: Vec<String>,
    /// Its membership says it is sending music (spec 020).
    pub music: bool,
    /// Where this join publishes. `None` when its membership names no SFU.
    pub sfu: Option<SfuAddress>,
}

/// Learns who else is in the call. The real source reads the room's call membership; it is not
/// wired yet (see [`UnwiredCallBuilder`]).
pub trait ParticipantsPort: MaybeSend + MaybeSync {
    /// Resolves with the participants once they differ from `known`: someone joined or left,
    /// a device joined anew, or its SFU identities changed. Stateless, so dropping the future
    /// loses nothing.
    fn changed<'a>(&'a self, known: &'a [Joined]) -> BoxFuture<'a, Vec<Joined>>;

    /// The SFU identities the participants may join under, with whose each is. A client that
    /// joins under a hashed identity (MSC4195) is found only through these. Empty when the
    /// source cannot tell.
    fn identities(&self) -> BoxFuture<'_, Vec<(String, ParticipantId)>> {
        Box::pin(async { Vec::new() })
    }

    /// The call's lock as it stands.
    fn door(&self) -> BoxFuture<'_, DoorState> {
        Box::pin(async { DoorState::default() })
    }

    /// Whether `user_id` is in the call's room, whether or not they are in the call. `false` when
    /// the source cannot tell.
    fn is_in_room<'a>(&'a self, _user_id: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    /// Changes the call's lock for everybody. Resolves once the homeserver took it.
    fn change_door(&self, _change: DoorChange) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("this call cannot be locked".to_owned()) })
    }
}

/// One event as the membership reader wants it. An event missing a field is skipped: the
/// homeserver always sends them, so only a broken one lacks them.
fn state_event(event: &Value) -> Option<StateEvent<'_>> {
    Some(StateEvent {
        event_type: event.get("type")?.as_str()?,
        state_key: event.get("state_key")?.as_str()?,
        sender: event.get("sender")?.as_str()?,
        origin_server_ts: event.get("origin_server_ts")?.as_u64()?,
        content: event.get("content")?,
    })
}

/// Where a feed reads a room's call membership state events, and hears that they changed.
pub trait CallMemberSource: MaybeSend + MaybeSync {
    /// The room's call membership state events, as JSON.
    fn events(&self) -> BoxFuture<'_, Result<Vec<Value>, String>>;

    /// Resolves when the events may have changed. `false` once they never will.
    fn changed(&self) -> BoxFuture<'_, bool>;

    /// Whether `user_id` is joined to the room, as far as this client knows.
    fn is_in_room<'a>(&'a self, _user_id: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    /// Writes the content of the call's lock ([`photon_matrixrtc::call_lock`]).
    fn write_lock(&self, _content: Value) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("the call's lock cannot be written here".to_owned()) })
    }
}

impl<S: CallMemberSource + ?Sized> CallMemberSource for Box<S> {
    fn events(&self) -> BoxFuture<'_, Result<Vec<Value>, String>> {
        (**self).events()
    }

    fn changed(&self) -> BoxFuture<'_, bool> {
        (**self).changed()
    }

    fn is_in_room<'a>(&'a self, user_id: &'a str) -> BoxFuture<'a, bool> {
        (**self).is_in_room(user_id)
    }

    fn write_lock(&self, content: Value) -> BoxFuture<'_, Result<(), String>> {
        (**self).write_lock(content)
    }
}

impl<S: CallMemberSource + ?Sized> CallMemberSource for &S {
    fn events(&self) -> BoxFuture<'_, Result<Vec<Value>, String>> {
        (**self).events()
    }

    fn changed(&self) -> BoxFuture<'_, bool> {
        (**self).changed()
    }

    fn is_in_room<'a>(&'a self, user_id: &'a str) -> BoxFuture<'a, bool> {
        (**self).is_in_room(user_id)
    }

    fn write_lock(&self, content: Value) -> BoxFuture<'_, Result<(), String>> {
        (**self).write_lock(content)
    }
}

impl CallMemberSource for CallMemberWatch {
    fn events(&self) -> BoxFuture<'_, Result<Vec<Value>, String>> {
        Box::pin(async move { Self::events(self).await.map_err(|error| error.to_string()) })
    }

    fn changed(&self) -> BoxFuture<'_, bool> {
        Box::pin(Self::changed(self))
    }

    fn is_in_room<'a>(&'a self, user_id: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(Self::is_in_room(self, user_id))
    }

    fn write_lock(&self, content: Value) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let written = Self::write_lock(self, content).await;
            written.map_err(|error| error.to_string())
        })
    }
}

/// Who else is in the call at one instant, and when the first of them expires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InCall {
    /// Sorted, so two reads of the same room compare equal.
    pub others: Vec<ParticipantId>,
    /// The earliest expiry among `others`, in Unix milliseconds. `None` when none expires.
    pub next_expiry_ms: Option<u64>,
    /// Each SFU identity the others may join under, with whose it is. Sorted.
    pub identities: Vec<(String, ParticipantId)>,
    /// `others` again, each with which of its joins this is and its SFU identities. Same order.
    pub joined: Vec<Joined>,
    /// The call's lock, unless the call is open.
    pub lock: Option<CallLock>,
    /// Everybody in the call, this device too.
    pub present: Vec<Present>,
}

/// The lock among `events`, while it is about the call that the joins of `present` make up.
fn lock_of(events: &[StateEvent<'_>], present: &[Present]) -> Option<CallLock> {
    let lock_type = call_lock::event_type();
    let mut events = events.iter();
    let event = events.find(|event| event.event_type == lock_type && event.state_key.is_empty())?;
    let joins = present.iter().filter_map(|join| join.at_ms).collect();
    CallLock::of(event.content).filter(|lock| lock.is_about(&joins))
}

/// Which join a membership is. A legacy membership keeps its `created_ts` when it is renewed,
/// so a different one is a new join. A sticky membership is sent again with a new timestamp
/// just to stay alive, so only its member id tells a new join.
fn join_epoch(member: &Membership) -> JoinEpoch {
    let created_ts_ms = match member.form {
        Form::Msc3401CallMember | Form::CallMember => member.created_ts_ms,
        Form::Msc4143RtcMember | Form::RtcMember => 0,
    };
    JoinEpoch {
        created_ts_ms,
        member_id: member.member_id.clone(),
    }
}

/// Adds one membership of `participant` to `joined`. A device announced in two forms is one
/// entry, with the later join, the SFU that one names and every identity.
fn add_joined(
    joined: &mut Vec<Joined>,
    participant: &ParticipantId,
    epoch: JoinEpoch,
    identities: &[String],
    music: bool,
    sfu: Option<SfuAddress>,
) {
    if let Some(held) = joined.iter_mut().find(|j| j.participant == *participant) {
        if sfu.is_some() && (held.sfu.is_none() || epoch > held.epoch) {
            held.sfu = sfu;
        }
        held.epoch = std::mem::take(&mut held.epoch).max(epoch);
        held.identities.extend(identities.iter().cloned());
        held.music |= music;
        return;
    }
    joined.push(Joined {
        participant: participant.clone(),
        epoch,
        topic: None,
        door: Door::Open,
        identities: identities.to_vec(),
        music,
        sfu,
    });
}

/// The newest topic of `participant`'s memberships counts.
fn add_topic(joined: &mut [Joined], participant: &ParticipantId, topic: Option<CallTopic>) {
    let held = joined.iter_mut().find(|join| join.participant == *participant);
    if let (Some(topic), Some(held)) = (topic, held)
        && held.topic.as_ref().is_none_or(|held| held.at_ms() < topic.at_ms())
    {
        held.topic = Some(topic);
    }
}

/// The other devices in the call at `now_ms`, from the room's membership state events. `own` is
/// left out.
#[must_use]
pub fn participants_from(events: &[Value], now_ms: u64, own: &ParticipantId) -> InCall {
    let state: Vec<StateEvent<'_>> = events.iter().filter_map(state_event).collect();
    let mut next_expiry_ms = None;
    let mut others = Vec::new();
    let mut identities = Vec::new();
    let mut joined = Vec::new();
    let mut present = Vec::new();
    for member in active_members(&state, now_ms).members {
        let expiry = member.expires_at_ms();
        let backend_identities = member.backend_identities();
        let epoch = join_epoch(&member);
        let sfu = member.sfu_address();
        let Membership {
            user_id,
            device_id,
            music,
            topic,
            ..
        } = member;
        present.push(Present {
            user_id: user_id.clone(),
            at_ms: Some(epoch.created_ts_ms).filter(|at_ms| *at_ms > 0),
        });
        let participant = ParticipantId { user_id, device_id };
        if participant == *own {
            continue;
        }
        add_joined(
            &mut joined,
            &participant,
            epoch,
            &backend_identities,
            music,
            sfu,
        );
        add_topic(&mut joined, &participant, topic);
        identities.extend(
            backend_identities
                .into_iter()
                .map(|identity| (identity, participant.clone())),
        );
        next_expiry_ms = match (next_expiry_ms, expiry) {
            (Some(soonest), Some(expiry)) => Some(u64::min(soonest, expiry)),
            (soonest, expiry) => soonest.or(expiry),
        };
        others.push(participant);
    }
    others.sort_by(|a, b| (&a.user_id, &a.device_id).cmp(&(&b.user_id, &b.device_id)));
    others.dedup();
    identities.sort_by(|a, b| a.0.cmp(&b.0));
    identities.dedup();
    joined.sort_by(|a, b| {
        (&a.participant.user_id, &a.participant.device_id)
            .cmp(&(&b.participant.user_id, &b.participant.device_id))
    });
    for member in &mut joined {
        member.identities.sort();
        member.identities.dedup();
    }
    let lock = lock_of(&state, &present);
    for member in &mut joined {
        member.door = Door::between(lock.as_ref(), &own.user_id, &member.participant.user_id);
    }
    InCall {
        others,
        next_expiry_ms,
        identities,
        joined,
        lock,
        present,
    }
}

/// [`ParticipantsPort`] over the room's call memberships as sync stores them.
///
/// Decided overnight, review: the feed reads again when sync delivers a membership event, and
/// when the first membership it counted expires. The expiry is a deadline set from the events,
/// not a poll: a membership that lapses sends nothing, so without it a member who crashed would
/// stay until the next event.
#[derive(Debug, Clone)]
pub struct SyncParticipants<S> {
    pub source: S,
    /// This device, left out of the answer.
    pub own: ParticipantId,
}

impl<S: CallMemberSource> SyncParticipants<S> {
    /// The others in the call right now.
    ///
    /// # Errors
    /// The source's reason when its events cannot be read.
    pub async fn read(&self) -> Result<InCall, String> {
        let events = self.source.events().await?;
        Ok(participants_from(&events, unix_now_ms(), &self.own))
    }

    /// The others in the call once they differ from `known`. With no `known`, the first read
    /// that succeeds.
    ///
    /// A read that fails waits for the next membership event, or the last deadline it had.
    pub async fn next(&self, known: Option<&[ParticipantId]>) -> Vec<ParticipantId> {
        self.next_of(known, |in_call| in_call.others).await
    }

    /// As [`Self::next`], and also once a device in `known` has joined anew or its SFU
    /// identities differ: a device that left and came back between two reads is the same
    /// device, but it is a new join.
    pub async fn next_joined(&self, known: Option<&[Joined]>) -> Vec<Joined> {
        self.next_of(known, |in_call| in_call.joined).await
    }

    /// What `pick` takes from a read, once it differs from `known`.
    async fn next_of<T: PartialEq + Sync>(
        &self,
        known: Option<&[T]>,
        pick: fn(InCall) -> Vec<T>,
    ) -> Vec<T> {
        let mut warned = false;
        let mut deadline_ms = None;
        loop {
            match self.read().await {
                Ok(in_call) => {
                    let expiry_ms = in_call.next_expiry_ms;
                    let now = pick(in_call);
                    if known != Some(now.as_slice()) {
                        return now;
                    }
                    warned = false;
                    deadline_ms = expiry_ms;
                }
                // Every membership event would otherwise log the same failure.
                Err(error) if !warned => {
                    tracing::warn!(%error, "reading the call participants failed; waiting for the next change");
                    warned = true;
                }
                Err(_) => {}
            }
            self.wait(deadline_ms).await;
        }
    }

    /// Until the source reports a change or `deadline_ms` passes, whichever is first.
    async fn wait(&self, deadline_ms: Option<u64>) {
        let changed = self.source.changed();
        let Some(deadline_ms) = deadline_ms else {
            if !changed.await {
                // Nothing will change and nothing expires: there is never another answer.
                std::future::pending::<()>().await;
            }
            return;
        };
        let until = deadline_ms.saturating_sub(unix_now_ms());
        let expiry = Box::pin(sleep(Duration::from_millis(until)));
        if let Either::Left((false, expiry)) = select(changed, expiry).await {
            expiry.await;
        }
    }
}

impl<S: CallMemberSource> ParticipantsPort for SyncParticipants<S> {
    fn changed<'a>(&'a self, known: &'a [Joined]) -> BoxFuture<'a, Vec<Joined>> {
        Box::pin(self.next_joined(Some(known)))
    }

    fn identities(&self) -> BoxFuture<'_, Vec<(String, ParticipantId)>> {
        Box::pin(async move {
            match self.read().await {
                Ok(in_call) => in_call.identities,
                Err(error) => {
                    tracing::warn!(%error, "reading the members' SFU identities failed");
                    Vec::new()
                }
            }
        })
    }

    fn door(&self) -> BoxFuture<'_, DoorState> {
        Box::pin(async move {
            match self.read().await {
                Ok(now) => DoorState::of(now.lock.as_ref(), &self.own.user_id, &now.joined),
                Err(error) => {
                    tracing::warn!(%error, "reading the call's lock failed");
                    DoorState::default()
                }
            }
        })
    }

    fn is_in_room<'a>(&'a self, user_id: &'a str) -> BoxFuture<'a, bool> {
        self.source.is_in_room(user_id)
    }

    fn change_door(&self, change: DoorChange) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let now = self.read().await?;
            if !now.present.iter().any(|join| join.user_id == self.own.user_id) {
                return Err("this device's own join has not come back yet".to_owned());
            }
            match changed_content(change, now.lock.as_ref(), &now.present) {
                Some(content) => self.source.write_lock(content).await,
                None => Ok(()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::indexing_slicing)]

    use std::io;
    use std::sync::{Arc, Mutex, PoisonError};

    use photon_platform::BoxFuture;
    use serde_json::Value;
    use tracing_subscriber::fmt::MakeWriter;

    use super::*;

    fn device(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    fn epoch(created_ts_ms: u64) -> JoinEpoch {
        JoinEpoch {
            created_ts_ms,
            member_id: None,
        }
    }

    fn at(server: &str) -> SfuAddress {
        SfuAddress {
            service_url: None,
            url: None,
            server_name: server.to_owned(),
        }
    }

    #[test]
    fn a_device_of_another_user_is_a_second_entry() {
        let mut joined = Vec::new();
        add_joined(
            &mut joined,
            &device("@alice:example.org", "DEVICE_A"),
            epoch(1),
            &["alice-sfu".to_owned()],
            false,
            None,
        );
        add_joined(
            &mut joined,
            &device("@bob:example.org", "DEVICE_A"),
            epoch(2),
            &["bob-sfu".to_owned()],
            true,
            None,
        );
        assert_eq!(joined.len(), 2);
        let bob = joined
            .iter()
            .find(|j| j.participant.user_id == "@bob:example.org")
            .expect("bob is listed");
        assert_eq!(bob.identities, vec!["bob-sfu".to_owned()]);
        assert!(bob.music, "bob sends music");
        assert!(!joined[0].music, "alice does not");
    }

    #[test]
    fn a_device_announced_twice_is_one_entry_with_the_later_join() {
        let mut joined = Vec::new();
        let alice = device("@alice:example.org", "DEVICE_A");
        add_joined(
            &mut joined,
            &alice,
            epoch(5),
            &["one".to_owned()],
            false,
            Some(at("one")),
        );
        add_joined(
            &mut joined,
            &alice,
            epoch(9),
            &["two".to_owned()],
            true,
            Some(at("two")),
        );
        assert_eq!(joined.len(), 1);
        assert_eq!(joined[0].epoch.created_ts_ms, 9);
        assert_eq!(joined[0].sfu, Some(at("two")), "the later join says where");
        let older = Some(at("late"));
        add_joined(&mut joined, &alice, epoch(7), &[], false, older);
        add_joined(&mut joined, &alice, epoch(11), &[], false, None);
        assert_eq!(
            joined[0].sfu,
            Some(at("two")),
            "an older join or a silent one does not"
        );
        assert!(joined[0].music, "either announcement says music");
        assert_eq!(
            joined[0].identities,
            vec!["one".to_owned(), "two".to_owned()]
        );
    }

    /// A source whose first reads fail, then succeed with nobody in the call.
    struct FailingThenEmpty {
        failures: Mutex<u32>,
    }

    impl CallMemberSource for FailingThenEmpty {
        fn events(&self) -> BoxFuture<'_, Result<Vec<Value>, String>> {
            let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
            let failed = *failures > 0;
            if failed {
                *failures = failures.saturating_sub(1);
            }
            drop(failures);
            let result = if failed {
                Err("the homeserver is unreachable".to_owned())
            } else {
                Ok(Vec::new())
            };
            Box::pin(async move { result })
        }

        fn changed(&self) -> BoxFuture<'_, bool> {
            Box::pin(async { true })
        }
    }

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Sink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl MakeWriter<'_> for Sink {
        type Writer = Self;

        fn make_writer(&self) -> Self {
            self.clone()
        }
    }

    #[test]
    fn a_run_of_failed_reads_is_warned_about_once() {
        let sink = Sink::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(sink.clone())
            .with_max_level(tracing::Level::WARN)
            .with_ansi(false)
            .finish();
        let participants = SyncParticipants {
            source: FailingThenEmpty {
                failures: Mutex::new(3),
            },
            own: device("@alice:example.org", "DEVICE_A"),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let answer = tracing::subscriber::with_default(subscriber, || {
            runtime.block_on(participants.next_of(None, |in_call| in_call.others))
        });
        assert!(answer.is_empty());
        let text = {
            let bytes = sink.0.lock().unwrap_or_else(PoisonError::into_inner);
            String::from_utf8_lossy(&bytes).into_owned()
        };
        assert_eq!(
            text.matches("reading the call participants failed").count(),
            1,
            "{text}"
        );
    }
}
