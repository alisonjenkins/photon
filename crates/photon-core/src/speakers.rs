//! The speaker everything plays through: calls and sounds alike (spec 021 T013).
//!
//! The choice holds outside a call and between launches. It is picked on the calls settings
//! page and in a call's device picker, which show the same list.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use photon_api::calls::CallDevice;
use photon_api::settings::{Edit, SettingsEditError};
use photon_platform::speakers::SpeakerOutput;
use photon_types::MediaDevice;

use crate::calls::CallShared;
use crate::settings::SettingsError;
use crate::settings::sections::calls::{CallsPage, SPEAKER, saved_error, unknown_row};

/// What there is to pick from and what is picked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeakerChoice {
    /// The speakers found last, and the picked one even while it is away.
    pub listed: Arc<[CallDevice]>,
    /// The id of the picked speaker; `None` is the system default.
    pub chosen: Option<Arc<str>>,
}

impl SpeakerChoice {
    /// `found` with `kept` as the one picked. A picked speaker that is away stays on the
    /// list, so the list always says what is picked.
    fn new(found: &[CallDevice], kept: Option<&CallDevice>) -> Self {
        let away = kept.filter(|kept| found.iter().all(|speaker| speaker.id != kept.id));
        let away = away.map(|kept| CallDevice {
            id: Arc::clone(&kept.id),
            label: format!("{} (not connected)", kept.label).into(),
        });
        Self {
            listed: found.iter().cloned().chain(away).collect(),
            chosen: kept.map(|kept| Arc::clone(&kept.id)),
        }
    }
}

/// Lists the speakers, keeps the choice and applies it to the platform's output.
pub struct Speakers {
    page: Arc<CallsPage>,
    calls: Arc<CallShared>,
    /// Set once by the frontend; until then no speaker is offered.
    output: Mutex<Option<Arc<dyn SpeakerOutput>>>,
    /// Found by the last listing. Held while the choice is shown, so that a listing and a
    /// choice cannot leave the older one on screen.
    found: Mutex<Arc<[CallDevice]>>,
}

impl std::fmt::Debug for Speakers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Speakers")
            .field("offered", &self.output().is_some())
            .finish_non_exhaustive()
    }
}

impl Speakers {
    pub(crate) fn new(page: Arc<CallsPage>, calls: Arc<CallShared>) -> Self {
        Self {
            page,
            calls,
            output: Mutex::new(None),
            found: Mutex::default(),
        }
    }

    fn output(&self) -> Option<Arc<dyn SpeakerOutput>> {
        let output = self.output.lock().unwrap_or_else(PoisonError::into_inner);
        output.clone()
    }

    /// Offer the speakers of `output`, and play through the one picked in an earlier run.
    pub fn use_output(&self, output: Arc<dyn SpeakerOutput>) {
        *self.output.lock().unwrap_or_else(PoisonError::into_inner) = Some(output);
        self.apply_kept();
    }

    /// Play through the speaker the settings keep, after either of them changed.
    pub(crate) fn apply_kept(&self) {
        let Some(output) = self.output() else { return };
        let kept = self.page.kept_speaker();
        if kept.is_some() {
            tracing::info!("playing through the speaker picked earlier");
        }
        output.choose(kept.as_ref().map(|speaker| &*speaker.id));
        self.show();
    }

    /// Look the speakers up again; the list is published once they are found.
    pub(crate) fn look_up(self: &Arc<Self>) {
        let Some(output) = self.output() else { return };
        let this: Weak<Self> = Arc::downgrade(self);
        output.list(Box::new(move |found| {
            if let Some(this) = this.upgrade() {
                this.found(&found);
            }
        }));
    }

    fn found(&self, devices: &[MediaDevice]) {
        let mut found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        *found = devices
            .iter()
            .map(|device| CallDevice {
                id: device.id.as_str().into(),
                label: device.label.as_str().into(),
            })
            .collect();
        self.publish(&found);
        drop(found);
    }

    fn show(&self) {
        let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        self.publish(&found);
        drop(found);
    }

    fn publish(&self, found: &[CallDevice]) {
        let choice = SpeakerChoice::new(found, self.page.kept_speaker().as_ref());
        self.calls.show_speakers(choice.clone());
        self.page.show_speakers(choice);
    }

    /// Play through the speaker with this id, or the system default, now and in later runs.
    ///
    /// # Errors
    /// [`SettingsError`] when the choice could not be kept; it applies until the next start.
    pub(crate) fn choose(&self, speaker: Option<&str>) -> Result<(), SettingsError> {
        let Some(output) = self.output() else {
            tracing::warn!("speaker choice ignored: this platform offers none");
            return Ok(());
        };
        let offered = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        let picked = offered
            .iter()
            .find(|offered| Some(&*offered.id) == speaker)
            .cloned();
        drop(offered);
        // One that is away can only be the one already picked.
        let picked = picked.or_else(|| {
            self.page
                .kept_speaker()
                .filter(|kept| Some(&*kept.id) == speaker)
        });
        if speaker.is_some() && picked.is_none() {
            tracing::warn!("speaker choice ignored: it is not on the list");
            return Ok(());
        }
        tracing::info!(default = picked.is_none(), "speaker chosen");
        output.choose(speaker);
        let kept = self.page.keep_speaker(picked.as_ref());
        self.show();
        kept
    }

    /// Apply an edit of the calls page's speaker row.
    ///
    /// # Errors
    /// [`SettingsEditError::UnknownRow`] for an edit that picks nothing on the list,
    /// [`SettingsEditError::Save`] when the choice could not be kept.
    pub(crate) fn edit(&self, edit: &Edit) -> Result<(), SettingsEditError> {
        let Edit::Choose(index) = edit else {
            return Err(unknown_row(SPEAKER));
        };
        let listed = self.page.speakers().listed;
        let speaker = match index.checked_sub(1) {
            None => None,
            Some(at) => Some(listed.get(at).ok_or_else(|| unknown_row(SPEAKER))?),
        };
        self.choose(speaker.map(|speaker| &*speaker.id))
            .map_err(|error| saved_error(&error))
    }
}
