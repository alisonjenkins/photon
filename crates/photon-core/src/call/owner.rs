//! The task of one call: join, capture, subscribe to people as they appear, and apply the
//! user's controls until the call is left (US1, T107 driver).
//!
//! A call runs as one task that owns the [`CallSession`], its [`CallControls`] and a
//! [`ParticipantsPort`]. A front end talks to it by message passing only: an unbounded channel
//! carries [`CallControlRequest`]s in, and a [`CallDetail`] published into the call's
//! [`CallShared`] carries what the call reports out. The detail is only ever replaced whole.
//!
//! What each call is built from is a [`CallBuilder`]. A binary with no homeserver HTTP adapter
//! for calls runs [`UnwiredCallBuilder`], which fails the call with a logged reason.
//!
//! Decided overnight, review: one call at a time. A join request while a call (even a failed
//! one) is still held is ignored with a warning; the user leaves first. A second join would
//! need a second session and two sets of captures, which no spec task asks for.
//!
//! Reconnect: the connected loop wakes every [`TRANSPORT_POLL`] and asks the session whether the
//! media transport reports the SFU connection as ended (`stats().call.state`); if so it feeds the
//! machine `SignallingLost`. While the machine waits out a back-off the loop sleeps until
//! `retry_at` and feeds it a `Tick`. The session's clock is the key exchange's monotonic clock.
//!
//! Decided overnight, review: a reconnect attempt runs inside one call of the loop, so a leave
//! pressed during an attempt takes effect when the attempt ends (the connect has its own timeout).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use photon_api::calls::CamerasHeld;
use photon_matrixrtc::quick_keys;
use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_matrixrtc::peer_word::PeerWord;
use photon_matrixrtc::screen_control::ControlWord;
use photon_matrixrtc::share_mark::ShareMark;
use photon_matrixrtc::watch_word::WatchWord;
use photon_matrixrtc::to_device::{
    ReceivedToDevice, ToDeviceBatch, ToDeviceMessage, ToDevicePort,
};
use photon_platform::call_media::PausedMedia;
use photon_platform::call_media::{
    CallMediaBackend, MissingSfu, ParticipantId, SessionError, SfuAddress, TrackKind, TransportStats,
};
use photon_platform::devices::{AudioDevices, CameraBackend};
use photon_platform::{BoxFuture, MaybeSend};
use futures_channel::mpsc::{Receiver, UnboundedReceiver, UnboundedSender, channel, unbounded};
use futures_util::StreamExt as _;
use futures_util::future::{Either, join5, select};

use super::camera_relief::CameraLimit;
use super::camera_relief::CameraRelief;
use super::connection::ConnectionReader;
use super::connection::Reading;
use super::controls::{
    CallControlRequest, CallControls, ControlsStatus, ShareControl, error_chain,
};
use super::diagnostics::DiagnosticsReporter;
use super::key_asks;
use super::key_delivery::{self, KeyLines, KeySent};
use super::keys::{KeyExchange, KeyState};
use super::members::{CallMembers, Speaking};
use super::mic_muted::MicMuted;
use super::locked_media::LockedMedia;
use super::mute_asks::{self, MuteAsks};
use super::stage::{self, Speakers};
use super::door::DoorState;
use super::taken_out;
use super::watch_together::WatchTogether;
use super::unsupported::UnsupportedNotices;
pub use super::participants::{JoinEpoch, Joined, ParticipantsPort};
use super::remote::{RemoteMedia, visible_tiles};
use super::others_sharing::OthersSharing;
use super::others_sharing::others_sharing;
use super::running_time::CallLength;
use super::screen_control::{self, ControlStatus, ScreenControl};
use super::share_marks::{self, ShareMarks};
use super::session::{CallSession, CallSessionError, MembershipPort};
use super::peer_words::{self, Said, Told};
use super::state::{CallError, CallState, JoiningProgress, ReconnectPhase};
use super::status::{CallDetail, CallStatus};
use super::tiles::tracks_of;
use super::waiting::Waiting;
use super::weak_links::WeakLinks;
use crate::runtime::unix_now_ms;
use crate::calls::CallShared;

#[cfg(feature = "fake")]
pub mod fake;

/// How often the connected call checks whether the media transport lost the SFU. Decided
/// overnight, review: 1 s; the transports expose no push signal, and a poll is one lock and a
/// counter read.
const TRANSPORT_POLL: Duration = Duration::from_secs(1);

/// How often who speaks is looked at while something turns down for them: late, it would cover
/// their first word. One lock and a short list.
const LISTEN: Duration = Duration::from_millis(200);

/// How many messages from the media server may wait for the call's loop.
const WORDS_WAITING: usize = 64;
/// How long after connecting another device of the user's counts as in the call first. One seen
/// later joined after this one, and goes silent itself.
const LOOK_FOR_OWN_DEVICES: Duration = Duration::from_secs(3);

/// Remote tracks the owner subscribes to for each participant it learns of. A screen share is
/// subscribed to only once the user chooses to watch it (see [`super::remote`]).
const SUBSCRIBED_TRACKS: [TrackKind; 2] = [TrackKind::Camera, TrackKind::Microphone];

/// Everything one call runs on.
pub struct CallParts<M, G, S, A, C, X, P, T> {
    pub session: CallSession<M, G, S>,
    pub controls: CallControls<A, C, X>,
    pub participants: P,
    /// The frame key exchange with the other participants (contract section 4).
    pub keys: KeyExchange<T>,
    /// Runs beside the call and is dropped with it: the leave the homeserver holds for this
    /// device ([`HttpMembership::keep_alive`](super::session::HttpMembership::keep_alive)).
    pub keep_alive: BoxFuture<'static, ()>,
}

/// Builds and runs the task of one call. Object safe, so the app picks the implementation once.
pub trait CallBuilder: Send + Sync + 'static {
    /// The call in `room_id`, until it is left. `requests` carries the user's controls and
    /// `status` receives what the call reports.
    fn run(
        &self,
        room_id: String,
        requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()>;
}

/// Runs a call: join, start capture, subscribe to participants as they appear, apply controls
/// until the call is left.
pub async fn run_call<M, G, S, A, C, X, P, T>(
    mut parts: CallParts<M, G, S, A, C, X, P, T>,
    room_id: String,
    requests: UnboundedReceiver<CallControlRequest>,
    status: Arc<CallShared>,
) where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
    A: AudioDevices,
    C: CameraBackend,
    X: ShareControl<M, G, S>,
    P: ParticipantsPort,
    T: ToDevicePort + MaybeSend,
{
    let keep_alive = std::mem::replace(&mut parts.keep_alive, Box::pin(std::future::pending()));
    let (tell, told) = unbounded();
    let telling =
        peer_words::send_all(Arc::clone(&parts.keys.port), Arc::clone(&parts.keys.clock), told);
    let (act, acts) = unbounded();
    let acting = screen_control::send_acts(
        Arc::clone(&parts.keys.port),
        Arc::clone(&parts.keys.clock),
        room_id.clone(),
        acts,
    );
    let control = ScreenControl::new(room_id.clone(), tell.clone(), act);
    let (lines, sending_keys) =
        key_delivery::start(Arc::clone(&parts.keys.port), Arc::clone(&parts.keys.clock));
    let (ask, asks) = unbounded();
    let asking = key_asks::send_all(Arc::clone(&parts.keys.port), Arc::clone(&parts.keys.clock), asks);
    let beside = Box::pin(join5(keep_alive, telling, acting, sending_keys, asking));
    let call = Box::pin(drive_call(
        parts, room_id, requests, status, tell, ask, control, lines,
    ));
    if let Either::Right((_, call)) = select(call, beside).await {
        call.await;
    }
}

