//! [`RoomWindowApi`](photon_api) for [`Core`].

use photon_api::Millis;
use photon_api::Observable;
use photon_api::room_window::RoomWindowApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::FileToSend;
use photon_api::timeline::MarkRead;
use photon_api::timeline::OutgoingMessage;
use photon_api::timeline::SendFileFailed;
use photon_api::timeline::TimelineError;
use photon_api::timeline::TimelineVm;
use std::sync::Arc;
use tracing::Instrument;

use crate::Core;
use crate::timeline::PendingSend;
use crate::timeline::Receipting;
use crate::timeline::TimelinePort;
use crate::timeline::outgoing_text;

impl<P: TimelinePort + Clone + Send + 'static> RoomWindowApi for Core<P> {
    fn kept_room(&self) -> &Observable<TimelineVm> {
        self.kept_room.vm()
    }

    fn keep_open_room(&self) -> bool {
        if !self.timeline.can_move() || !self.port.keep_room() {
            return false;
        }
        self.media.stop_playing();
        self.media.recorder.stop();
        let moved = self.timeline.move_to(&self.kept_room);
        self.close_open_room();
        moved
    }

    fn let_go_of_room(&self) {
        self.port.let_go_of_room();
        self.kept_room.show_room(None, 0);
    }

    fn kept_room_focused(&self, focused: bool) {
        self.kept_room.focus_changed(focused);
    }

    fn load_older_in_kept_room(&self) -> Option<BoxFuture<()>> {
        let showing = self.kept_room.begin_older()?;
        let shared = Arc::clone(&self.kept_room);
        let port = self.port.clone();
        let loading = self.port.load_older_in_kept_room();
        Some(Box::pin(
            async move { shared.kept_older_done(&showing, loading.await, &port) }
                .instrument(tracing::info_span!("room_window.load_older")),
        ))
    }

    fn mark_kept_room_read(&self, now: Millis) -> MarkRead {
        match self.kept_room.begin_receipt(now) {
            Receipting::Nothing => MarkRead::Nothing,
            Receipting::Wait(due) => MarkRead::Wait(due),
            Receipting::Send { showing, latest } => {
                let shared = Arc::clone(&self.kept_room);
                let private = !self.read_receipts_shown();
                let sending = self.port.mark_read(showing.room.clone(), private);
                MarkRead::Send(Box::pin(
                    async move { shared.receipt_done(&showing, latest, sending.await) }
                        .instrument(tracing::info_span!("room_window.send_receipt")),
                ))
            }
        }
    }

    fn send_file_to_kept_room(
        &self,
        _: &Session<SignedIn>,
        file: FileToSend,
    ) -> BoxFuture<Result<(), SendFileFailed>> {
        let Some(showing) = self.kept_room.open() else {
            return Box::pin(std::future::ready(Err(SendFileFailed::NoRoomOpen)));
        };
        self.send_file_to(showing.room, file)
    }

    fn send_to_kept_room(
        &self,
        _: &Session<SignedIn>,
        message: OutgoingMessage,
    ) -> BoxFuture<Result<(), TimelineError>> {
        let Some(showing) = self.kept_room.open() else {
            return Box::pin(std::future::ready(Err(TimelineError::NoRoomOpen)));
        };
        let sent = self
            .port
            .send_message(outgoing_text(showing.room.clone(), message));
        let pending = PendingSend::begin(Arc::clone(&self.kept_room));
        Box::pin(
            async move { pending.finish(&showing.room, sent.await) }
                .instrument(tracing::info_span!("room_window.send")),
        )
    }
}
