//! [`WatchTogetherApi`](photon_api) for [`Core`].

use std::time::Duration;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::calls::Call;
use photon_api::calls::Joined;
use photon_api::media::MediaKey;
use photon_api::watch_together::TogetherVm;
use photon_api::watch_together::WatchTogetherApi;
use photon_matrixrtc::watch_word::Showing;

use crate::Core;
use crate::call::controls::CallControlRequest;
use crate::call::watch_together::WatchRequest;
use crate::clip_in_hand::Standing;

impl<P> WatchTogetherApi for Core<P> {
    fn watching_together(&self) -> &Observable<Option<TogetherVm>> {
        self.calls.together().vm()
    }

    #[tracing::instrument(name = "call.show_video", skip_all)]
    fn show_to_call(&self, _call: &Call<Joined>, event: &EventId) {
        let open = self.timeline.vm().snapshot().room.clone();
        if open.is_none() || open != self.calls.vm().snapshot().room {
            tracing::warn!("only a video of the call's own room can be shown to it");
            return;
        }
        self.show_all(event.to_string(), false, Duration::ZERO);
    }

    #[tracing::instrument(name = "call.watch_together", skip(self, _call))]
    fn watch_together(&self, _call: &Call<Joined>, on: bool) {
        let wants = if on { WatchRequest::Join } else { WatchRequest::Leave };
        self.calls.send(CallControlRequest::WatchTogether(wants));
    }
}

impl<P> Core<P> {
    fn show_all(&self, event_id: String, playing: bool, at: Duration) {
        let showing = Showing {
            event_id,
            playing,
            at,
        };
        self.calls
            .send(CallControlRequest::WatchTogether(WatchRequest::Show(showing)));
    }

    /// The user plays the video `key`: so do those who watch it with them.
    pub(crate) fn play_for_all(&self, key: &MediaKey, from: Option<Duration>) {
        if let Some(event_id) = self.calls.together().watched(key) {
            let at = from.unwrap_or_else(|| match self.media.videos.hand.standing(key) {
                Standing::Here { at, .. } => at,
                _ => Duration::ZERO,
            });
            self.show_all(event_id, true, at);
        }
    }

    /// The user paused the video in hand: so do those who watch it with them.
    pub(crate) fn pause_for_all(&self) {
        let Some((key, _)) = self.media.videos.hand.now() else {
            return;
        };
        if let Some(event_id) = self.calls.together().watched(&key)
            && let Standing::Here { at, .. } = self.media.videos.hand.standing(&key)
        {
            self.show_all(event_id, false, at);
        }
    }
}