// One loop over what the connected call can hear; splitting it would only move the arms.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
async fn drive_call<M, G, S, A, C, X, P, T>(
    parts: CallParts<M, G, S, A, C, X, P, T>,
    room_id: String,
    mut requests: UnboundedReceiver<CallControlRequest>,
    status: Arc<CallShared>,
    tell: UnboundedSender<ToDeviceMessage>,
    ask: UnboundedSender<ToDeviceBatch>,
    control: ScreenControl,
    lines: KeyLines,
) where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
    A: AudioDevices,
    C: CameraBackend,
    X: ShareControl<M, G, S>,
    P: ParticipantsPort,
    T: ToDevicePort + MaybeSend,
{
    let CallParts {
        mut session,
        mut controls,
        participants,
        keys,
        keep_alive: _,
    } = parts;
    let own = keys.own.clone();
    let quality = status.video_quality();
    session.follow_quality(Arc::clone(&quality));
    let KeyLines { queue, mut sent } = lines;
    let (incoming, mut keys) = keys.split(queue);
    let mut incoming = Some(incoming);
    keys.tag(session.call_id().clone());
    let (heard_words, mut words) = channel(WORDS_WAITING);
    let heard_words = Mutex::new(heard_words);
    session.hear_words(Arc::new(move |heard| {
        // Lost when there is no room for it: a key in it comes from the homeserver as well.
        let _ = heard_words
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_send(heard);
    }));
    // The camera senders the last report drew tiles for, so a tick spots a change since then.
    let shown_cameras = Mutex::new(None);
    // The others' tracks that cannot be shown, gathered from the media on each tick.
    let unsupported = Mutex::new(UnsupportedNotices::default());
    // The others sending music, as their memberships last said.
    let music = Mutex::new(Vec::<String>::new());
    // Whose shares this device watches, as they were told, and who watches its own.
    let mut told_sharers = Told::new(PeerWord::Watching);
    let watchers = Mutex::new(Said::new(PeerWord::Watching));
    // Whom this device told that it is deafened, and who said so of themselves.
    let mut told_deafened = Told::new(PeerWord::Deafened);
    let deafened = Mutex::new(Said::new(PeerWord::Deafened));
    // This device was silenced because its user is in the call on another one as well.
    let second_device = AtomicBool::new(false);
    let mut look_for_own_until = None;
    // The keys of those who send are asked for once, when it is first known who is there.
    let mut asked_for_keys = false;
    let mute_asks = Mutex::new(MuteAsks::default());
    let told_to_leave = Mutex::new(None);
    let together = Mutex::new(WatchTogether::new(room_id.clone(), own.clone()));
    let door = Mutex::new(DoorState::default());
    let length = Mutex::new(CallLength::default());
    let not_there = Mutex::new(Vec::<String>::new());
    let marks = Mutex::new(ShareMarks::default());
    let control = Mutex::new(control);
    let report = |session: &CallSession<M, G, S>, controls: &CallControls<A, C, X>| {
        *shown_cameras.lock().unwrap_or_else(PoisonError::into_inner) = camera_senders(session);
        let (controls, members) = (controls.status(), members_of(session, &own));
        let mic_muted = MicMuted::of(
            &members,
            session.microphone_senders().as_deref(),
            controls.microphone_live,
        );
        let share_watchers = {
            let mut watchers = watchers.lock().unwrap_or_else(PoisonError::into_inner);
            if !controls.screen_live {
                watchers.clear();
            }
            watchers.on_any_device(&members.others)
        };
        let deafened = deafened
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .on_every_device(&members.others);
        if !controls.deafened {
            second_device.store(false, Ordering::Relaxed);
        }
        let mute_asks = {
            let mut asks = mute_asks.lock().unwrap_or_else(PoisonError::into_inner);
            if !controls.microphone_live {
                asks.clear();
            }
            asks.users(&members.others)
        };
        status.publish_detail(CallDetail {
            second_device: second_device.load(Ordering::Relaxed),
            call: CallStatus {
                room_id: Some(room_id.clone()),
                state: session.shown_state(),
                participants: distinct_participants(session),
            },
            controls,
            tiles: visible_tiles(tracks_of(session, &own), session.playback()),
            members,
            speaking: Speaking::new(session.active_speakers()),
            weak_links: WeakLinks::new(session.weak_links()),
            mic_muted,
            music: music_of(
                &music.lock().unwrap_or_else(PoisonError::into_inner),
                &own,
                status.voice().voice().music(),
            ),
            remote: others_sharing(session, &own).shown(session.playback()),
            cameras_held: session.cameras_held(),
            share_watchers,
            share_marks: marks.lock().unwrap_or_else(PoisonError::into_inner).shown(),
            control: control.lock().unwrap_or_else(PoisonError::into_inner).status(),
            topic: status.topic().shown(),
            unsupported: unsupported
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            paused: session.paused_media(),
            deafened,
            mute_asks,
            door: door.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            told_to_leave: told_to_leave
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            together: together.lock().unwrap_or_else(PoisonError::into_inner).status(),
            not_there: not_there
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            missing_sfus: session.missing_sfus(),
            minutes: length
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .minutes(unix_now_ms()),
        });
    };
    status.topic().reset();
    status.publish_detail(joining(&room_id));

    join_and_begin(&mut session, &mut controls, &keys, &room_id).await;
    report(&session, &controls);

    let (mut known, mut diagnostics) =
        (Vec::<ParticipantId>::new(), DiagnosticsReporter::default());
    let mut connection = 
        ConnectionReader::new(Arc::clone(status.connection()), own.user_id.clone());
    let mut waiting = Waiting::default();
    // `known` with each device's join, so a device that left and came back is told apart.
    let mut joined = Vec::<Joined>::new();
    let mut watch = ParticipantsWatch::new(&participants);
    let mut speakers = Speakers::default();
    let mut speaking = Speaking::default();
    let mut weak_links = WeakLinks::default();
    let mut camera_relief = CameraRelief::default();
    let mut camera_limit = CameraLimit::AsShown;
    let mut microphones = None;
    let mut sharing = OthersSharing::default();
    let mut missing = Vec::new();
    let mut paused = Vec::new();
    // When the loop last did what it does every second.
    let mut ticked = keys.now();
    loop {
        let waiting_until = match session.state() {
            CallState::Reconnecting {
                phase: ReconnectPhase::Waiting { retry_at },
                ..
            } => Some(*retry_at),
            _ => session.join_waits(),
        };
        let connected = matches!(session.state(), CallState::Connected);
        if !connected {
            ticked = keys.now();
        }
        keys.follow_sending(&session, controls.sends());
        for packet in keys.take_words() {
            if !session.send_words(&packet) {
                tracing::info!("a call key goes through the homeserver only");
            }
        }
        if let Some(message) = keys.tell_public_key() {
            // The receiver lives as long as this call.
            let _ = ask.unbounded_send(message);
        }
        retry_resubscribes(&mut session, &known, &mut waiting, keys.now());
        if session.limit_cameras(quality.low_bandwidth(), camera_limit) {
            report(&session, &controls);
        }
        if connected {
            let (words, changed) = together
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .look(&known, keys.now());
            for message in words {
                // The receiver lives as long as this call.
                let _ = tell.unbounded_send(message);
            }
            if changed {
                report(&session, &controls);
            }
            let hidden_from: &[_] = if session.deafened() { &known } else { &[] };
            let sharers = watched_sharers(&session, &own);
            let words = told_sharers.update(&room_id, &sharers, &known);
            for message in words.into_iter().chain(told_deafened.update(&room_id, hidden_from, &known)) {
                // The receiver lives as long as this call.
                let _ = tell.unbounded_send(message);
            }
            let changed = control.lock().unwrap_or_else(PoisonError::into_inner).tick(
                controls.screen_input().as_ref(),
                &known,
                &sharers,
                keys.now(),
            );
            if changed {
                report(&session, &controls);
            }
        } else {
            control.lock().unwrap_or_else(PoisonError::into_inner).cut_off();
            told_sharers.tell_again();
            told_deafened.tell_again();
        }
        let request = if let Some(retry_at) = waiting_until {
            if let Some(request) = wait_back_off(&mut requests, &keys, retry_at).await {
                request
            } else if session.join_waits().is_some() {
                join_and_begin(&mut session, &mut controls, &keys, &room_id).await;
                report(&session, &controls);
                continue;
            } else {
                if let Err(error) = session.tick(keys.now()).await {
                    tracing::warn!(%error, "reconnect attempt could not start");
                }
                controls.end_share_if_not_restored(&mut session).await;
                report(&session, &controls);
                continue;
            }
        } else if connected {
            let look_until = *look_for_own_until
                .get_or_insert_with(|| keys.now().saturating_add(LOOK_FOR_OWN_DEVICES));
            let heard = {
                let next = hear(
                    &mut requests,
                    &mut watch,
                    &joined,
                    &mut incoming,
                    &mut sent,
                    &mut words,
                    // A choice made is acted on at once, as part of the regular work.
                    async {
                        let due = Box::pin(until_tick(&keys, ticked));
                        select(due, Box::pin(controls.screen_picked())).await;
                    },
                );
                let mut next = Box::pin(next);
                loop {
                    if !status.listens_closely() {
                        break next.await;
                    }
                    match select(next, keys.wait(LISTEN)).await {
                        Either::Left((heard, _)) => break heard,
                        // The tick reads who speaks and tells it.
                        Either::Right(_) if speech_moved(&session, &speaking) => break Heard::Tick,
                        Either::Right(((), waiting)) => next = waiting,
                    }
                }
            };
            match heard {
                Heard::Request(request) => request,
                Heard::Participants(now_joined) => {
                    let now_in_call = forget_rejoined(
                        &mut session,
                        &mut known,
                        &mut waiting,
                        &joined,
                        &now_joined,
                    );
                    let anew = came_back(&joined, &now_joined);
                    for participant in &anew {
                        told_sharers.forget(participant);
                        told_deafened.forget(participant);
                    }
                    let let_in = let_in(&joined, &now_joined);
                    joined = now_joined;
                    see_door(&participants, &door).await;
                    status.topic().heard(&inside(&joined), &own, unix_now_ms());
                    *music.lock().unwrap_or_else(PoisonError::into_inner) = joined
                        .iter()
                        .filter(|join| join.music)
                        .map(|join| join.participant.user_id.clone())
                        .collect();
                    unsupported
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .retain_present(&now_in_call);
                    for said in [&watchers, &deafened] {
                        said.lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .read(&now_in_call, &anew);
                    }
                    let beside = now_in_call.iter().any(|other| other.user_id == own.user_id);
                    if !beside {
                        second_device.store(false, Ordering::Relaxed);
                    } else if keys.now() < look_until && !controls.status().deafened {
                        tracing::info!("silent: the user is in the call on another device");
                        if let Err(error) = controls.set_deafened(&mut session, true).await {
                            tracing::warn!(error = %error_chain(&error), "the microphone stays on");
                        }
                        second_device.store(true, Ordering::Relaxed);
                    }
                    session.set_participant_identities(participants.identities().await);
                    session.set_participant_sfus(sfus_of(&inside(&joined)));
                    keys.follow_participants(&session, &now_in_call);
                    if !std::mem::replace(&mut asked_for_keys, true)
                        && let Some(mut asks) =
                            key_asks::ask(&room_id, &now_in_call, &senders_of(&session))
                    {
                        keys.introduce(&mut asks);
                        // The receiver lives as long as this call.
                        let _ = ask.unbounded_send(asks);
                    }
                    let before = known.clone();
                    subscribe_new(
                        &mut session,
                        &mut known,
                        &mut waiting,
                        now_in_call,
                        keys.now(),
                    )
                    .await;
                    report(&session, &controls);
                    keys.participants_let_in(&before, &known, &let_in);
                    continue;
                }
                Heard::Key(Some(event)) => {
                    if event.event_type == ControlWord::event_type() {
                        // Nobody sees the screen while the call is cut off.
                        let input = connected.then(|| controls.screen_input()).flatten();
                        let changed = control
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .heard(&event, &known, input.as_ref(), keys.now());
                        if changed {
                            report(&session, &controls);
                        }
                        continue;
                    }
                    if event.event_type == quick_keys::event_type() {
                        keys.learn_public_key(&event);
                        continue;
                    }
                    if event.event_type == ShareMark::event_type() {
                        let shows = marks
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .heard(&event, &known, keys.now());
                        if shows {
                            report(&session, &controls);
                        }
                        continue;
                    }
                    let said = match PeerWord::of(&event.event_type) {
                        Some(PeerWord::Watching) => &watchers,
                        Some(PeerWord::Deafened) => &deafened,
                        Some(PeerWord::AsksToMute) => {
                            let more = mute_asks
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .heard(&event, &known, keys.now());
                            if more {
                                report(&session, &controls);
                            }
                            continue;
                        }
                        Some(PeerWord::AsksForKey) => {
                            let locked = door.lock().unwrap_or_else(PoisonError::into_inner).locked;
                            // Who waits at the door of a locked call is told apart only by the
                            // memberships, so their news is waited for.
                            if !locked
                                && PeerWord::AsksForKey.holds(&event.content) == Some(true)
                                && participants.is_in_room(&event.user_id).await
                            {
                                keys.learn_public_key(&event);
                                keys.asked_by(&ParticipantId {
                                    user_id: event.user_id,
                                    device_id: event.device_id,
                                });
                            }
                            continue;
                        }
                        Some(PeerWord::TakesOut) => {
                            if taken_out::is_said(&event, &room_id, &known) {
                                *told_to_leave.lock().unwrap_or_else(PoisonError::into_inner) =
                                    Some(event.user_id);
                                report(&session, &controls);
                            }
                            continue;
                        }
                        None if event.event_type == WatchWord::event_type() => {
                            let changed = together
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .heard(&event, &known, keys.now());
                            if changed {
                                report(&session, &controls);
                            }
                            continue;
                        }
                        None => {
                            keys.received(&session, &event);
                            continue;
                        }
                    };
                    let changed = said
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .heard(&event);
                    if changed {
                        report(&session, &controls);
                    }
                    continue;
                }
                Heard::Words(words) => {
                    keys.heard_words(&session, &words);
                    continue;
                }
                Heard::KeySent(sent) => {
                    keys.sent(&sent);
                    continue;
                }
                Heard::Key(None) => {
                    tracing::warn!("the call key feed ended; no more keys will arrive");
                    incoming = None;
                    continue;
                }
                Heard::Tick => {
                    ticked = keys.now();
                    tick_media(&session, &controls, &mut keys, &mut diagnostics);
                    connection.follow(keys.now(), || reading_of(&session));
                    keys.retry_unsent();
                    keys.look_for_askers();
                    status.topic().tick(unix_now_ms());
                    session.renew_membership(keys.now()).await;
                    session.hear_first(&status.heard_first(), &speakers, &known, keys.now());
                    let mut changed = speakers_changed(&session, &mut speaking);
                    changed |= weak_links.follow(&session);
                    camera_limit = if quality.adapts_cameras() {
                        let others = distinct_participants(&session);
                        camera_relief.follow(
                            &session.transport_stats().inbound,
                            others,
                            &weak_links,
                            keys.now(),
                        )
                    } else {
                        camera_relief = CameraRelief::default();
                        CameraLimit::AsShown
                    };
                    changed |= microphones_changed(&session, &mut microphones);
                    changed |= drop_left_sfu(&mut session, &known, &mut waiting, keys.now());
                    changed |= retry_waiting(&mut session, &mut waiting, keys.now()).await;
                    changed |= not_there_changed(&session, &own, &waiting, &not_there);
                    changed |= controls.end_share_if_gone(&mut session).await;
                    changed |= controls.start_screen_share_if_picked(&mut session).await;
                    changed |= controls.start_stream_share_if_ready(&mut session).await;
                    changed |= controls.follow_share_audio(keys.now()).await;
                    // Only used while the own microphone is muted, so these are the others.
                    let others_talking = !session.active_speakers().is_empty();
                    changed |= controls
                        .overhear(status.overhears_muted(), others_talking)
                        .await;
                    let upstream = status.voice().upstream().is_some();
                    changed |= controls.check_microphone(upstream, keys.now());
                    changed |= controls.check_noise(status.voice());
                    changed |= sharers_changed(&mut session, &own, &mut sharing);
                    changed |= cameras_changed(&session, &shown_cameras);
                    changed |= missing_changed(&session, &mut missing);
                    changed |= paused_changed(&session, &mut paused);
                    changed |= marks
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .fade(keys.now());
                    changed |= length_changed(&length, &joined, &members_of(&session, &own));
                    changed |= notices_changed(&session, &unsupported);
                    changed |= session.end_due_preview(keys.now());
                    if changed {
                        report(&session, &controls);
                    }
                    let shown = session.shown_state();
                    if reconnect_if_lost(&mut session, keys.now()).await {
                        controls.end_share_if_not_restored(&mut session).await;
                        report(&session, &controls);
                    } else if session.shown_state() != shown {
                        report(&session, &controls);
                    }
                    continue;
                }
            }
        } else {
            requests.next().await
        };
        let Some(request) = request else {
            // Bevy dropped its end: the app is closing. Release the call properly.
            diagnostics.finish(&call_stats(&session, &controls));
            if let Err(error) = controls.leave(&mut session, keys.now()).await {
                tracing::warn!(%error, "leaving at shutdown failed");
            }
            report(&session, &controls);
            return;
        };
        if let CallControlRequest::SetTopic(text) = &request {
            // The next tick sends the membership again with it.
            status.topic().set(text, unix_now_ms());
            report(&session, &controls);
            continue;
        }
        if let CallControlRequest::ChangeDoor(change) = &request {
            let changing = participants.change_door(change.clone());
            let done = match select(changing, keys.wait(DOOR_PATIENCE)).await {
                Either::Left((done, _)) => done,
                Either::Right(((), _)) => Err("the homeserver took too long".to_owned()),
            };
            // With nobody else in the call, nothing else would tell of it.
            see_door(&participants, &door).await;
            if let Err(error) = done {
                tracing::warn!(%error, "the call's lock was not changed");
                door.lock().unwrap_or_else(PoisonError::into_inner).refused = true;
            }
            report(&session, &controls);
            continue;
        }
        if let CallControlRequest::ControlScreen(wanted) = request {
            let changed = control.lock().unwrap_or_else(PoisonError::into_inner).apply(
                wanted,
                controls.screen_input().as_ref(),
                unix_now_ms(),
                keys.now(),
            );
            if changed {
                report(&session, &controls);
            }
            continue;
        }
        if let CallControlRequest::MarkShare(mark) = &request {
            let shows = marks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .drew(&own.user_id, mark.clone(), keys.now());
            if shows {
                for message in share_marks::messages(&room_id, mark, &known) {
                    // The receiver lives as long as this call.
                    let _ = tell.unbounded_send(message);
                }
                report(&session, &controls);
            }
            continue;
        }
        if request == CallControlRequest::NetworkChanged {
            tracing::info!(state = session.state().name(), "the network changed");
            if session.join_waits().is_some() {
                join_and_begin(&mut session, &mut controls, &keys, &room_id).await;
                report(&session, &controls);
                continue;
            }
            if let Err(error) = session.network_changed(keys.now()).await {
                tracing::warn!(%error, "reconnecting on the new network could not start");
            }
            controls.end_share_if_not_restored(&mut session).await;
            report(&session, &controls);
            continue;
        }
        if let CallControlRequest::AskToMute { user_id } = &request {
            for message in mute_asks::ask(&room_id, user_id, &known) {
                let _ = tell.unbounded_send(message);
            }
            continue;
        }
        if let CallControlRequest::SetSpeakers(now) = request {
            speakers = now;
            session.hear_first(&status.heard_first(), &speakers, &known, keys.now());
            if !speakers.hears(&own.user_id) {
                send_nothing(&mut session, &mut controls, keys.now()).await;
            }
            report(&session, &controls);
            continue;
        }
        if let CallControlRequest::TakeOut { user_id } = &request {
            for message in taken_out::words(&room_id, user_id, &known) {
                let _ = tell.unbounded_send(message);
            }
            continue;
        }
        if let CallControlRequest::WatchTogether(wants) = request {
            let words = together
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .apply(wants, &known, keys.now());
            for message in words {
                let _ = tell.unbounded_send(message);
            }
            report(&session, &controls);
            continue;
        }
        if request == CallControlRequest::DismissMuteAsks {
            mute_asks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .dismiss(keys.now());
        }
        let leaving = request == CallControlRequest::Leave;
        if leaving {
            diagnostics.finish(&call_stats(&session, &controls));
        }
        if stage::sends_something(&request) || request == CallControlRequest::SetDeafened(false) {
            // Before the device opens, so the key is there by the first word.
            keys.follow_sending(&session, true);
        }
        match controls.apply(&mut session, request, keys.now()).await {
            Ok(Some(left)) => {
                for failure in &left.failures {
                    tracing::warn!(step = ?failure.step, reason = %failure.reason, "leave cleanup failed");
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(error = %error_chain(&error), "call control failed"),
        }
        if !leaving && !speakers.hears(&own.user_id) {
            // Hearing the others again puts the microphone back as it was, for one.
            send_nothing(&mut session, &mut controls, keys.now()).await;
        }
        report(&session, &controls);
        if leaving {
            return;
        }
    }
}

/// Stop all this device sends, as the stage leaves its user to listen.
async fn send_nothing<M, G, S, A, C, X>(
    session: &mut CallSession<M, G, S>,
    controls: &mut CallControls<A, C, X>,
    now: Duration,
) where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
    A: AudioDevices,
    C: CameraBackend,
    X: ShareControl<M, G, S>,
{
    for stop in stage::stops(&controls.status()) {
        if let Err(error) = controls.apply(session, stop, now).await {
            tracing::warn!(error = %error_chain(&error), "something is still sent");
        }
    }
}

/// The connected call's periodic work that needs no await: key switch, media binding and
/// the diagnostics line. Not async so the controls are never held across a suspension.
fn tick_media<M, G, S, A, C, X>(
    session: &CallSession<M, G, S>,
    controls: &CallControls<A, C, X>,
    keys: &mut KeyState,
    diagnostics: &mut DiagnosticsReporter,
) where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
    A: AudioDevices,
    C: CameraBackend,
    X: ShareControl<M, G, S>,
{
    keys.switch_if_due(session);
    controls.sync_media(session);
    diagnostics.tick(keys.now(), || call_stats(session, controls));
}

/// The devices that send sound or a picture now, as the media server says.
fn senders_of<M, G, S>(session: &CallSession<M, G, S>) -> Vec<ParticipantId>
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let mut senders = session.microphone_senders().unwrap_or_default();
    senders.extend(session.camera_senders().unwrap_or_default());
    senders.extend(session.screen_sharers());
    senders.extend(session.sound_sharers());
    senders
}

/// How the tracks of the call travel now, for the person whose connection is shown.
fn reading_of<M, G, S>(session: &CallSession<M, G, S>) -> Reading
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let stats = session.transport_stats();
    Reading {
        inbound: stats.inbound,
        outbound: stats.outbound_links,
        cameras: session.camera_senders(),
        microphones: session.microphone_senders(),
    }
}

