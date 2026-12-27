//! [`SettingsApi`](photon_api) for [`Core`].

use crate::Core;
use crate::app_lock::LockAfter;
use crate::background::BackgroundShared;
use crate::notice_leave::LeaveRow;
use crate::hidden_emoji::HiddenEmoji;
use crate::hidden_words::HiddenWords;
use crate::settings::Applied;
use crate::settings::sections::account as account_page;
use crate::settings::sections::appearance as appearance_page;
use crate::settings::sections::backup as backup_page;
use crate::settings::sections::calls as calls_page;
use crate::settings::sections::camera as camera_page;
use crate::settings::sections::language as language_row;
use crate::settings::sections::notifications as notifications_page;
use crate::settings::sections::privacy as privacy_page;
use crate::settings::sections::ring_speaker;
use crate::settings::sections::search as search_page;
use crate::settings::sections::search::KeepHistory;
use crate::settings::sections::sounds as sounds_page;
use crate::settings::sections::startup as startup_page;
use crate::settings::sections::streamer as streamer_page;
use crate::settings::sections::telemetry as telemetry_page;
use crate::settings::sections::time as time_page;
use crate::settings::sections::voice as voice_page;
use photon_api::Observable;
use photon_api::calls::CallPrefs;
use photon_api::events::Event;
use photon_api::settings::Appearance;
use photon_api::settings::Background;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::settings::SettingsEditError;
use photon_api::settings::SettingsVm;
use photon_api::sounds::SoundId;
use photon_client::KeepBack;
use std::sync::Arc;

use crate::snooze::Snoozer;
use crate::sounds::own::OwnSounds;

impl<P> Core<P> {
    /// Take `edit` of a row of the privacy page that is more than a stored value; whether it
    /// was one.
    fn edit_privacy(&self, row: &str, edit: &Edit) -> bool {
        match edit {
            Edit::Action(_) if row == privacy_page::LOCK_NOW => {
                self.events.lock().lock();
            }
            Edit::Choose(choice) if row == privacy_page::LOCK_AFTER => {
                let Some((after, _)) = LockAfter::ALL.get(*choice) else {
                    return false;
                };
                self.events.lock().lock_after(*after);
            }
            Edit::Choose(_) if row == privacy_page::SHOW_MEDIA => {
                let Some(choice) = privacy_page::picked(edit) else {
                    return false;
                };
                self.events.push(Event::ShowMedia(choice));
            }
            Edit::Text(text) if row == privacy_page::HIDDEN_WORDS => {
                let words = HiddenWords::read(text);
                if let Err(error) = self.settings.set(&words) {
                    tracing::warn!(%error, "the words to hide are not kept for the next launch");
                }
                self.hide_words(&words);
                self.privacy_page().show();
            }
            Edit::Toggle(block) if row == privacy_page::BLOCK_INVITES => {
                self.events.push(Event::BlockInvites(*block));
            }
            Edit::Action(privacy_page::SHOW_EMOJI) => {
                self.keep_hidden_emoji(&HiddenEmoji::default());
            }
            Edit::Action(action) => {
                let Some(surface) = privacy_page::surface_of(action) else {
                    return false;
                };
                self.events.push(Event::Open(surface));
            }
            _ => return false,
        }
        true
    }
}

impl<P> Core<P> {
    /// Keep messages as far back as `edit` chose. Also when the choice could not be kept: it
    /// holds until the next start.
    fn keep_history(&self, edit: &Edit) -> Result<(), SettingsEditError> {
        let chosen = match edit {
            Edit::Choose(index) => KeepBack::ALL.get(*index),
            _ => None,
        };
        let Some(&keep) = chosen else {
            return Err(SettingsEditError::UnknownRow {
                page: search_page::PAGE.id.to_owned(),
                row: search_page::KEEP_ROW.to_owned(),
            });
        };
        let kept = self.settings.set(&KeepHistory { keep });
        if !matches!(kept, Ok(Applied::Unchanged)) {
            self.settings
                .show_above(search_page::PAGE.id, "keep", vec![search_page::keep_row(keep)]);
            self.events.push(Event::ReadOlderMessages);
        }
        kept.map(drop).map_err(|error| SettingsEditError::Save {
            page: search_page::PAGE.id.to_owned(),
            reason: error.to_string(),
        })
    }
}

impl<P> SettingsApi for Core<P> {
    fn settings(&self) -> &Observable<SettingsVm> {
        self.settings.vm()
    }

    #[tracing::instrument(name = "settings.opened", skip_all)]
    fn settings_opened(&self) {
        self.speakers.look_up();
        self.spelling.show();
        self.fetched_models.show();
        self.startup.show(&self.settings);
        self.notice_leave.show(&self.settings);
        // A snooze may have ended since.
        self.events.snoozer().show();
    }

    fn background(&self) -> &Observable<Option<Arc<Background>>> {
        self.background.shown()
    }

    fn stays_when_closed(&self) -> bool {
        self.tray.is_visible()
    }

    fn show_telemetry(&self, endpoint: Option<&str>) {
        self.settings.show(telemetry_page::page(endpoint));
    }

