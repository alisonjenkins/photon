//! Calls over no homeserver and no media: a fake call task that records what the core asked
//! and joins, fails, drops and regains its connection as a test scripts, so no call touches
//! a network or a sound device.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use std::collections::VecDeque;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use photon_api::call_trust::CallTrust;
use photon_api::share_cut::ShareCut;
use photon_matrixrtc::share_mark::ShareMark;
use photon_platform::call_media::ParticipantId;
use photon_platform::call_media::PausedMedia;
use photon_platform::call_media::TrackKind;
use photon_platform::{AudioScope, StreamActivity, BoxFuture, ShareSource};
use photon_types::{MediaDevice, MediaDeviceKind};
use futures_channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures_util::StreamExt as _;
use futures_util::stream;

use super::FakePort;
use crate::CallShared;
use crate::call::controls::CallControlRequest;
use crate::call::controls::CutShare;
use crate::call::door::{DoorChange, DoorState};
use crate::call::indicator::ShareIndicator;
use crate::call::owner::{CallBuilder, joining};
use crate::call::stage::Speakers;
use crate::call::remote::FULL_VOLUME_PERCENT;
use crate::call::screen_control::ControlRequest;
use crate::call::share_marks::ShownMark;
use crate::call::watch_together::WatchRequest;
use crate::call::state::{CallError, CallState, LeavingProgress, ReconnectPhase};
use crate::call::status::CallDetail;
use crate::client_port::FileFetcher;
use crate::client_port::{CallsPort, ClientPortError};
use photon_client::CallAlert;
use photon_client::CallIntent;
use photon_client::CallReaction;
use photon_client::CallGroups;
use photon_client::CallStage;
use std::collections::BTreeSet;
use photon_client::RaisedHand;

/// What the core asked of the fake call, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeCallCommand {
    Join {
        room_id: String,
    },
    Leave,
    Microphone {
        muted: bool,
    },
    Deafen {
        on: bool,
    },
    AskToMute {
        user_id: String,
    },
    TakeOut {
        user_id: String,
    },
    WatchTogether(WatchRequest),
    /// Lock the call, open it, or let somebody in.
    Door(DoorChange),
    /// Say what the call is about.
    Topic(String),
    Camera {
        on: bool,
    },
    Volume {
        user_id: String,
        percent: u16,
    },
    /// Hear nobody but these people.
    Speakers(Speakers),
    ShareScreen,
    CutShare(CutShare),
    ShareStream,
    ShareCamera(String),
    ShareSound(AudioScope),
    StopShare,
    MarkShare(ShareMark),
    ControlScreen(ControlRequest),
    ShareAudio(AudioScope),
    SharePaused(bool),
    FollowActiveTab {
        on: bool,
    },
    WatchShare {
        user_id: String,
        watched: bool,
    },
    PreviewShare {
        user_id: String,
        on: bool,
    },
    RetryPaused {
        user_id: String,
        track: TrackKind,
    },
    ListDevices,
    /// `None` is the system default.
    ChooseMicrophone(Option<String>),
    ChooseCamera(Option<String>),
}

/// The audio a fake screen share may carry, in the order the core steps through them; the
/// share starts with the first.
pub static FAKE_SHARE_AUDIO: LazyLock<[AudioScope; 3]> = LazyLock::new(|| {
    [
        AudioScope::NoAudio,
        AudioScope::Application {
            name: "Fake player".to_owned(),
            stream: Some("1".to_owned()),
        },
        AudioScope::SystemMix,
    ]
});

/// The sounds a fake call finds to share with no picture: one playing, one paused.
fn fake_sounds() -> Vec<StreamActivity> {
    [("Fake player", "1", true), ("Fake browser", "2", false)]
        .map(|(name, stream, playing)| StreamActivity {
            scope: AudioScope::Application {
                name: name.to_owned(),
                stream: Some(stream.to_owned()),
            },
            application: name.to_owned(),
            playing,
        })
        .to_vec()
}

fn fake_devices<const N: usize>(
    kind: MediaDeviceKind,
    named: [(&str, &str); N],
) -> [MediaDevice; N] {
    named.map(|(id, label)| MediaDevice {
        id: id.to_owned(),
        label: label.to_owned(),
        kind,
    })
}