/// What the call's diagnostics line reports: the transport's counters and the media
/// pipeline's own.
/// The devices whose screen share is watched here.
fn watched_sharers<M, G, S>(
    session: &CallSession<M, G, S>,
    own: &ParticipantId,
) -> Vec<ParticipantId>
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    if session.playback().watching().next().is_none() {
        return Vec::new();
    }
    let mut sharers = session.screen_sharers();
    sharers.retain(|sharer| sharer != own && session.playback().is_watching(&sharer.user_id));
    sharers
}

/// Refreshes `last` from the media, forgets watched shares that ended, and says whether who
/// is sharing differs.
fn sharers_changed<M, G, S>(
    session: &mut CallSession<M, G, S>,
    own: &ParticipantId,
    last: &mut OthersSharing,
) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let forgot = session.forget_ended_shares();
    let now = others_sharing(session, own);
    if now == *last {
        return forgot;
    }
    tracing::info!(sharing = ?now, "remote screen sharers changed");
    *last = now;
    true
}

/// Refreshes `last` from the media and says whether it differs: another homeserver's media
/// server was lost, or came back.
fn missing_changed<M, G, S>(session: &CallSession<M, G, S>, last: &mut Vec<MissingSfu>) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let now = session.missing_sfus();
    if now == *last {
        return false;
    }
    let servers: Vec<&str> = now.iter().map(|sfu| sfu.server_name.as_str()).collect();
    tracing::info!(?servers, "the media servers the call cannot join changed");
    *last = now;
    true
}

