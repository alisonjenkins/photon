//! The calls page's row for turning other apps down while people speak (spec 021 B30), and
//! what follows it through a call.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::calls::{CallStatus, CallVm};
use photon_api::settings::Row;
use photon_api::share::SharedAudio;
use photon_platform::other_apps::{OtherApps, OthersLevel};
use serde::{Deserialize, Serialize};

use super::calls::{CallsPage, holds_call};
use crate::settings::{Setting, SettingsService};

pub(super) const LOWER_OTHERS: &str = "lower-others";

/// How far other apps are turned down while people speak. Not at all until asked for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct KeptLowerOthers {
    by: LowerBy,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LowerBy {
    #[default]
    Nothing,
    ALittle,
    ALot,
}

impl LowerBy {
    /// In the order the row offers them.
    const ALL: [Self; 3] = [Self::Nothing, Self::ALittle, Self::ALot];

    /// What is left of an app's volume, in percent.
    const fn leaves(self) -> Option<u8> {
        match self {
            Self::Nothing => None,
            Self::ALittle => Some(50),
            Self::ALot => Some(20),
        }
    }
}

impl KeptLowerOthers {
    /// The choice at `index` of the row.
    pub(super) fn at(index: usize) -> Option<Self> {
        LowerBy::ALL.get(index).map(|by| Self { by: *by })
    }
}

impl Setting for KeptLowerOthers {
    const KEY: &'static str = "lower_others";
}

/// Tells the desktop's other apps how loud to play as the call and the choice change.
#[derive(Default)]
pub(super) struct LowerOthers {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Set once by the frontend; until then there is nothing to turn down.
    apps: Option<Arc<dyn OtherApps>>,
    in_call: bool,
    spoken: bool,
    by: LowerBy,
    /// What the apps were last told.
    told: OthersLevel,
}

impl State {
    const fn level(&self) -> OthersLevel {
        match self.by.leaves() {
            Some(percent) if self.in_call && self.spoken => OthersLevel::Lowered(percent),
            Some(_) if self.in_call => OthersLevel::Full,
            Some(_) | None => OthersLevel::LeftAlone,
        }
    }
}

impl std::fmt::Debug for LowerOthers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LowerOthers")
            .field("offered", &self.is_offered())
            .finish_non_exhaustive()
    }
}

impl LowerOthers {
    /// Whether this platform can turn other apps down.
    pub(super) fn is_offered(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.apps.is_some()
    }

    /// Makes `change`, and tells the apps when what they were told no longer holds.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut state);
        let level = state.level();
        if level != state.told
            && let Some(apps) = state.apps.clone()
        {
            state.told = level;
            // Told under the lock, so that two changes racing cannot reach them out of order.
            apps.set(level);
        }
        drop(state);
    }
}

/// Whether someone in `call` other than `me` speaks and the user hears them.
fn someone_is_heard(call: &CallVm, me: Option<&str>) -> bool {
    !call.mute.deafened
        && call.participants.iter().any(|row| {
            let silenced = call
                .volumes
                .iter()
                .any(|(user, volume)| *user == row.user && volume.percent() == 0);
            row.speaking && me != Some(row.user.as_str()) && !silenced
        })
}

/// Whether this device shares sound. Turning an app down then turns it down for everyone who
/// watches, so it is left alone.
fn shares_sound(call: &CallVm) -> bool {
    call.local_share
        .as_ref()
        .is_some_and(|share| share.audio != SharedAudio::None)
}

impl CallsPage {
    /// The call changed, and `me` is this user in it: turn other apps down or up with it.
    pub(crate) fn lower_others_in(&self, call: &CallVm, me: Option<&str>) {
        // A call that failed waits to be left, perhaps all night.
        let running = holds_call(call) && !matches!(call.status, CallStatus::Failed(_));
        let spoken = running && someone_is_heard(call, me) && !shares_sound(call);
        self.lower_others.change(|state| {
            state.in_call = running;
            state.spoken = spoken;
        });
    }

    /// Turn `apps` down as the page says, and show the row for it.
    pub(crate) fn use_other_apps(&self, apps: Arc<dyn OtherApps>) {
        self.lower_others.change(|state| state.apps = Some(apps));
        self.show_again();
    }

    /// Whether other apps are turned down while people speak.
    pub(crate) fn lowers_others(&self) -> bool {
        let state = self.lower_others.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.apps.is_some() && state.by.leaves().is_some()
    }

    /// Give other apps their volume back, and wait until they have it.
    pub(crate) fn let_other_apps_be(&self) {
        let mut state = self
            .lower_others
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let apps = state.apps.take();
        drop(state);
        drop(apps);
    }

    /// The row, where the platform can do it. The choice kept in `settings` holds from here on.
    pub(super) fn lower_others_row(&self, settings: &SettingsService) -> Option<Row> {
        let by = settings.value::<KeptLowerOthers>().unwrap_or_default().by;
        self.lower_others.change(|state| state.by = by);
        if !self.lower_others.is_offered() {
            return None;
        }
        let selected = LowerBy::ALL.iter().position(|listed| *listed == by);
        let options = ["Off", "A little (to half)", "A lot (to a fifth)"];
        Some(
            Row::choice(
                LOWER_OTHERS,
                "Turn other apps down while people speak",
                options,
                selected.unwrap_or_default(),
            )
            .hint(
                "Games and music go quiet when someone in the call talks, and come back a moment \
                 after. Not while you share your screen with sound, as those who watch would \
                 hear it too.",
            ),
        )
    }
}
