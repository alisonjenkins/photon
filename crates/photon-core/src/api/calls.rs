//! [`CallApi`](photon_api) for [`Core`].

use crate::Core;
use crate::call::controls::CallControlRequest;
use crate::client_port::CallsPort;
use crate::client_port::ClientPortError;
use photon_api::Millis;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::Volume;
use photon_api::calls::Call;
use photon_api::calls::CallApi;
use photon_api::calls::CallFailure;
use photon_api::calls::CallStatus;
use photon_api::calls::CallVm;
use photon_api::calls::DeviceKind;
use photon_api::calls::Idle;
use photon_api::calls::JoinFailed;
use photon_api::calls::Joined;
use photon_api::calls::UnsupportedTrack;
use photon_api::frames::FrameSink;
use photon_api::frames::FrameTarget;
use photon_api::frames::TileSight;
use photon_api::ringing::CallKind;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::CallIntent;
use std::sync::Arc;
use tracing::Instrument;

/// Ring or notify the others of the call this device just started. The call goes on without.
fn announce(
    sent: photon_platform::BoxFuture<'static, Result<(), ClientPortError>>,
    room: &RoomId,
) -> photon_platform::BoxFuture<'static, ()> {
    let span = tracing::info_span!("call.announce", %room);
    Box::pin(
        async move {
            if let Err(error) = sent.await {
                tracing::warn!(%error, "the others were not told of the call");
            }
        }
        .instrument(span),
    )
}

impl<P: CallsPort> CallApi for Core<P> {
    fn call(&self) -> &Observable<CallVm> {
        self.calls.vm()
    }

    #[tracing::instrument(name = "call.retry_paused", skip_all, fields(%user, ?track))]
    fn retry_paused(&self, _call: &Call<Joined>, user: &UserId, track: UnsupportedTrack) {
        self.calls.send(CallControlRequest::RetryPaused {
            user_id: user.as_str().to_owned(),
            track: crate::call::paused::kind_of(track),
        });
    }

    fn watch(&self) -> &Observable<photon_api::calls::WatchVm> {
        self.watch.vm()
    }

    fn watch_activity(&self, watching: bool, input: bool, now: Millis) -> Option<Millis> {
        self.watch.activity(watching, input, now)
    }

    fn show_frames(&self, sink: &mut impl FrameSink) {
        self.calls.show_frames(sink);
        self.device_check.show_frames(sink);
        self.media.films.show_frames(sink);
    }

    fn show_tile_sights(&self, sights: &[(FrameTarget, TileSight)]) {
        self.calls.show_tile_sights(sights);
    }

    fn place_voices(&self, places: &[(UserId, f32)]) {
        self.calls_page.place_voices(places);
    }

    fn idle_call(&self) -> Call<Idle> {
        Call::idle()
    }

    fn join(
        &self,
        session: &Session<SignedIn>,
        call: Call<Idle>,
        room: RoomId,
        kind: CallKind,
    ) -> BoxFuture<Result<Call<Joined>, JoinFailed>> {
        let span = tracing::info_span!("call.join", %room);
        if !self.calls.can_start() {
            tracing::warn!(parent: &span, "join refused: a call is already running");
            return Box::pin(async move {
                Err(JoinFailed {
                    call,
                    failure: CallFailure::Busy,
                })
            });
        }
        let answers = self.ringing.answered(&room);
        self.cut_off.joining();
        self.ringing.offer_cut_off(None);
        let cut_off = Arc::clone(&self.cut_off);
        self.call_log.of(&session.user().user_id);
        let call_log = Arc::clone(&self.call_log);
        let user = session.user().user_id.clone();
        let (start, released) = self.device_check.finish(&room, kind);
        let intent = match start.kind {
            CallKind::Voice => CallIntent::Audio,
            CallKind::Video => CallIntent::Video,
        };
        self.calls.start_with(start);
        self.calls.starts_in(self.rooms.is_direct(room.as_str()));
        let stage = self.follow_stage(&room, &session.user().user_id);
        let groups = self.follow_groups(&room, &session.user().user_id);
        let told = self.calls.who_tells_to_leave();
        let judged = self.port.taken_out(room.as_str().to_owned(), told);
        let shared = Arc::clone(&self.calls);
        let leaver = Arc::downgrade(&shared);
        self.calls.spawn(Box::pin(async move {
            if judged.await
                && let Some(calls) = leaver.upgrade()
            {
                calls.taken_out();
            }
        }));
        if let Some(files) = self.port.call_files(room.as_str().to_owned()) {
            let hand = Arc::clone(&self.media.videos.hand);
            let following = self.calls.together().follow(files, hand);
            self.calls.spawn(Box::pin(following.run()));
        }
        self.outgoing.over();
        // An answered call, or one with someone else in it, is theirs: the others were told.
        let me = &session.user().user_id;
        let people = self.rooms.people_in_call(room.as_str());
        let starts = !answers && people.iter().all(|user| user == me.as_str());
        let announced = starts.then(|| {
            self.port
                .announce_call(room.as_str().to_owned(), intent)
        });
        // Only a chat between two people rings.
        let rung = starts
            .then(|| self.rooms.rung_by_call(room.as_str(), me.as_str()))
            .flatten();
        let (outgoing, clock) = (Arc::clone(&self.outgoing), self.ringing.clock());
        Box::pin(
            async move {
                let joining = call.begin();
                released.await;
                match Arc::clone(&shared).join(room.as_str().to_owned()).await {
                    Ok(()) => {
                        shared.spawn(stage);
                        shared.spawn(groups);
                        cut_off.joined(&user, &room, kind);
                        call_log.joined(&room, kind, starts);
                        if let Some(announced) = announced {
                            shared.spawn(announce(announced, &room));
                        }
                        if let Some(name) = rung {
                            let calls = Arc::clone(&shared);
                            let held = move || {
                                let status = &calls.vm().snapshot().status;
                                !matches!(status, CallStatus::Idle | CallStatus::Failed(_))
                            };
                            let ringing = outgoing.rings(room.clone(), name, clock, held);
                            shared.spawn(Box::pin(ringing));
                        }
                        Ok(joining.connected(room))
                    }
                    Err(failure) => {
                        tracing::warn!(%failure, "call join failed");
                        Err(JoinFailed {
                            call: joining.failed(),
                            failure,
                        })
                    }
                }
            }
            .instrument(span),
        )
    }