/// Refreshes `last` and says whether it differs: who has a membership in the call but is not in
/// it, see [`CallDetail::not_there`]. Nobody, while a media server they may be on is not joined.
fn not_there_changed<M, G, S>(
    session: &CallSession<M, G, S>,
    own: &ParticipantId,
    waiting: &Waiting,
    last: &Mutex<Vec<String>>,
) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let mut now = Vec::new();
    if session.missing_sfus().is_empty() {
        let members = members_of(session, own);
        now = waiting.not_there().into_iter().map(|device| device.user_id).collect();
        now.dedup();
        now.retain(|user| {
            *user != own.user_id && members.others.iter().all(|other| other.user_id != *user)
        });
    }
    let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
    if now == *last {
        return false;
    }
    tracing::info!(people = ?now, "who has a membership in the call but is not in it changed");
    *last = now;
    true
}

/// Whether who sends a camera differs from what the last report drew, so a camera turned off
/// or on changes the tiles.
fn cameras_changed<M, G, S>(
    session: &CallSession<M, G, S>,
    shown: &Mutex<Option<Vec<ParticipantId>>>,
) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let now = camera_senders(session);
    if now == *shown.lock().unwrap_or_else(PoisonError::into_inner) {
        return false;
    }
    tracing::info!(cameras = ?now, "remote camera senders changed");
    true
}