/// The microphones a fake call lists.
pub static FAKE_MICROPHONES: LazyLock<[MediaDevice; 2]> = LazyLock::new(|| {
    fake_devices(
        MediaDeviceKind::AudioInput,
        [
            ("fake-mic-1", "Fake headset"),
            ("fake-mic-2", "Fake desk mic"),
        ],
    )
});

/// The cameras a fake call lists.
pub static FAKE_CAMERAS: LazyLock<[MediaDevice; 2]> = LazyLock::new(|| {
    fake_devices(
        MediaDeviceKind::VideoInput,
        [
            ("fake-cam-1", "Fake webcam"),
            ("fake-cam-2", "Fake capture card"),
        ],
    )
});

/// A change in the connection a test scripts while the fake call runs.
#[derive(Debug, Clone)]
enum ConnectionEvent {
    Lost,
    Restored,
    /// The call is over without the user leaving it.
    Ended,
    /// These people share a screen now.
    Sharing(Vec<String>),
    /// This person's track is paused now; they are in the call.
    Paused(PausedMedia),
    /// These devices of others are in the call now.
    Others(Vec<ParticipantId>),
    /// These people share sound, with no picture.
    SharingSound(Vec<String>),
}

/// The scripted call: the failure the next join gets, the commands received, and a line to
/// the running fake call task.
#[derive(Debug, Default)]
pub struct FakeCalls {
    fail_next_join: Option<CallError>,
    commands: Vec<FakeCallCommand>,
    connection: Option<UnboundedSender<ConnectionEvent>>,
    alerts: VecDeque<CallAlert>,
    /// The room and kind of each call announced, oldest first.
    announced: Vec<(String, CallIntent)>,
    /// The room and the notification of each call declined, oldest first.
    declined: Vec<(String, String)>,
    reactions: VecDeque<CallReaction>,
    /// The hands that are up in each room's call, this account's among them.
    hands: Vec<(String, RaisedHand)>,
    /// The room and the emoji of each reaction sent, oldest first.
    emoji: Vec<(String, String)>,
    /// Hands and emoji are refused, as by a homeserver that is away.
    refuse_reactions: bool,
    /// What is known about each device; the last word on a device counts.
    trust: Vec<((String, String), CallTrust)>,
    /// `trust` changed since the last poll.
    trust_changed: bool,
    /// How often devices were looked up.
    trust_looks: usize,
    /// The room and the words of each message about a call, oldest first.
    /// What every address answers; `None` refuses.
    served_file: Option<Vec<u8>>,
    told: Vec<(String, String)>,
    /// The room, the person and the kind of call of each who was rung in, oldest first.
    rung: Vec<(String, String, CallIntent)>,
    /// The stage of the call, and who hears of its changes.
    stage: CallStage,
    stage_heard_by: Vec<UnboundedSender<CallStage>>,
    /// The breakout rooms of the call, and who hears of their changes.
    groups: CallGroups,
    groups_heard_by: Vec<UnboundedSender<CallGroups>>,
}

impl FakeCalls {
    fn set_groups(&mut self, groups: CallGroups) {
        self.groups_heard_by
            .retain(|tell| tell.unbounded_send(groups.clone()).is_ok());
        self.groups = groups;
    }

    fn set_stage(&mut self, stage: CallStage) {
        self.stage_heard_by
            .retain(|tell| tell.unbounded_send(stage.clone()).is_ok());
        self.stage = stage;
    }
}