    #[allow(clippy::too_many_lines, reason = "one arm for each page")]
    #[tracing::instrument(name = "settings.edit", skip(self, edit))]
    #[allow(clippy::too_many_lines, reason = "one step for each page that acts")]
    fn edit_setting(&self, page: &str, row: &str, edit: Edit) -> Result<(), SettingsEditError> {
        if page == sounds_page::PAGE.id
            && row == sounds_page::TEST_ROW
            && edit == Edit::Action(sounds_page::TEST_ACTION)
        {
            self.events.play_sample(sounds_page::TEST_SOUND);
            return Ok(());
        }
        if page == sounds_page::PAGE.id && OwnSounds::has(row) {
            if let Some(sound) = self.own_sounds.edit(row, &edit)? {
                self.events.play_sample(sound);
            }
            return Ok(());
        }
        if page == telemetry_page::PAGE.id
            && row == telemetry_page::DIAGNOSTICS_ROW
            && edit == Edit::Action(telemetry_page::SAVE_ACTION)
        {
            self.events.push(Event::SaveDiagnostics);
            return Ok(());
        }
        if page == search_page::PAGE.id
            && row == search_page::INDEX_ROW
            && edit == Edit::Action(search_page::CLEAR_ACTION)
        {
            self.events.push(Event::ClearSearchIndex);
            return Ok(());
        }
        if page == search_page::PAGE.id && row == search_page::KEEP_ROW {
            return self.keep_history(&edit);
        }
        if let Edit::Action(action) = edit
            && let Some(event) = opened_by(page, action)
        {
            self.events.push(event);
            return Ok(());
        }
        if page == privacy_page::PAGE.id && self.edit_privacy(row, &edit) {
            return Ok(());
        }
        if page == appearance_page::PAGE.id && BackgroundShared::has(row) {
            return self.background.edit(&edit);
        }
        if page == appearance_page::PAGE.id && row == language_row::ROW {
            return language_row::edit(&self.settings, &edit);
        }
        if page == appearance_page::PAGE.id {
            let edited = self.settings.edit(page, row, &edit);
            // Also when the choice could not be kept: it holds until the next start.
            self.appearance
                .publish(appearance_page::chosen(&self.settings));
            self.timeline.hide(appearance_page::hidden(&self.settings));
            self.kept_room.hide(appearance_page::hidden(&self.settings));
            self.port
                .show_replies_in_rooms(appearance_page::shows_replies(&self.settings));
            return edited;
        }
        if page == calls_page::PAGE.id && row == calls_page::SPEAKER {
            return self.speakers.edit(&edit);
        }
        if page == calls_page::PAGE.id && row == ring_speaker::RING_SPEAKER {
            if edit == Edit::Action(ring_speaker::RING_ACTION) {
                self.events.play_sample(SoundId::Ring);
                return Ok(());
            }
            return self.speakers.edit_ringing(&edit);
        }
        if page == calls_page::PAGE.id {
            if let Some(surface) = self.calls_page.edit(row, &edit)? {
                self.events.push(Event::Open(surface));
            }
            return Ok(());
        }
        if page == camera_page::PAGE.id {
            return self.camera_page.edit(row, &edit);
        }
        if page == backup_page::PAGE.id {
            return self.backup.edit(row, &edit, &self.settings);
        }
        if page == crate::fetched_models::PAGE.id {
            let edited = self.fetched_models.edit(row, &edit);
            // Captions ask before they fetch the model again.
            self.calls.captions().count_missing();
            return edited;
        }
        if page == crate::spelling::PAGE.id {
            return self.spelling.edit(row, &edit);
        }
        if page == startup_page::PAGE.id {
            return self.startup.edit(row, &edit, &self.settings);
        }
        if page == crate::playing::PAGE.id {
            return self.playing.edit(row, &edit);
        }
        if page == voice_page::PAGE.id {
            return self.voice_page.edit(row, &edit);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if page == crate::settings::sections::network::PAGE.id {
            return self.network_page.edit(row, &edit);
        }
        #[cfg(target_os = "linux")]
        if page == crate::settings::sections::obs::PAGE.id {
            if let Some(text) = self.obs_page.edit(row, &edit)? {
                self.events.push(Event::Copy(text));
            }
            return Ok(());
        }
        if page == notifications_page::PAGE.id && LeaveRow::takes(row) {
            return self.notice_leave.edit(&edit, &self.settings);
        }
        if page == notifications_page::PAGE.id && Snoozer::takes(row) {
            return self.events.snoozer().edit(row, &edit);
        }
        if page == notifications_page::PAGE.id && crate::account_notify::takes(row) {
            return self.account_notify.edit(row, &edit);
        }
        let edited = self.settings.edit(page, row, &edit);
        if page == streamer_page::PAGE.id {
            // Also when the choice could not be kept: it holds until the next start.
            self.events.streamer().refresh();
        }
        if page == privacy_page::PAGE.id {
            // Also when the choice could not be kept: it holds until the next start.
            self.cover_emoji_as_chosen();
        }
        if page == time_page::PAGE.id {
            // Also when the choice could not be kept: it holds until the next start.
            self.show_time_as_chosen();
        }
        edited
    }

    fn appearance(&self) -> &Observable<Appearance> {
        &self.appearance
    }

    fn call_prefs(&self) -> &Observable<CallPrefs> {
        self.calls_page.prefs()
    }
}

/// The event for the button `action` on `page`, if the button only opens something.
fn opened_by(page: &str, action: &str) -> Option<Event> {
    if page == account_page::PAGE.id {
        account_page::surface_of(action)
            .map(Event::Open)
            .or_else(|| account_page::server_page_of(action).map(Event::OpenServerPage))
    } else if page == privacy_page::PAGE.id {
        privacy_page::surface_of(action).map(Event::Open)
    } else {
        None
    }
}