/// Who is sending an unmuted camera, in a stable order so two readings compare equal.
fn camera_senders<M, G, S>(session: &CallSession<M, G, S>) -> Option<Vec<ParticipantId>>
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let mut now = session.camera_senders();
    if let Some(senders) = now.as_mut() {
        senders.sort_by(|a, b| (&a.user_id, &a.device_id).cmp(&(&b.user_id, &b.device_id)));
    }
    now
}

/// Refreshes `last` from who the media hears sending a microphone, and says whether it
/// differs: someone muted or unmuted. The SFU pushes each mute to the media as it happens;
/// this picks it up on the connected loop's next wake.
fn microphones_changed<M, G, S>(
    session: &CallSession<M, G, S>,
    last: &mut Option<Vec<ParticipantId>>,
) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let mut now = session.microphone_senders();
    if let Some(senders) = now.as_mut() {
        senders.sort_by(|a, b| (&a.user_id, &a.device_id).cmp(&(&b.user_id, &b.device_id)));
    }
    if now == *last {
        return false;
    }
    tracing::debug!(
        senders = now.as_ref().map(Vec::len),
        "remote microphone senders changed"
    );
    *last = now;
    true
}

/// Whether others than in `last` speak now.
fn speech_moved<M, G, S>(session: &CallSession<M, G, S>, last: &Speaking) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    Speaking::new(session.active_speakers()) != *last
}