fn lock(calls: &Mutex<FakeCalls>) -> MutexGuard<'_, FakeCalls> {
    calls.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakePort {
    /// Make the next join fail with `error`.
    pub fn fail_next_call_join(&self, error: CallError) {
        lock(&self.calls).fail_next_join = Some(error);
    }

    /// Every call command the fake call task received, oldest first.
    #[must_use]
    pub fn call_commands(&self) -> Vec<FakeCallCommand> {
        lock(&self.calls).commands.clone()
    }

    /// Deliver `alert` with the next poll, as sync does when someone calls.
    pub fn deliver_call_alert(&self, alert: CallAlert) {
        lock(&self.calls).alerts.push_back(alert);
    }

    /// The room and the notification of each call declined, oldest first.
    #[must_use]
    pub fn declined_calls(&self) -> Vec<(String, String)> {
        lock(&self.calls).declined.clone()
    }

    /// The room and kind of each call announced to it, oldest first.
    #[must_use]
    pub fn announced_calls(&self) -> Vec<(String, CallIntent)> {
        lock(&self.calls).announced.clone()
    }

    /// Deliver `reaction` with the next poll, as sync does.
    pub fn deliver_call_reaction(&self, reaction: CallReaction) {
        lock(&self.calls).reactions.push_back(reaction);
    }

    /// `hand` is up in `room_id`'s call; only a lookup finds it.
    pub fn put_hand_up(&self, room_id: &str, hand: RaisedHand) {
        lock(&self.calls).hands.push((room_id.to_owned(), hand));
    }

    /// The hands that are up, each with its room.
    #[must_use]
    pub fn hands(&self) -> Vec<(String, RaisedHand)> {
        lock(&self.calls).hands.clone()
    }

    /// The room and the emoji of each reaction sent, oldest first.
    #[must_use]
    pub fn sent_call_reactions(&self) -> Vec<(String, String)> {
        lock(&self.calls).emoji.clone()
    }

    /// Tell the running call that these devices of others, (user id, device id), are in it now.
    pub fn set_call_devices(&self, devices: &[(&str, &str)]) {
        let others = devices.iter().map(|(user, device)| ParticipantId {
            user_id: (*user).to_owned(),
            device_id: (*device).to_owned(),
        });
        self.script(ConnectionEvent::Others(others.collect()));
    }

    /// `trust` is what is known about `device` of `user` from now on, and that is news.
    pub fn set_call_trust(&self, user: &str, device: &str, trust: CallTrust) {
        let mut calls = lock(&self.calls);
        let device = (user.to_owned(), device.to_owned());
        calls.trust.push((device, trust));
        calls.trust_changed = true;
    }

    /// How often the devices in the call were looked up.
    #[must_use]
    pub fn call_trust_looks(&self) -> usize {
        lock(&self.calls).trust_looks
    }

    /// Answers every fetch of a file with `bytes`. Until then each is refused.
    pub fn serve_file(&self, bytes: Vec<u8>) {
        lock(&self.calls).served_file = Some(bytes);
    }

    /// The room and the words of each message about a call, oldest first.
    #[must_use]
    pub fn told_of_calls(&self) -> Vec<(String, String)> {
        lock(&self.calls).told.clone()
    }

    /// The room, the person and the kind of call of each who was rung in, oldest first.
    #[must_use]
    pub fn rung_people(&self) -> Vec<(String, String, CallIntent)> {
        lock(&self.calls).rung.clone()
    }

    /// Refuse hands, emoji, messages about a call and ringing someone in from
    /// now on, or take them again.
    pub fn refuse_call_reactions(&self, refuse: bool) {
        lock(&self.calls).refuse_reactions = refuse;
    }

    /// The room says these are the breakout rooms of its call.
    pub fn set_groups(&self, groups: CallGroups) {
        lock(&self.calls).set_groups(groups);
    }

    /// What the room says of the breakout rooms of its call.
    #[must_use]
    pub fn groups(&self) -> CallGroups {
        lock(&self.calls).groups.clone()
    }

    /// The room says this of the stage of its call.
    pub fn set_stage(&self, stage: CallStage) {
        lock(&self.calls).set_stage(stage);
    }

    /// What the room says of the stage of its call.
    #[must_use]
    pub fn stage(&self) -> CallStage {
        lock(&self.calls).stage.clone()
    }

    /// The builder of fake call tasks that share this port's script and command record.
    #[must_use]
    pub fn call_builder(&self) -> FakeCallBuilder {
        FakeCallBuilder {
            port: self.clone(),
        }
    }

    /// Drop the running call's connection: it reports reconnecting, first attempt.
    pub fn lose_call_connection(&self) {
        self.script(ConnectionEvent::Lost);
    }

    /// Tell the running call that these people (user ids) share a screen now.
    pub fn set_call_sharers(&self, users: &[&str]) {
        let mut users: Vec<String> = users.iter().map(|user| (*user).to_owned()).collect();
        users.sort();
        self.script(ConnectionEvent::Sharing(users));
    }

    /// Tell the running call that these people (user ids) share sound with no picture now.
    pub fn set_call_sound_sharers(&self, users: &[&str]) {
        let mut users: Vec<String> = users.iter().map(|user| (*user).to_owned()).collect();
        users.sort();
        self.script(ConnectionEvent::SharingSound(users));
    }

    /// Tell the running call that this track of someone in it is paused.
    pub fn pause_call_media(&self, media: PausedMedia) {
        self.script(ConnectionEvent::Paused(media));
    }

    /// Give the running call its connection back: it reports connected again.
    pub fn restore_call_connection(&self) {
        self.script(ConnectionEvent::Restored);
    }

    /// End the running call, as the core does with one everybody else left.
    pub fn end_call(&self) {
        self.script(ConnectionEvent::Ended);
    }

    fn script(&self, event: ConnectionEvent) {
        if let Some(connection) = &lock(&self.calls).connection {
            let _ = connection.unbounded_send(event);
        }
    }
}