    fn leave(&self, call: Call<Joined>) -> BoxFuture<Call<Idle>> {
        self.cut_off.forget();
        self.outgoing.over();
        self.call_log.left();
        let left = self.calls.leave();
        Box::pin(
            async move {
                left.await;
                call.left()
            }
            .instrument(tracing::info_span!("call.leave")),
        )
    }

    #[tracing::instrument(name = "call.set_microphone_muted", skip_all, fields(muted = muted))]
    fn set_microphone_muted(&self, _call: &Call<Joined>, muted: bool) {
        self.calls.send(CallControlRequest::SetMuted(muted));
    }

    #[tracing::instrument(name = "call.set_deafened", skip_all, fields(deafened = deafened))]
    fn set_deafened(&self, _call: &Call<Joined>, deafened: bool) {
        self.calls.send(CallControlRequest::SetDeafened(deafened));
    }

    #[tracing::instrument(name = "call.set_topic", skip_all, fields(length = topic.len()))]
    fn set_call_topic(&self, _call: &Call<Joined>, topic: &str) {
        self.calls
            .send(CallControlRequest::SetTopic(topic.to_owned()));
    }

    #[tracing::instrument(name = "call.set_camera_on", skip_all, fields(on = on))]
    fn set_camera_on(&self, _call: &Call<Joined>, on: bool) {
        self.calls.send(CallControlRequest::SetCameraOn(on));
    }

    #[tracing::instrument(name = "call.list_devices", skip_all)]
    fn list_devices(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::ListDevices);
        self.speakers.look_up();
    }

    #[tracing::instrument(name = "call.choose_device", skip_all, fields(?kind))]
    fn choose_device(&self, _call: &Call<Joined>, kind: DeviceKind, device: Option<Arc<str>>) {
        self.keep_device(kind, device.as_deref());
        let id = device.as_deref().map(str::to_owned);
        match kind {
            DeviceKind::Microphone => self.calls.send(CallControlRequest::ChangeMicrophone(id)),
            DeviceKind::Camera => self.calls.send(CallControlRequest::ChangeCamera(id)),
            // Everything plays through it, so keeping it is all there is to do.
            DeviceKind::Speaker => {}
        }
    }

    #[tracing::instrument(name = "call.hear_first", skip_all, fields(%user, first))]
    fn hear_first(&self, user: &UserId, first: bool) {
        if let Err(error) = self.calls_page.hear_first(user, first) {
            tracing::warn!(%error, "whom to hear over the others holds until the next start only");
        }
        self.calls.heard_first_changed();
    }

    #[tracing::instrument(name = "call.set_participant_volume", skip_all, fields(%user, percent = volume.percent()))]
    fn set_participant_volume(&self, _call: &Call<Joined>, user: &UserId, volume: Volume) {
        let percent = u16::from(volume.percent());
        if let Err(error) = self.calls_page.keep_volume(user.as_str(), percent) {
            tracing::warn!(%error, "the volume holds until the next start only");
        }
        self.calls.send(CallControlRequest::SetVolume {
            user_id: user.as_str().to_owned(),
            percent,
        });
    }
}