/// Refreshes `last` from the media and says whether it differs, logging each change once.
fn speakers_changed<M, G, S>(session: &CallSession<M, G, S>, last: &mut Speaking) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let now = Speaking::new(session.active_speakers());
    if now == *last {
        return false;
    }
    let users: Vec<&str> = now
        .participants()
        .iter()
        .map(|speaker| speaker.user_id.as_str())
        .collect();
    tracing::debug!(count = users.len(), ?users, "active speakers changed");
    *last = now;
    true
}

fn call_stats<M, G, S, A, C, X>(
    session: &CallSession<M, G, S>,
    controls: &CallControls<A, C, X>,
) -> TransportStats
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
    A: AudioDevices,
    C: CameraBackend,
    X: ShareControl<M, G, S>,
{
    let mut stats = session.transport_stats();
    controls.add_media_stats(&mut stats);
    stats
}

/// Joins, then starts local capture. A failed join leaves the session `Failed`; the user leaves
/// to clean up and try again.
async fn join_and_begin<M, G, S, A, C, X>(
    session: &mut CallSession<M, G, S>,
    controls: &mut CallControls<A, C, X>,
    keys: &KeyState,
    room_id: &str,
) where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
    A: AudioDevices,
    C: CameraBackend,
    X: ShareControl<M, G, S>,
{
    // Our key goes on the media session between the SFU connect and the first publish.
    keys.seed_own(session);
    match session.join(keys.now()).await {
        Ok(joined) => {
            for (track, error) in &joined.publish_failed {
                tracing::warn!(?track, %error, "call continues without a local track");
            }
            if let Err(error) = controls.begin(session).await {
                tracing::warn!(error = %error_chain(&error), "starting local capture failed; call continues");
            }
        }
        Err(error) => tracing::warn!(%error, %room_id, "joining the call failed"),
    }
}

/// Waits for a control request or for the reconnect back-off to end. `Some(request)` is a
/// request (`None` inside: Bevy hung up); `None` is the end of the back-off.
async fn wait_back_off(
    requests: &mut UnboundedReceiver<CallControlRequest>,
    keys: &KeyState,
    retry_at: Duration,
) -> Option<Option<CallControlRequest>> {
    let back_off = keys.wait(retry_at.saturating_sub(keys.now()));
    match select(Box::pin(requests.next()), back_off).await {
        Either::Left((request, _)) => Some(request),
        Either::Right(((), _)) => None,
    }
}

/// Starts a reconnect when the connection to the SFU is gone for good. `true` when it did.
async fn reconnect_if_lost<M, G, S>(session: &mut CallSession<M, G, S>, now: Duration) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    if !session.connection_lost(now) {
        return false;
    }
    tracing::warn!("the media transport lost the SFU; reconnecting");
    if let Err(error) = session.signalling_lost(now).await {
        tracing::warn!(%error, "reconnecting could not start");
    }
    true
}

/// What the connected call heard first.
enum Heard {
    Request(Option<CallControlRequest>),
    Participants(Vec<Joined>),
    Key(Option<ReceivedToDevice>),
    /// One of this device's key sends is over.
    KeySent(KeySent),
    /// Somebody said something over the media server.
    Words(Vec<u8>),
    Tick,
}

/// Waits for the participants to change across many turns of the call's loop. Reading who is in
/// a large call can take longer than one turn, and started anew each time it would never end.
struct ParticipantsWatch<'a, P> {
    participants: &'a P,
    change: Option<BoxFuture<'a, Vec<Joined>>>,
}

impl<'a, P: ParticipantsPort> ParticipantsWatch<'a, P> {
    const fn new(participants: &'a P) -> Self {
        Self {
            participants,
            change: None,
        }
    }

    /// The participants once they differ from `known`, which has to be what this last gave.
    /// Dropping the future loses nothing: the next one goes on with the same reading.
    async fn changed(&mut self, known: &[Joined]) -> Vec<Joined> {
        let participants = self.participants;
        let change = self.change.get_or_insert_with(|| {
            let known = known.to_vec();
            Box::pin(async move { participants.changed(&known).await })
        });
        let now = change.await;
        self.change = None;
        now
    }
}

/// Waits until the loop's regular work is due, which it last did at `ticked`. Measured from then
/// and not from now, so that nothing the call hears meanwhile puts it off.
async fn until_tick(keys: &KeyState, ticked: Duration) {
    let due = ticked
        .saturating_add(TRANSPORT_POLL)
        .saturating_sub(keys.now());
    let wait = keys.timer_wait().map_or(due, |wait| wait.min(due));
    // Even a timer for no time at all can take a moment.
    if !wait.is_zero() {
        keys.wait(wait).await;
    }
}

/// Waits for whatever the connected call hears first. Of several at once the user's own request
/// comes first and then the tick, as others decide how much there is of the rest.
async fn hear<P: ParticipantsPort>(
    requests: &mut UnboundedReceiver<CallControlRequest>,
    participants: &mut ParticipantsWatch<'_, P>,
    known: &[Joined],
    incoming: &mut Option<UnboundedReceiver<ReceivedToDevice>>,
    sent: &mut UnboundedReceiver<KeySent>,
    words: &mut Receiver<Vec<u8>>,
    tick: impl Future<Output = ()>,
) -> Heard {
    let tick = Box::pin(tick);
    let next = Box::pin(requests.next());
    let changed = Box::pin(participants.changed(known));
    let key = Box::pin(select(Box::pin(next_key(incoming)), Box::pin(next_sent(sent))));
    let words = Box::pin(async {
        match words.next().await {
            Some(words) => words,
            None => std::future::pending().await,
        }
    });
    match select(select(next, tick), select(changed, select(key, words))).await {
        Either::Left((Either::Left((request, _)), _)) => Heard::Request(request),
        Either::Left((Either::Right(((), _)), _)) => Heard::Tick,
        Either::Right((Either::Left((now_in_call, _)), _)) => Heard::Participants(now_in_call),
        Either::Right((Either::Right((Either::Left((key, _)), _)), _)) => match key {
            Either::Left((event, _)) => Heard::Key(event),
            Either::Right((sent, _)) => Heard::KeySent(sent),
        },
        Either::Right((Either::Right((Either::Right((words, _)), _)), _)) => Heard::Words(words),
    }
}

/// Follows how long the call has run. Whether its minutes changed.
fn length_changed(length: &Mutex<CallLength>, joined: &[Joined], members: &CallMembers) -> bool {
    let now = unix_now_ms();
    let mut length = length.lock().unwrap_or_else(PoisonError::into_inner);
    length.follow(now, joined, &members.others);
    length.moved_on(now)
}

/// Reads what media cannot be shown or opened, and says whether that changed.
fn notices_changed<M, G, S>(
    session: &CallSession<M, G, S>,
    notices: &Mutex<UnsupportedNotices>,
) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let reports = session.take_unsupported_media();
    let locked = LockedMedia::new(session.locked_media());
    let mut notices = notices.lock().unwrap_or_else(PoisonError::into_inner);
    notices.record_all(&reports) | notices.follow_locked(locked)
}

/// The next key event; waits forever once the feed has ended.
async fn next_key(
    incoming: &mut Option<UnboundedReceiver<ReceivedToDevice>>,
) -> Option<ReceivedToDevice> {
    match incoming {
        Some(feed) => feed.next().await,
        None => std::future::pending().await,
    }
}

