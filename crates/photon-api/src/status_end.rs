//! A status that goes away by itself, at a time or on the day its writer is back (B113).

use photon_text::tr;
use std::sync::Arc;

use crate::observable::Observable;
use crate::profiles::{ProfileSaveFailure, StatusVm};
use crate::session::{BoxFuture, Session, SignedIn};

/// When a status goes away.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum StatusEnd {
    /// When the status it replaces would have; never, when that had no end.
    #[default]
    Kept,
    Never,
    HalfHour,
    Hour,
    FourHours,
    /// At the next midnight.
    Today,
    /// When Monday starts.
    ThisWeek,
    /// When this day starts, written `2027-01-04`.
    BackOn(String),
}

impl StatusEnd {
    /// The ends a picker offers, in order. The day of the last is typed after it is picked.
    pub const OFFERED: [Self; 7] = [
        Self::Never,
        Self::HalfHour,
        Self::Hour,
        Self::FourHours,
        Self::Today,
        Self::ThisWeek,
        Self::BackOn(String::new()),
    ];

    /// The end's name, as a picker's button shows it: marked when it is the one picked.
    #[must_use]
    pub fn picker_label(&self, picked: bool) -> &'static str {
        match (self, picked) {
            (Self::Kept, _) => "",
            (Self::Never, false) => tr!("When I change it"),
            (Self::Never, true) => tr!("✓ When I change it"),
            (Self::HalfHour, false) => tr!("In 30 minutes"),
            (Self::HalfHour, true) => tr!("✓ In 30 minutes"),
            (Self::Hour, false) => tr!("In 1 hour"),
            (Self::Hour, true) => tr!("✓ In 1 hour"),
            (Self::FourHours, false) => tr!("In 4 hours"),
            (Self::FourHours, true) => tr!("✓ In 4 hours"),
            (Self::Today, false) => tr!("After today"),
            (Self::Today, true) => tr!("✓ After today"),
            (Self::ThisWeek, false) => tr!("After this week"),
            (Self::ThisWeek, true) => tr!("✓ After this week"),
            (Self::BackOn(_), false) => tr!("On the day I'm back"),
            (Self::BackOn(_), true) => tr!("✓ On the day I'm back"),
        }
    }
}

/// The signed-in user's status that goes away, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEndVm {
    pub status: StatusVm,
    /// Such as "Monday 4 January 2027, 00:00".
    pub when: Arc<str>,
}

impl StatusEndVm {
    /// When `status` goes away; `None` when it is another one, written elsewhere since.
    #[must_use]
    pub fn when_of(&self, status: Option<&StatusVm>) -> Option<&str> {
        (status == Some(&self.status)).then_some(self.when.as_ref())
    }
}

/// What the core offers for statuses that end.
///
/// The end is this device's to keep, as a profile has no place for one. If Photon is not
/// running then, the status goes the next time it is. A status that was changed since, here
/// or elsewhere, is left alone.
pub trait StatusEndApi: Sized {
    /// The signed-in user's status that goes away; `None` when it stays.
    fn status_end(&self) -> &Observable<Option<StatusEndVm>>;

    /// Save the signed-in user's status and when it ends. Both parts unset, or blank, removes
    /// the status. Once saved, [`Self::wait_status_end`] is to be asked again.
    fn save_status(
        &self,
        session: &Session<SignedIn>,
        emoji: Option<String>,
        text: Option<String>,
        end: StatusEnd,
    ) -> BoxFuture<Result<(), ProfileSaveFailure>>;

    /// Wait for the end of the status and take it away. `None` with nothing to wait for, or a
    /// wait running. A GUI asks after signing in and after a save, and must run the future; it
    /// ends when the status is gone, changed, or the user signs out.
    fn wait_status_end(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;
}
