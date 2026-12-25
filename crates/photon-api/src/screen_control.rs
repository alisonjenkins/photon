//! Using the mouse and keyboard of a screen somebody shares, and letting somebody use this
//! computer's (spec 021 B41).
//!
//! One who watches a share asks, and its user lets one person at a time, for as long as all of
//! a monitor is shared and until they take it back. [`CallVm::control`] has how it stands.
//!
//! [`CallVm::control`]: crate::calls::CallVm::control

use std::sync::Arc;

pub use photon_types::screen_act::{ACROSS, NOTCH, PointerButton, ScreenAct};

use crate::calls::{Call, Joined};
use crate::frames::FrameTarget;
use crate::ids::UserId;

/// Who may use whose mouse and keyboard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenControlVm {
    /// Who asks to control the screen this device shares, the first to ask first.
    pub asking: Arc<[UserId]>,
    /// Who controls it now.
    pub controlled_by: Option<UserId>,
    pub of: ControlOf,
}

/// How far this user is with somebody else's screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ControlOf {
    #[default]
    Nobody,
    /// Its sharer was asked and has not answered. An ask nobody answers ends by itself.
    Asked(FrameTarget),
    /// Its sharer said no a moment ago, or it cannot be controlled.
    Refused(FrameTarget),
    /// What [`ScreenControlApi::act_on_screen`] is given is done on this one.
    Theirs(FrameTarget),
}

/// What the core offers for control of shared screens.
pub trait ScreenControlApi: Sized {
    /// Ask whoever shares the screen shown at `on` to let this user control it.
    fn ask_for_control(&self, call: &Call<Joined>, on: &FrameTarget);

    /// Stop controlling somebody's screen, or take the ask back.
    fn stop_control(&self, call: &Call<Joined>);

    /// Do `acts`, in order, on the screen this user controls; nothing while they control none.
    fn act_on_screen(&self, call: &Call<Joined>, acts: &[ScreenAct]);

    /// Let go of every key and button held on the screen this user controls, as when the
    /// window it shows in is left.
    fn let_go_of_screen(&self, call: &Call<Joined>);

    /// Let `user`, one of [`ScreenControlVm::asking`], use this computer's mouse and keyboard,
    /// instead of anybody who could before.
    fn allow_control(&self, call: &Call<Joined>, user: &UserId);

    /// Say no to `user`. They are not shown again for a while.
    fn refuse_control(&self, call: &Call<Joined>, user: &UserId);

    /// Nobody controls this computer any more.
    fn take_back_control(&self, call: &Call<Joined>);
}
