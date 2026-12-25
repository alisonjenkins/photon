//! [`ScreenControlApi`](photon_api) for [`Core`].

use photon_api::UserId;
use photon_api::calls::Call;
use photon_api::calls::Joined;
use photon_api::frames::FrameTarget;
use photon_api::screen_control::ScreenAct;
use photon_api::screen_control::ScreenControlApi;

use crate::Core;
use crate::call::controls::CallControlRequest;
use crate::call::screen_control::ControlRequest;
use crate::call::screen_control::shared_at;

impl<P> Core<P> {
    fn control(&self, request: ControlRequest) {
        self.calls.send(CallControlRequest::ControlScreen(request));
    }
}

impl<P> ScreenControlApi for Core<P> {
    #[tracing::instrument(name = "share.ask_for_control", skip_all)]
    fn ask_for_control(&self, _call: &Call<Joined>, on: &FrameTarget) {
        let (_, detail) = self.calls.detail();
        if let Some(whose) = shared_at(&detail, on) {
            self.control(ControlRequest::Ask(whose));
        }
    }

    #[tracing::instrument(name = "share.stop_control", skip_all)]
    fn stop_control(&self, _call: &Call<Joined>) {
        self.control(ControlRequest::Stop);
    }

    // No span and no log: it would tell when each key was pressed.
    fn act_on_screen(&self, _call: &Call<Joined>, acts: &[ScreenAct]) {
        self.control(ControlRequest::Act(acts.to_vec()));
    }

    fn let_go_of_screen(&self, _call: &Call<Joined>) {
        self.control(ControlRequest::LetGo);
    }

    #[tracing::instrument(name = "share.allow_control", skip_all)]
    fn allow_control(&self, _call: &Call<Joined>, user: &UserId) {
        self.control(ControlRequest::Allow(user.as_str().to_owned()));
    }

    #[tracing::instrument(name = "share.refuse_control", skip_all)]
    fn refuse_control(&self, _call: &Call<Joined>, user: &UserId) {
        self.control(ControlRequest::Refuse(user.as_str().to_owned()));
    }

    #[tracing::instrument(name = "share.take_back_control", skip_all)]
    fn take_back_control(&self, _call: &Call<Joined>) {
        self.control(ControlRequest::TakeBack);
    }
}
