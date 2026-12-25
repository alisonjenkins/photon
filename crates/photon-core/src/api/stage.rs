//! [`StageApi`](photon_api) for [`Core`].

use std::sync::Arc;

use futures_channel::mpsc::unbounded;
use futures_util::StreamExt as _;
use futures_util::future::Abortable;
use futures_util::future::join;
use photon_api::events::Event;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::calls::Call;
use photon_api::calls::Joined;
use photon_api::session::BoxFuture;
use photon_api::stage::StageApi;
use photon_api::stage::StageVm;
use photon_api::strings::MessageId;
use tracing::Instrument;

use crate::Core;
use crate::call::controls::CallControlRequest;
use crate::call::stage::Speakers;
use crate::client_port::CallsPort;

impl<P: CallsPort + Clone + Send + 'static> StageApi for Core<P> {
    fn stage(&self) -> &Observable<StageVm> {
        self.calls.stage().vm()
    }

    fn set_stage(&self, call: &Call<Joined>, on: bool) -> BoxFuture<()> {
        self.calls.stage().ask_stage(on);
        self.send_stage(call, tracing::info_span!("call.set_stage", on))
    }

    fn let_speak(&self, call: &Call<Joined>, user: &UserId, on: bool) -> BoxFuture<()> {
        self.calls.stage().ask_speaker(user, on);
        self.send_stage(call, tracing::info_span!("call.let_speak", on))
    }
}

impl<P: CallsPort> Core<P> {
    /// Follow the stage of the call in `room`, which `me` is in now, until the call is over.
    pub(super) fn follow_stage(&self, room: &RoomId, me: &UserId) -> BoxFuture<()> {
        let (tell, mut told) = unbounded();
        let follows = self.port.follow_call_stage(room.as_str().to_owned(), tell);
        let calls = Arc::downgrade(&self.calls);
        let me = me.clone();
        Box::pin(async move {
            let Some(registration) = calls
                .upgrade()
                .map(|calls| calls.stage().begin(me.as_str()))
            else {
                return;
            };
            let mut last = Speakers::default();
            let hears = async {
                while let Some(stage) = told.next().await {
                    let Some(calls) = calls.upgrade() else {
                        return;
                    };
                    let (speakers, lets) = calls.stage().heard(stage);
                    // A call begins with everybody heard, and most have no stage.
                    if speakers != last {
                        last = speakers.clone();
                        calls.send(CallControlRequest::SetSpeakers(speakers));
                    }
                    if lets {
                        calls.say(Event::Toast(MessageId::MaySpeakNow));
                    }
                }
            };
            // Ended by the end of the call.
            let _ = Abortable::new(join(follows, hears), registration).await;
        })
    }
}

impl<P: CallsPort + Clone + Send + 'static> Core<P> {
    /// Tell the room the stage as it was last asked for, unless the call ends before its turn
    /// comes: what is held then is not about this call.
    fn send_stage(&self, call: &Call<Joined>, span: tracing::Span) -> BoxFuture<()> {
        let room = call.room().to_string();
        let port = self.port.clone();
        let calls = Arc::clone(&self.calls);
        let asked_in = calls.stage().call();
        Box::pin(
            async move {
                let sending = Arc::clone(calls.stage().sending());
                let _turn = sending.lock().await;
                let invited = calls.stage().invited();
                if calls.stage().call() != asked_in {
                    tracing::info!("the call is over, and the stage stays as it was");
                    return;
                }
                if let Err(error) = port.set_call_stage(room, invited).await {
                    tracing::warn!(%error, "the stage was not changed");
                    calls.stage().not_sent();
                    calls.say(Event::Toast(MessageId::StageNotChanged));
                }
            }
            .instrument(span),
        )
    }
}
