//! [`ShareApi`](photon_api) for [`Core`].

use crate::Core;
use crate::call::controls::CallControlRequest;
use crate::call::controls::CutShare;
use crate::call::share_marks;
use crate::calls;
use photon_api::UserId;
use photon_api::calls::Call;
use photon_api::calls::CallDevice;
use photon_api::calls::Joined;
use photon_api::frames::FrameTarget;
use photon_api::share::ShareApi;
use photon_api::share::ShareSoundVm;
use photon_api::share_cut::SharePart;
use photon_api::share_zoom::Point;

impl<P> ShareApi for Core<P> {
    #[tracing::instrument(name = "share.start_screen", skip_all)]
    fn start_screen_share(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::StartScreenShare);
    }

    #[tracing::instrument(name = "share.start_camera", skip_all)]
    fn share_camera(&self, _call: &Call<Joined>, camera: &CallDevice) {
        let id = camera.id.to_string();
        self.calls.send(CallControlRequest::StartCameraShare(id));
    }

    #[tracing::instrument(name = "share.list_sounds", skip_all)]
    fn list_share_sounds(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::ListShareSounds);
    }

    #[tracing::instrument(name = "share.start_sound", skip_all)]
    fn share_sound(&self, _call: &Call<Joined>, sound: &ShareSoundVm) {
        let (_, detail) = self.calls.detail();
        let Some(scope) = calls::share_sounds::scope_of(&detail.controls, sound) else {
            tracing::warn!("the sound to share is not among those found");
            return;
        };
        self.calls.send(CallControlRequest::StartSoundShare(scope));
    }

    #[tracing::instrument(name = "share.start_part", skip_all)]
    fn start_part_share(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::CutShare(CutShare::Hold));
        self.calls.send(CallControlRequest::StartScreenShare);
    }

    #[tracing::instrument(name = "share.choose_part", skip_all, fields(choosing = choosing))]
    fn choose_share_part(&self, _call: &Call<Joined>, choosing: bool) {
        self.calls
            .send(CallControlRequest::CutShare(CutShare::Choose(choosing)));
    }

    #[tracing::instrument(name = "share.send_part", skip_all, fields(whole = part.is_none()))]
    fn send_share_part(&self, _call: &Call<Joined>, part: Option<SharePart>) {
        self.calls
            .send(CallControlRequest::CutShare(CutShare::Send(part)));
    }

    #[tracing::instrument(name = "share.start_stream", skip_all)]
    fn start_stream_share(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::StartStreamShare);
    }

    #[tracing::instrument(name = "share.stop", skip_all)]
    fn stop_share(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::StopScreenShare);
    }

    #[tracing::instrument(name = "share.next_audio", skip_all)]
    fn next_share_audio(&self, _call: &Call<Joined>) {
        let (_, detail) = self.calls.detail();
        let scope = calls::next_share_audio(&detail.controls);
        tracing::debug!(choice = scope_kind(&scope), "share audio chosen");
        self.calls.send(CallControlRequest::SetShareAudio(scope));
    }

    #[tracing::instrument(name = "share.follow_active_tab", skip_all, fields(on = on))]
    fn set_follow_active_tab(&self, _call: &Call<Joined>, on: bool) {
        self.calls.send(CallControlRequest::SetFollowActiveTab(on));
    }

    #[tracing::instrument(name = "share.mark", skip_all, fields(points = line.len()))]
    fn mark_share(&self, _call: &Call<Joined>, on: &FrameTarget, line: &[Point]) {
        let (_, detail) = self.calls.detail();
        if let Some(mark) = share_marks::drawn(&detail, on, line) {
            self.calls.send(CallControlRequest::MarkShare(mark));
        }
    }

    #[tracing::instrument(name = "share.pause", skip_all, fields(paused = paused))]
    fn set_share_paused(&self, _call: &Call<Joined>, paused: bool) {
        self.calls.send(CallControlRequest::SetSharePaused(paused));
    }

    #[tracing::instrument(name = "share.watch", skip_all, fields(%user, watched = watched))]
    fn watch_share(&self, _call: &Call<Joined>, user: &UserId, watched: bool) {
        self.calls.send(CallControlRequest::WatchShare {
            user_id: user.as_str().to_owned(),
            watched,
        });
    }

    #[tracing::instrument(name = "share.preview", skip_all, fields(%user, on = on))]
    fn preview_share(&self, _call: &Call<Joined>, user: &UserId, on: bool) {
        self.calls.send(CallControlRequest::PreviewShare {
            user_id: user.as_str().to_owned(),
            on,
        });
    }
}

/// The kind of audio scope, for the log: an application's name stays out of it.
const fn scope_kind(scope: &photon_platform::AudioScope) -> &'static str {
    match scope {
        photon_platform::AudioScope::Application { .. } => "application",
        photon_platform::AudioScope::SystemMix => "system_mix",
        photon_platform::AudioScope::NoAudio => "none",
    }
}

#[cfg(test)]
mod tests {
    use super::scope_kind;
    use photon_platform::AudioScope;

    #[test]
    fn the_log_names_each_audio_scope_kind_and_never_the_application() {
        let app = AudioScope::Application {
            name: "example-app".to_owned(),
            stream: None,
        };
        assert_eq!(scope_kind(&app), "application");
        assert_eq!(scope_kind(&AudioScope::SystemMix), "system_mix");
        assert_eq!(scope_kind(&AudioScope::NoAudio), "none");
    }
}