/// The next key send that is over; waits forever when nothing sends keys any more.
async fn next_sent(sent: &mut UnboundedReceiver<KeySent>) -> KeySent {
    match sent.next().await {
        Some(sent) => sent,
        None => std::future::pending().await,
    }
}

/// Who is sending music: the others whose membership says so, and this user when the
/// Voice page sends music. Each user once.
fn music_of(others: &[String], own: &ParticipantId, own_music: bool) -> Vec<String> {
    let mut users: Vec<String> = own_music
        .then(|| own.user_id.clone())
        .into_iter()
        .chain(others.iter().cloned())
        .collect();
    users.sort();
    users.dedup();
    users
}

/// Whether other tracks are paused than on the last tick.
fn paused_changed<M, G, S>(session: &CallSession<M, G, S>, last: &mut Vec<PausedMedia>) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let now = session.paused_media();
    if now == *last {
        return false;
    }
    tracing::info!(paused = now.len(), "the paused tracks changed");
    *last = now;
    true
}

/// The detail of a call that has just been asked for.
#[must_use]
pub fn joining(room_id: &str) -> CallDetail {
    CallDetail {
        call: CallStatus {
            room_id: Some(room_id.to_owned()),
            state: CallState::Joining(JoiningProgress::default()),
            participants: 0,
        },
        controls: ControlsStatus::default(),
        tiles: Vec::new(),
        members: CallMembers::default(),
        speaking: Speaking::default(),
        weak_links: WeakLinks::default(),
        mic_muted: MicMuted::default(),
        music: Vec::new(),
        second_device: false,
        control: ControlStatus::default(),
        topic: None,
        remote: RemoteMedia::default(),
        cameras_held: CamerasHeld::No,
        share_watchers: Vec::new(),
        share_marks: Vec::new(),
        deafened: Vec::new(),
        mute_asks: Vec::new(),
        door: DoorState::default(),
        told_to_leave: None,
        together: None,
        unsupported: UnsupportedNotices::default(),
        paused: Vec::new(),
        not_there: Vec::new(),
        missing_sfus: Vec::new(),
        minutes: None,
    }
}

/// Remote participants with at least one subscribed track. A peer with two tracks counts once.
fn distinct_participants<M, G, S>(session: &CallSession<M, G, S>) -> usize
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let mut seen: Vec<&ParticipantId> = Vec::new();
    for (participant, _, _) in session.subscribed() {
        if !seen.contains(&participant) {
            seen.push(participant);
        }
    }
    seen.len()
}

/// This device and the remote participants with a subscribed track, each once.
fn members_of<M, G, S>(session: &CallSession<M, G, S>, own: &ParticipantId) -> CallMembers
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    if matches!(session.state(), CallState::Idle) {
        return CallMembers::default();
    }
    let mut others: Vec<ParticipantId> = Vec::new();
    for (participant, _, _) in session.subscribed() {
        if !others.contains(participant) {
            others.push(participant.clone());
        }
    }
    CallMembers {
        own: Some(own.clone()),
        others,
    }
}

/// Those of `now` who left and joined again since `before`: they remember nothing they were told.
fn came_back(before: &[Joined], now: &[Joined]) -> Vec<ParticipantId> {
    now.iter()
        .filter(|member| {
            before
                .iter()
                .any(|old| old.participant == member.participant && old.epoch != member.epoch)
        })
        .map(|member| member.participant.clone())
        .collect()
}

/// Where each member publishes, for those whose membership says.
fn sfus_of(joined: &[Joined]) -> Vec<(ParticipantId, SfuAddress)> {
    joined
        .iter()
        .filter_map(|member| Some((member.participant.clone(), member.sfu.clone()?)))
        .collect()
}

/// Makes every device whose join differs from the one in `before` a stranger again: a peer
/// who reloaded or crashed and came back between two reads never showed as gone, but holds
/// none of our keys and may be on the SFU under a new identity. Their tracks are dropped and
/// they leave `known`, so the caller sends them our key and subscribes to them as to any
/// joiner. One who moved to another SFU is treated the same. Returns who is in the call now.
fn forget_rejoined<M, G, S>(
    session: &mut CallSession<M, G, S>,
    known: &mut Vec<ParticipantId>,
    waiting: &mut Waiting,
    before: &[Joined],
    now: &[Joined],
) -> Vec<ParticipantId>
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    for member in now {
        let rejoined = before.iter().any(|old| {
            old.participant == member.participant
                && (old.epoch != member.epoch || old.sfu != member.sfu)
        });
        if !rejoined {
            continue;
        }
        tracing::info!(participant = ?member.participant, "participant joined the call anew");
        session.forget(&member.participant);
        known.retain(|participant| *participant != member.participant);
        waiting.retain(|participant| *participant != member.participant);
    }
    now.iter()
        .filter(|member| member.door.lets_through())
        .map(|member| member.participant.clone())
        .collect()
}

/// How long the homeserver may take over a change of the call's lock. The call waits for it.
const DOOR_PATIENCE: Duration = Duration::from_secs(10);

/// Takes in the call's lock as it is now.
async fn see_door<P: ParticipantsPort>(participants: &P, door: &Mutex<DoorState>) {
    let now = participants.door().await;
    let mut door = door.lock().unwrap_or_else(PoisonError::into_inner);
    if now.locked != door.locked || now.held_out != door.held_out {
        tracing::info!(
            locked = now.locked,
            held_out = now.held_out,
            "the call's lock changed"
        );
    }
    *door = now;
}

/// Those of `joined` whom the call's lock does not keep apart from this device.
fn inside(joined: &[Joined]) -> Vec<Joined> {
    joined
        .iter()
        .filter(|member| member.door.lets_through())
        .cloned()
        .collect()
}

/// Those the call's lock kept apart from this device in `before`, and does not in `now`.
fn let_in(before: &[Joined], now: &[Joined]) -> Vec<ParticipantId> {
    now.iter()
        .filter(|member| member.door.lets_through())
        .filter(|member| {
            before
                .iter()
                .any(|old| old.participant == member.participant && !old.door.lets_through())
        })
        .map(|member| member.participant.clone())
        .collect()
}

/// Subscribes to every participant in `now_in_call` not yet in `known`. A Matrix membership
/// often lands before that device has joined the SFU; those tracks go to `waiting` and
/// [`retry_waiting`] tries them again, backing off. Any other failure is logged and not retried, so it
/// cannot loop. A participant missing from `now_in_call` has left: their tracks are dropped, so
/// their tiles go.
async fn subscribe_new<M, G, S>(
    session: &mut CallSession<M, G, S>,
    known: &mut Vec<ParticipantId>,
    waiting: &mut Waiting,
    now_in_call: Vec<ParticipantId>,
    now: Duration,
) where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    waiting.retain(|participant| now_in_call.contains(participant));
    for participant in known.iter().filter(|p| !now_in_call.contains(p)) {
        session.forget(participant);
    }
    for participant in &now_in_call {
        if known.contains(participant) {
            continue;
        }
        for track in SUBSCRIBED_TRACKS {
            if try_subscribe(session, participant.clone(), track).await == Tried::NotOnSfu {
                waiting.add(participant.clone(), track, now);
            }
        }
    }
    *known = now_in_call;
}

