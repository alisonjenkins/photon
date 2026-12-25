//! Asking to control a shared screen, and passing the mouse and keyboard on (spec 021 B41).

use photon_api::PhotonCore;
use photon_api::screen_control::ControlOf;

use super::Shell;
use crate::stage::StageMsg;

impl<C: PhotonCore> Shell<C> {
    /// Tell the core what `message` asks of the screen this user controls, or wants to.
    pub(super) fn control_screen(&self, message: StageMsg) {
        let Some(call) = &self.joined else {
            tracing::debug!("no screen to control: not in a call");
            return;
        };
        match message {
            StageMsg::Control(target) => match &self.core.call().snapshot().control.of {
                ControlOf::Asked(on) | ControlOf::Theirs(on) if *on == target => {
                    self.core.stop_control(call);
                }
                _ => self.core.ask_for_control(call, &target),
            },
            StageMsg::LetControl(user, true) => self.core.allow_control(call, &user),
            StageMsg::LetControl(user, false) => self.core.refuse_control(call, &user),
            StageMsg::Act(acts) => self.core.act_on_screen(call, &acts),
            StageMsg::LetGo => self.core.let_go_of_screen(call),
            _ => {}
        }
    }
}
