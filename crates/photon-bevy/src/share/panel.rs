//! The Bevy GUI's screen-share area behind the contract (spec 016 step 13).
//!
//! It keeps the share and the prompt the core last handed over. The call bar and the share
//! indicator still draw from the call task's [`crate::call::controls::ControlsStatus`] until
//! the call bar moves into the core; this panel is where they will read the core's
//! view-model from.

use photon_api::frontend::ScreenShareView;
use photon_api::share::{SharePromptVm, ShareVm};

/// The Bevy GUI's screen-share view.
#[derive(Debug, Default)]
pub struct ScreenSharePanel {
    share: Option<ShareVm>,
    prompt: Option<SharePromptVm>,
}

impl ScreenSharePanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The share the core last handed over; `None` while nothing is shared.
    #[must_use]
    pub const fn shown_share(&self) -> Option<&ShareVm> {
        self.share.as_ref()
    }

    /// The prompt the core last handed over; `None` when there is nothing to say.
    #[must_use]
    pub const fn shown_prompt(&self) -> Option<&SharePromptVm> {
        self.prompt.as_ref()
    }
}

impl ScreenShareView for ScreenSharePanel {
    fn show_share(&mut self, share: Option<&ShareVm>) {
        self.share = share.cloned();
    }

    fn show_share_prompt(&mut self, prompt: Option<&SharePromptVm>) {
        self.prompt = prompt.copied();
    }
}