/// Drops the tracks of every subscribed participant the SFU reports gone, while their Matrix
/// membership may linger until it expires. Those still in `known` go back to `waiting`, so
/// they get their tiles again if they return. Returns whether anything was dropped.
fn drop_left_sfu<M, G, S>(
    session: &mut CallSession<M, G, S>,
    known: &[ParticipantId],
    waiting: &mut Waiting,
    now: Duration,
) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let gone = session.left_sfu();
    for participant in &gone {
        tracing::info!(
            ?participant,
            "participant left the SFU; dropping their tiles"
        );
        session.forget(participant);
        if !known.contains(participant) {
            continue;
        }
        for track in SUBSCRIBED_TRACKS {
            waiting.add(participant.clone(), track, now);
        }
    }
    !gone.is_empty()
}

/// Puts the tracks a reconnect could not subscribe to again into `waiting`, for those still in
/// `known`. Without it a peer who is not back on the SFU when Photon is stays heard but has no
/// tile: `subscribe_new` skips them as known, and [`drop_left_sfu`] only sees what is
/// subscribed.
fn retry_resubscribes<M, G, S>(
    session: &mut CallSession<M, G, S>,
    known: &[ParticipantId],
    waiting: &mut Waiting,
    now: Duration,
) where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    for (participant, track) in session.take_resubscribe_failed() {
        if known.contains(&participant) {
            waiting.add(participant, track, now);
        }
    }
}

/// Tries again the tracks in `waiting` whose wait is over, and at once those of anyone the SFU
/// reports present. Returns whether any left `waiting`, so the caller knows a new tile may be
/// up.
async fn retry_waiting<M, G, S>(
    session: &mut CallSession<M, G, S>,
    waiting: &mut Waiting,
    now: Duration,
) -> bool
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let due = waiting.take_due(now, |participant| session.on_sfu(participant) == Some(true));
    let mut changed = false;
    for entry in due {
        match try_subscribe(session, entry.participant.clone(), entry.track).await {
            Tried::NotOnSfu => waiting.again(entry, now),
            Tried::Subscribed | Tried::Failed => changed = true,
        }
    }
    changed
}

/// How one subscribe went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tried {
    Subscribed,
    /// The participant is not on the SFU yet: worth retrying.
    NotOnSfu,
    /// Any other failure, logged; not retried, so it cannot loop.
    Failed,
}

/// Subscribes to one track.
async fn try_subscribe<M, G, S>(
    session: &mut CallSession<M, G, S>,
    participant: ParticipantId,
    track: TrackKind,
) -> Tried
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    match session.subscribe(participant.clone(), track).await {
        Ok(_) => {
            tracing::debug!(?participant, ?track, "subscribed to a remote track");
            Tried::Subscribed
        }
        Err(CallSessionError::Subscribe {
            source: SessionError::ParticipantNotFound { .. },
            ..
        }) => {
            tracing::debug!(
                ?participant,
                ?track,
                "participant not on the SFU yet; will retry"
            );
            Tried::NotOnSfu
        }
        Err(error) => {
            tracing::warn!(?participant, ?track, %error, "subscribing to a remote track failed");
            Tried::Failed
        }
    }
}

/// The call builder for a build that has no homeserver adapter for calls yet. The call fails
/// at once with that reason, and waits to be left like any failed call.
///
/// Decided overnight, review: the real builder needs an `HttpPort` over the signed-in client
/// (none exists; `HttpMembership`, `LegacyGrant` and `DelegatedGrant` all need one) and a
/// room-membership feed for [`ParticipantsPort`]. Writing a new transport is outside the gap
/// this owner closes, so the real path reports the missing piece instead.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnwiredCallBuilder;

impl CallBuilder for UnwiredCallBuilder {
    fn run(
        &self,
        room_id: String,
        requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()> {
        Box::pin(fail_until_left(
            room_id,
            CallError::MembershipNotSent {
                reason: "the app has no homeserver HTTP adapter for calls yet".to_owned(),
            },
            requests,
            status,
        ))
    }
}

/// Reports a call that could not start as `Failed(error)`, then waits for the user to leave and
/// returns to `Idle`, as any failed call does.
pub async fn fail_until_left(
    room_id: String,
    error: CallError,
    mut requests: UnboundedReceiver<CallControlRequest>,
    status: Arc<CallShared>,
) {
    tracing::error!(%room_id, %error, "cannot join the call");
    let failed = CallStatus {
        room_id: Some(room_id),
        state: CallState::Failed(error),
        participants: 0,
    };
    status.publish_detail(CallDetail {
        call: failed.clone(),
        controls: ControlsStatus::default(),
        tiles: Vec::new(),
        members: CallMembers::default(),
        speaking: Speaking::default(),
        weak_links: WeakLinks::default(),
        mic_muted: MicMuted::default(),
        music: Vec::new(),
        second_device: false,
        control: ControlStatus::default(),
        topic: None,
        remote: RemoteMedia::default(),
        cameras_held: CamerasHeld::No,
        share_watchers: Vec::new(),
        share_marks: Vec::new(),
        deafened: Vec::new(),
        mute_asks: Vec::new(),
        door: DoorState::default(),
        told_to_leave: None,
        together: None,
        unsupported: UnsupportedNotices::default(),
        paused: Vec::new(),
        not_there: Vec::new(),
        missing_sfus: Vec::new(),
        minutes: None,
    });
    while let Some(request) = requests.next().await {
        if request == CallControlRequest::Leave {
            break;
        }
    }
    status.publish_detail(CallDetail {
        call: CallStatus {
            state: CallState::Idle,
            ..failed
        },
        controls: ControlsStatus::default(),
        tiles: Vec::new(),
        members: CallMembers::default(),
        speaking: Speaking::default(),
        weak_links: WeakLinks::default(),
        mic_muted: MicMuted::default(),
        music: Vec::new(),
        second_device: false,
        control: ControlStatus::default(),
        topic: None,
        remote: RemoteMedia::default(),
        cameras_held: CamerasHeld::No,
        share_watchers: Vec::new(),
        share_marks: Vec::new(),
        deafened: Vec::new(),
        mute_asks: Vec::new(),
        door: DoorState::default(),
        told_to_leave: None,
        together: None,
        unsupported: UnsupportedNotices::default(),
        paused: Vec::new(),
        not_there: Vec::new(),
        missing_sfus: Vec::new(),
        minutes: None,
    });
}

#[cfg(test)]
mod music_tests {
    use super::*;

    #[test]
    fn music_lists_each_sender_once_with_this_user_when_the_voice_page_says_so() {
        let own = ParticipantId {
            user_id: "@me:x".to_owned(),
            device_id: "A".to_owned(),
        };
        let others = ["@bob:x".to_owned(), "@me:x".to_owned()];
        assert_eq!(music_of(&others, &own, true), ["@bob:x", "@me:x"]);
        assert_eq!(music_of(&others[..1], &own, false), ["@bob:x"]);
        assert!(music_of(&[], &own, false).is_empty());
    }
}
