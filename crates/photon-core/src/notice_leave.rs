//! The browser's leave to show notifications, and its row on the notifications page.
//!
//! A desktop shows what it is given. A page has to be allowed by the user first, and only the
//! browser can ask. While it has not, or after a no, the page of settings says so.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::settings::Edit;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;

use crate::settings::SettingsService;
use crate::settings::sections::notifications::PAGE;

const ROW: &str = "browser-leave";
const ASK: &str = "browser-leave-ask";

/// Whether notifications may show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    Given,
    Refused,
    /// The user has not been asked, or closed the question.
    NotAsked,
}

/// Where notifications need leave.
pub trait NoticeLeave: Send + Sync {
    fn now(&self) -> Leave;
    /// Have the user asked. Returns at once and runs `answered` when they said yes or no.
    fn ask(&self, answered: Box<dyn FnOnce() + Send>);
}

/// What tells of the leave, where one is needed.
#[derive(Default)]
pub struct LeaveRow(Mutex<Option<Arc<dyn NoticeLeave>>>);

impl std::fmt::Debug for LeaveRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LeaveRow").finish_non_exhaustive()
    }
}

impl LeaveRow {
    /// Ask `leave` from now on, and show how things stand in `settings`.
    pub(crate) fn follow(&self, leave: Arc<dyn NoticeLeave>, settings: &SettingsService) {
        publish(leave.as_ref(), settings);
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(leave);
    }

    /// Show how things stand now: the user may have changed it in the browser.
    pub(crate) fn show(&self, settings: &SettingsService) {
        if let Some(leave) = self.leave() {
            publish(leave.as_ref(), settings);
        }
    }

    pub(crate) fn takes(row: &str) -> bool {
        row == ROW
    }

    /// Apply `edit` to the row.
    pub(crate) fn edit(
        &self,
        edit: &Edit,
        settings: &Arc<SettingsService>,
    ) -> Result<(), SettingsEditError> {
        let leave = self
            .leave()
            .filter(|_| *edit == Edit::Action(ASK))
            .ok_or_else(|| SettingsEditError::UnknownRow {
                page: PAGE.id.to_owned(),
                row: ROW.to_owned(),
            })?;
        let settings = Arc::clone(settings);
        let answers = Arc::clone(&leave);
        leave.ask(Box::new(move || publish(answers.as_ref(), &settings)));
        Ok(())
    }

    fn leave(&self) -> Option<Arc<dyn NoticeLeave>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn publish(leave: &dyn NoticeLeave, settings: &SettingsService) {
    let row = match leave.now() {
        Leave::Given => None,
        Leave::Refused => Some(
            Row::note(ROW, "Your browser blocks Photon's notifications")
                .hint("Allow them in the browser's settings for this page."),
        ),
        Leave::NotAsked => Some(
            Row::note(ROW, "Your browser asks before it shows notifications")
                .hint("Nothing pops up until you allow it.")
                .action(ASK, "Allow…"),
        ),
    };
    settings.show_above(PAGE.id, "browser-leave", row.into_iter().collect());
}
