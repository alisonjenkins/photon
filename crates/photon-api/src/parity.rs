//! What a GUI does not offer yet, read off its [`Frontend`] (spec 017, T006).
//!
//! `just parity` prints this for each GUI: the views it declines with [`Unsupported`] and
//! why, and the [`UserAction`]s its [`Frontend::way_in`] declines and why. Parts are not
//! listed: a `*Parts` trait has no default methods (`scripts/check-view-traits.sh`), so a GUI
//! that draws a view draws every part of it or does not build.
//!
//! [`Unsupported`]: crate::Unsupported

use std::fmt::Write as _;

use crate::actions::{UserAction, WayIn};
use crate::frontend::LiveStatsView;
use crate::frontend::{
    CallView, CameraEffectsView, ComposerView, DeviceCheckView, EncryptionView, Frontend, KeymapView, MembersView,
    NotificationView, ProfileView, RingingView, CallReactionsView, RoomListView, ScreenShareView, SettingsView, SignInView,
    TimelineView, VoiceView,
};

/// One view or action a GUI does not offer, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declined {
    pub what: &'static str,
    /// The [`Reason`](crate::Reason) the GUI gave.
    pub why: String,
}

/// The views `F` declines, in window order. The reason is the name of the [`Reason`] type its
/// `Unsupported` names.
///
/// [`Reason`]: crate::Reason
#[must_use]
pub fn declined_views<F: Frontend>() -> Vec<Declined> {
    let views = [
        view::<F::SignIn>("Sign in", <F::SignIn as SignInView>::SUPPORTED),
        view::<F::RoomList>("Rooms", <F::RoomList as RoomListView>::SUPPORTED),
        view::<F::Timeline>("Timeline", <F::Timeline as TimelineView>::SUPPORTED),
        view::<F::Composer>("Composer", <F::Composer as ComposerView>::SUPPORTED),
        view::<F::Encryption>("Encryption", <F::Encryption as EncryptionView>::SUPPORTED),
        view::<F::Call>("Call", <F::Call as CallView>::SUPPORTED),
        view::<F::ScreenShare>(
            "Screen share",
            <F::ScreenShare as ScreenShareView>::SUPPORTED,
        ),
        view::<F::Settings>("Settings", <F::Settings as SettingsView>::SUPPORTED),
        view::<F::Notifications>(
            "Notifications",
            <F::Notifications as NotificationView>::SUPPORTED,
        ),
        view::<F::Keymap>("Keymap", <F::Keymap as KeymapView>::SUPPORTED),
        view::<F::Profile>("Profile", <F::Profile as ProfileView>::SUPPORTED),
        view::<F::Members>("Members", <F::Members as MembersView>::SUPPORTED),
        view::<F::Voice>("Voice", <F::Voice as VoiceView>::SUPPORTED),
        view::<F::CameraEffects>(
            "Camera effects",
            <F::CameraEffects as CameraEffectsView>::SUPPORTED,
        ),
        view::<F::DeviceCheck>(
            "Device check",
            <F::DeviceCheck as DeviceCheckView>::SUPPORTED,
        ),
        view::<F::Ringing>("Ringing", <F::Ringing as RingingView>::SUPPORTED),
        view::<F::CallReactions>(
            "Call reactions",
            <F::CallReactions as CallReactionsView>::SUPPORTED,
        ),
        view::<F::LiveStats>("Live stats", <F::LiveStats as LiveStatsView>::SUPPORTED),
    ];
    views.into_iter().flatten().collect()
}

fn view<V>(what: &'static str, supported: bool) -> Option<Declined> {
    (!supported).then(|| Declined {
        what,
        why: reason_of(std::any::type_name::<V>()),
    })
}

/// `Unsupported<path::NotYetBuilt>` gives `NotYetBuilt`; any other name is kept whole.
fn reason_of(type_name: &str) -> String {
    type_name
        .split_once('<')
        .and_then(|(_, inner)| inner.strip_suffix('>'))
        .map_or(type_name, |inner| inner.rsplit("::").next().unwrap_or(inner))
        .to_owned()
}

/// The actions `F` declines, in the order [`UserAction::ALL`] lists them.
#[must_use]
pub fn declined_actions<F: Frontend>() -> Vec<Declined> {
    UserAction::ALL
        .iter()
        .filter_map(|action| match F::way_in(*action) {
            WayIn::Declined(why) => Some(Declined {
                what: action.name(),
                why: why.to_owned(),
            }),
            WayIn::Shortcut(_) | WayIn::Control(_) | WayIn::Menu(..) => None,
        })
        .collect()
}

/// The report `just parity` prints for the GUI called `gui`.
#[must_use]
pub fn report<F: Frontend>(gui: &str) -> String {
    let views = declined_views::<F>();
    let actions = declined_actions::<F>();
    let mut out = String::new();
    let _ = writeln!(out, "{gui}");
    let _ = writeln!(out, "  views declined: {}", views.len());
    for declined in &views {
        let _ = writeln!(out, "    {:<14} {}", declined.what, declined.why);
    }
    let _ = writeln!(
        out,
        "  actions declined: {} of {}",
        actions.len(),
        UserAction::ALL.len()
    );
    for declined in &actions {
        let _ = writeln!(out, "    {:<24} {}", declined.what, declined.why);
    }
    let _ = writeln!(
        out,
        "  parts declined: none can be (a *Parts trait has no defaults, so a drawn view draws them all)"
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_is_the_type_unsupported_names() {
        assert_eq!(
            reason_of("photon_api::frontend::Unsupported<photon_api::frontend::NotYetBuilt>"),
            "NotYetBuilt"
        );
        assert_eq!(reason_of("my_gui::Panel"), "my_gui::Panel");
    }
}