impl CallsPort for FakePort {
    fn poll_call_alert(&self) -> Option<CallAlert> {
        lock(&self.calls).alerts.pop_front()
    }

    fn announce_call(
        &self,
        room_id: String,
        intent: CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let port = self.clone();
        Box::pin(async move {
            port.log_request("announce_call");
            lock(&port.calls).announced.push((room_id, intent));
            Ok(())
        })
    }

    fn taken_out(
        &self,
        room_id: String,
        mut told: UnboundedReceiver<String>,
    ) -> BoxFuture<'static, bool> {
        let client = self.client().clone();
        Box::pin(async move {
            while let Some(user) = told.next().await {
                if client.may_be_removed_by(&room_id, &user) {
                    return true;
                }
            }
            false
        })
    }

    fn call_files(&self, room_id: String) -> Option<Arc<dyn crate::client_port::CallFiles>> {
        Some(Arc::new(FilesOfRoom {
            port: self.clone(),
            room_id,
        }))
    }

    fn decline_call(
        &self,
        room_id: String,
        notification_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("decline_call");
        lock(&self.calls).declined.push((room_id, notification_id));
        Box::pin(std::future::ready(Ok(())))
    }

    fn poll_call_reaction(&self) -> Option<CallReaction> {
        lock(&self.calls).reactions.pop_front()
    }

    fn follow_call_stage(
        &self,
        _room_id: String,
        tell: UnboundedSender<CallStage>,
    ) -> BoxFuture<'static, ()> {
        let mut calls = lock(&self.calls);
        let _ = tell.unbounded_send(calls.stage.clone());
        calls.stage_heard_by.push(tell);
        drop(calls);
        Box::pin(std::future::pending())
    }

    fn follow_call_groups(
        &self,
        _room_id: String,
        tell: UnboundedSender<CallGroups>,
    ) -> BoxFuture<'static, ()> {
        let mut calls = lock(&self.calls);
        let _ = tell.unbounded_send(calls.groups.clone());
        calls.groups_heard_by.push(tell);
        drop(calls);
        Box::pin(std::future::pending())
    }

    fn set_call_groups(
        &self,
        _room_id: String,
        groups: CallGroups,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let mut calls = lock(&self.calls);
        let refused = calls.refuse_reactions;
        if !refused {
            calls.set_groups(groups);
        }
        drop(calls);
        Box::pin(std::future::ready(if refused {
            Err(ClientPortError::Unsupported {
                operation: "Changing the breakout rooms",
            })
        } else {
            Ok(())
        }))
    }

    fn set_call_stage(
        &self,
        _room_id: String,
        invited: Option<BTreeSet<String>>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let mut calls = lock(&self.calls);
        let refused = calls.refuse_reactions;
        if !refused {
            let stage = CallStage {
                on: invited.is_some(),
                invited: invited.unwrap_or_default(),
                hosts: calls.stage.hosts.clone(),
            };
            calls.set_stage(stage);
        }
        drop(calls);
        Box::pin(std::future::ready(if refused {
            Err(ClientPortError::Unsupported {
                operation: "Changing who may speak",
            })
        } else {
            Ok(())
        }))
    }

    fn poll_trust_changed(&self) -> bool {
        std::mem::take(&mut lock(&self.calls).trust_changed)
    }

    fn call_device_trust(
        &self,
        devices: Vec<(String, String)>,
    ) -> BoxFuture<'static, Result<Vec<(String, CallTrust)>, ClientPortError>> {
        let mut calls = lock(&self.calls);
        calls.trust_looks = calls.trust_looks.saturating_add(1);
        let known = calls.trust.clone();
        drop(calls);
        let trust = |device: &(String, String)| {
            let mut words = known.iter().rev();
            words
                .find(|(of, _)| of == device)
                .map_or(CallTrust::UnknownDevice, |(_, trust)| *trust)
        };
        let answers = devices
            .into_iter()
            .map(|device| {
                let trust = trust(&device);
                (device.0, trust)
            })
            .collect();
        Box::pin(std::future::ready(Ok(answers)))
    }

    fn tell_call(
        &self,
        room_id: String,
        words: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("tell_call");
        let mut calls = lock(&self.calls);
        let refused = calls.refuse_reactions;
        if !refused {
            calls.told.push((room_id, words));
        }
        drop(calls);
        Box::pin(std::future::ready(refusal(refused, "Telling the call's room")))
    }

    fn file_fetcher(&self) -> Result<FileFetcher, ClientPortError> {
        let calls = Arc::clone(&self.calls);
        Ok(Arc::new(move |url, mut take| {
            let bytes = lock(&calls).served_file.clone();
            tracing::debug!(url, "serves a file");
            let came = bytes.is_some_and(|bytes| bytes.chunks(3).all(&mut *take));
            Box::pin(std::future::ready(refusal(!came, "Fetching a file")))
        }))
    }

    fn ring_person(
        &self,
        room_id: String,
        user_id: String,
        intent: CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("ring_person");
        let mut calls = lock(&self.calls);
        let refused = calls.refuse_reactions;
        if !refused {
            calls.rung.push((room_id, user_id, intent));
        }
        drop(calls);
        Box::pin(std::future::ready(refusal(refused, "Ringing someone")))
    }

    fn raised_hands(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RaisedHand>, ClientPortError>> {
        let hands = lock(&self.calls).hands.clone();
        let here = hands.into_iter().filter(|(room, _)| *room == room_id);
        Box::pin(std::future::ready(Ok(here.map(|(_, hand)| hand).collect())))
    }

    fn raise_hand(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RaisedHand, ClientPortError>> {
        self.log_request("raise_hand");
        let user = self.client.signed_in_as().unwrap_or_default();
        let mut calls = lock(&self.calls);
        if calls.refuse_reactions {
            return Box::pin(std::future::ready(Err(ClientPortError::Unsupported {
                operation: "Raising a hand",
            })));
        }
        let number = u64::try_from(calls.hands.len()).unwrap_or(u64::MAX);
        let hand = RaisedHand {
            event_id: format!("$own-hand-{number}"),
            user_id: user,
            membership: "$own-membership".to_owned(),
            // After every hand a test puts up.
            raised_ms: u64::MAX,
        };
        calls.hands.push((room_id, hand.clone()));
        drop(calls);
        Box::pin(std::future::ready(Ok(hand)))
    }

    fn lower_hand(
        &self,
        _: String,
        hand: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("lower_hand");
        let mut calls = lock(&self.calls);
        let refused = calls.refuse_reactions;
        if !refused {
            calls.hands.retain(|(_, up)| up.event_id != hand);
        }
        drop(calls);
        Box::pin(std::future::ready(refusal(refused, "Lowering a hand")))
    }

    fn send_call_reaction(
        &self,
        room_id: String,
        emoji: String,
        _: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("send_call_reaction");
        let mut calls = lock(&self.calls);
        let refused = calls.refuse_reactions;
        if !refused {
            calls.emoji.push((room_id, emoji));
        }
        drop(calls);
        Box::pin(std::future::ready(refusal(refused, "Sending a reaction")))
    }
}

const fn refusal(refused: bool, operation: &'static str) -> Result<(), ClientPortError> {
    if refused {
        Err(ClientPortError::Unsupported { operation })
    } else {
        Ok(())
    }
}

/// Runs fake call tasks; see [`FakePort::call_builder`].
#[derive(Debug, Clone)]
pub struct FakeCallBuilder {
    port: FakePort,
}

impl CallBuilder for FakeCallBuilder {
    fn run(
        &self,
        room_id: String,
        requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()> {
        self.port.log_request("join_call");
        Box::pin(run_fake_call(
            self.port.clone(),
            room_id,
            requests,
            status,
        ))
    }
}

/// What the fake call task hears: a control from the user, a scripted connection change, or
/// the end of the controls channel.
enum Input {
    Request(CallControlRequest),
    Connection(ConnectionEvent),
    Closed,
}

/// A live share of the fake monitor carrying `audio`, with every fake audio choice offered.
fn share_screen(detail: &mut CallDetail, audio: AudioScope) {
    let monitor = ShareSource::Monitor {
        id: "1".to_owned(),
        name: "Fake monitor".to_owned(),
    };
    detail.controls.screen_live = true;
    detail.controls.screen_indicator = Some(ShareIndicator::for_share(monitor, audio));
    detail.controls.screen_audio_choices = FAKE_SHARE_AUDIO.to_vec();
}

/// Record the watch and apply it; only a person who shares can be watched.
fn watch_share(calls: &Mutex<FakeCalls>, detail: &mut CallDetail, user_id: String, watched: bool) {
    lock(calls).commands.push(FakeCallCommand::WatchShare {
        user_id: user_id.clone(),
        watched,
    });
    if detail.remote.previewing.as_ref() == Some(&user_id) {
        detail.remote.previewing = None;
    }
    let watching = &mut detail.remote.watching;
    watching.retain(|user| *user != user_id);
    if watched && detail.remote.sharing.contains(&user_id) {
        watching.push(user_id);
        watching.sort();
    }
}

/// Record the preview and apply it; only a share that is not watched can be previewed.
fn preview_share(calls: &Mutex<FakeCalls>, detail: &mut CallDetail, user_id: String, on: bool) {
    lock(calls).commands.push(FakeCallCommand::PreviewShare {
        user_id: user_id.clone(),
        on,
    });
    let remote = &mut detail.remote;
    let offered = remote.is_sharing(&user_id) && !remote.is_watching(&user_id);
    if on && offered {
        remote.previewing = Some(user_id);
    } else if remote.previewing.as_ref() == Some(&user_id) {
        remote.previewing = None;
    }
}

/// Take the people who share a screen now; whoever stopped is no longer watched.
fn set_sharers(detail: &mut CallDetail, users: Vec<String>) {
    detail.remote.watching.retain(|user| users.contains(user));
    detail.remote.previewing.take_if(|user| !users.contains(user));
    detail.remote.sharing = users;
}

/// What a scripted change in the connection or in who shares does to the call.
fn apply_connection(detail: &mut CallDetail, event: ConnectionEvent) {
    match event {
        ConnectionEvent::Lost => {
            detail.call.state = CallState::Reconnecting {
                attempt: 1,
                phase: ReconnectPhase::InFlight,
            };
        }
        ConnectionEvent::Restored => detail.call.state = CallState::Connected,
        ConnectionEvent::Ended => detail.call.state = CallState::Idle,
        ConnectionEvent::Sharing(users) => set_sharers(detail, users),
        ConnectionEvent::Paused(media) => {
            let others = &mut detail.members.others;
            if !others.contains(&media.participant) {
                others.push(media.participant.clone());
            }
            detail.paused.push(media);
        }
        ConnectionEvent::Others(others) => detail.members.others = others,
        ConnectionEvent::SharingSound(users) => {
            set_sharers(detail, users.clone());
            detail.remote.sound_only = users;
        }
    }
}

/// No share is live and no stream is awaited.
fn end_share(detail: &mut CallDetail) {
    detail.controls.screen_live = false;
    detail.controls.screen_paused = false;
    detail.controls.screen_indicator = None;
    detail.controls.screen_cut = ShareCut::default();
    detail.controls.screen_audio_choices.clear();
    detail.controls.stream_waiting = false;
}

#[allow(
    clippy::too_many_lines,
    reason = "one arm per control the fake call answers"
)]
async fn run_fake_call(
    port: FakePort,
    room_id: String,
    requests: UnboundedReceiver<CallControlRequest>,
    status: Arc<CallShared>,
) {
    let calls = Arc::clone(&port.calls);
    let (connection, events) = mpsc::unbounded();
    let failure = {
        let mut calls = lock(&calls);
        calls.commands.push(FakeCallCommand::Join {
            room_id: room_id.clone(),
        });
        calls.connection = Some(connection);
        calls.fail_next_join.take()
    };
    let record = |command| lock(&calls).commands.push(command);
    let mut detail: CallDetail = joining(&room_id);
    let failed = failure.is_some();
    detail.call.state = failure.map_or(CallState::Connected, CallState::Failed);
    let start = status.call_start();
    detail.controls.microphone_live = !failed && start.microphone_on;
    detail.controls.microphone_device = start.microphone;
    detail.controls.camera_device = start.camera;
    detail.controls.share_sounds = Some(Vec::new());
    detail.remote.volumes = start.volumes;
    status.publish_detail(detail.clone());

    let mut live_before = false;
    let mut inputs = stream::select(
        requests
            .map(Input::Request)
            .chain(stream::iter([Input::Closed])),
        events.map(Input::Connection),
    );
    while let Some(input) = inputs.next().await {
        match input {
            Input::Request(CallControlRequest::Leave) => {
                if !failed {
                    record(FakeCallCommand::Leave);
                    detail.call.state = CallState::Leaving(LeavingProgress::default());
                    status.publish_detail(detail.clone());
                }
                break;
            }
            Input::Closed => break,
            Input::Request(_) | Input::Connection(_) if failed => {}
            Input::Request(CallControlRequest::SetMuted(muted)) => {
                record(FakeCallCommand::Microphone { muted });
                detail.controls.microphone_live = !muted;
                detail.controls.deafened &= muted;
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::SetDeafened(on)) => {
                record(FakeCallCommand::Deafen { on });
                if on {
                    live_before = detail.controls.microphone_live;
                }
                detail.controls.deafened = on;
                detail.controls.microphone_live = !on && live_before;
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::SetSpeakers(speakers)) => {
                record(FakeCallCommand::Speakers(speakers));
            }
            Input::Request(CallControlRequest::AskToMute { user_id }) => {
                record(FakeCallCommand::AskToMute { user_id });
            }
            Input::Request(CallControlRequest::TakeOut { user_id }) => {
                record(FakeCallCommand::TakeOut { user_id });
            }
            Input::Request(CallControlRequest::WatchTogether(wants)) => {
                record(FakeCallCommand::WatchTogether(wants));
            }
            Input::Request(CallControlRequest::ChangeDoor(change)) => {
                match &change {
                    DoorChange::Lock => detail.door.locked = true,
                    DoorChange::Unlock => detail.door = DoorState::default(),
                    DoorChange::LetIn(user) => detail.door.waiting.retain(|other| other != user),
                }
                record(FakeCallCommand::Door(change));
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::DismissMuteAsks) => {
                detail.mute_asks.clear();
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::SetTopic(text)) => {
                detail.topic = Some(text.clone()).filter(|text| !text.is_empty());
                record(FakeCallCommand::Topic(text));
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::SetCameraOn(on)) => {
                record(FakeCallCommand::Camera { on });
                detail.controls.camera_live = on;
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::SetVolume { user_id, percent }) => {
                let volumes = &mut detail.remote.volumes;
                volumes.retain(|(user, _)| *user != user_id);
                if percent != FULL_VOLUME_PERCENT {
                    volumes.push((user_id.clone(), percent));
                    volumes.sort();
                }
                status.publish_detail(detail.clone());
                record(FakeCallCommand::Volume { user_id, percent });
            }
            Input::Request(CallControlRequest::StartScreenShare) => {
                record(FakeCallCommand::ShareScreen);
                share_screen(&mut detail, AudioScope::NoAudio);
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::CutShare(change)) => {
                record(FakeCallCommand::CutShare(change));
                let controls = &mut detail.controls;
                controls.screen_cut = change.apply(controls.screen_cut, controls.screen_live);
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::ControlScreen(request)) => {
                record(FakeCallCommand::ControlScreen(request));
            }
            Input::Request(CallControlRequest::MarkShare(mark)) => {
                record(FakeCallCommand::MarkShare(mark.clone()));
                let by = detail.members.own.as_ref();
                let by = by.map(|own| own.user_id.clone()).unwrap_or_default();
                detail.share_marks.push(ShownMark { by, mark });
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::StartStreamShare) => {
                record(FakeCallCommand::ShareStream);
                detail.controls.stream_waiting = true;
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::ListShareSounds) => {
                detail.controls.share_sounds = Some(fake_sounds());
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::StartCameraShare(id)) => {
                let camera = detail.controls.cameras.iter().find(|camera| camera.id == id);
                let shown = camera.map(|camera| ShareIndicator::for_camera(&camera.label));
                record(FakeCallCommand::ShareCamera(id));
                detail.controls.screen_live = shown.is_some();
                detail.controls.screen_indicator = shown;
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::StartSoundShare(scope)) => {
                record(FakeCallCommand::ShareSound(scope.clone()));
                detail.controls.screen_live = true;
                detail.controls.screen_indicator = Some(ShareIndicator::for_sound(scope));
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::StopScreenShare) => {
                record(FakeCallCommand::StopShare);
                end_share(&mut detail);
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::SetShareAudio(scope)) => {
                record(FakeCallCommand::ShareAudio(scope.clone()));
                if detail.controls.screen_live {
                    share_screen(&mut detail, scope);
                    status.publish_detail(detail.clone());
                }
            }
            Input::Request(CallControlRequest::SetSharePaused(paused)) => {
                record(FakeCallCommand::SharePaused(paused));
                detail.controls.screen_paused = paused && detail.controls.screen_live;
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::SetFollowActiveTab(on)) => {
                record(FakeCallCommand::FollowActiveTab { on });
                detail.controls.follow_active_tab = on;
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::WatchShare { user_id, watched }) => {
                watch_share(&calls, &mut detail, user_id, watched);
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::PreviewShare { user_id, on }) => {
                preview_share(&calls, &mut detail, user_id, on);
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::RetryPaused { user_id, track }) => {
                detail
                    .paused
                    .retain(|it| it.participant.user_id != user_id || it.track != track);
                port.log_request("retry_paused");
                record(FakeCallCommand::RetryPaused { user_id, track });
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::ListDevices) => {
                record(FakeCallCommand::ListDevices);
                detail.controls.microphones = FAKE_MICROPHONES.to_vec();
                detail.controls.cameras = FAKE_CAMERAS.to_vec();
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::ChangeMicrophone(device)) => {
                record(FakeCallCommand::ChooseMicrophone(device.clone()));
                detail.controls.microphone_device = device;
                status.publish_detail(detail.clone());
            }
            Input::Request(CallControlRequest::ChangeCamera(device)) => {
                record(FakeCallCommand::ChooseCamera(device.clone()));
                detail.controls.camera_device = device;
                status.publish_detail(detail.clone());
            }
            Input::Request(other) => {
                tracing::debug!(?other, "the fake call ignores this control");
            }
            Input::Connection(event) => {
                apply_connection(&mut detail, event);
                if detail.call.state == CallState::Idle {
                    break;
                }
                status.publish_detail(detail.clone());
            }
        }
    }
    lock(&calls).connection = None;
    status.publish_detail(CallDetail::default());
}

struct FilesOfRoom {
    port: FakePort,
    room_id: String,
}

impl crate::client_port::CallFiles for FilesOfRoom {
    fn file_of(
        &self,
        event_id: String,
    ) -> BoxFuture<'static, Result<Option<photon_client::SentFile>, ClientPortError>> {
        let file = self.port.client.file_of(&self.room_id, &event_id);
        Box::pin(std::future::ready(Ok(file)))
    }

    fn fetch(
        &self,
        media: photon_client::Media,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        use crate::client_port::MessagesPort as _;

        self.port.fetch_media(media, photon_client::MediaSize::Full)
    }
}
