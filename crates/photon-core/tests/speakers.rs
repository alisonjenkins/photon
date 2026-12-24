//! Choosing the speaker: kept between runs, listed on the calls page, and applied to the
//! platform's one output.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::sync::{Arc, Mutex};

use photon_api::calls::CallApi as _;
use photon_api::contract::events::Recorder;
use photon_api::events::{Event, EventSink, EventsApi as _};
use photon_api::settings::{Control, Edit, SettingsApi as _, SettingsEditError};
use photon_api::sounds::SoundId;
use photon_core::settings::SettingsService;
use photon_core::{Core, FakeCore, FakePort};
use photon_platform::speakers::{SpeakerOutput, SpeakersFound};
use photon_types::{MediaDevice, MediaDeviceKind};
use support::fake_client;

/// An output with the speakers a test plugs in.
#[derive(Default)]
struct Output {
    plugged: Mutex<Vec<&'static str>>,
    playing: Mutex<Vec<Option<String>>>,
    ringing: Mutex<Vec<Option<String>>>,
}

impl SpeakerOutput for Output {
    fn list(&self, found: SpeakersFound) {
        let plugged = self.plugged.lock().unwrap().clone();
        found(
            plugged
                .into_iter()
                .map(|name| MediaDevice {
                    id: format!("id-{name}"),
                    label: name.to_owned(),
                    kind: MediaDeviceKind::AudioOutput,
                })
                .collect(),
        );
    }

    fn choose(&self, speaker: Option<&str>) {
        self.playing.lock().unwrap().push(speaker.map(str::to_owned));
    }

    fn choose_ringing(&self, speaker: Option<&str>) {
        self.ringing.lock().unwrap().push(speaker.map(str::to_owned));
    }
}

impl Output {
    fn with(plugged: &[&'static str]) -> Arc<Self> {
        Arc::new(Self {
            plugged: Mutex::new(plugged.to_vec()),
            playing: Mutex::default(),
            ringing: Mutex::default(),
        })
    }

    fn playing(&self) -> Option<String> {
        self.playing.lock().unwrap().last().cloned().flatten()
    }

    fn ringing(&self) -> Option<String> {
        self.ringing.lock().unwrap().last().cloned().flatten()
    }
}

fn plain() -> FakeCore {
    Core::new(FakePort::new(fake_client())).0
}

fn core_in(dir: &std::path::Path) -> FakeCore {
    plain().with_settings(SettingsService::new(
        Arc::new(photon_core::settings::FsStorage),
        Some(dir.to_owned()),
        || {},
    ))
}

/// The speaker row's options and the picked one.
fn row(core: &FakeCore) -> Option<(Vec<String>, usize)> {
    row_called(core, "speaker")
}

fn row_called(core: &FakeCore, id: &str) -> Option<(Vec<String>, usize)> {
    let settings = core.settings().snapshot();
    settings
        .pages
        .iter()
        .find(|page| page.info.id == "calls")?
        .rows
        .iter()
        .find(|row| row.id == id)
        .map(|row| match &row.control {
            Control::Choice { options, selected } => (options.clone(), *selected),
            other => panic!("not a choice: {other:?}"),
        })
}

#[test]
fn a_platform_with_no_choice_of_speaker_offers_none() {
    let core = plain();
    core.settings_opened();
    assert_eq!(row(&core), None);
    assert!(core.call().snapshot().devices.speakers.is_empty());
}

#[test]
fn the_picked_speaker_plays_and_is_shown_in_both_places() {
    let core = plain();
    let output = Output::with(&["Desk", "Headset"]);
    core.speakers().use_output(output.clone());
    core.settings_opened();
    let options = vec![
        "System default".to_owned(),
        "Desk".to_owned(),
        "Headset".to_owned(),
    ];
    assert_eq!(row(&core), Some((options.clone(), 0)));

    core.edit_setting("calls", "speaker", Edit::Choose(2)).unwrap();
    assert_eq!(output.playing().as_deref(), Some("id-Headset"));
    assert_eq!(row(&core), Some((options, 2)));
    let devices = core.call().snapshot().devices.clone();
    assert_eq!(devices.speaker.as_deref(), Some("id-Headset"));
    assert_eq!(devices.speakers.len(), 2);

    core.edit_setting("calls", "speaker", Edit::Choose(0)).unwrap();
    assert_eq!(output.playing(), None);
    assert_eq!(core.call().snapshot().devices.speaker, None);
}

#[test]
fn a_choice_that_is_not_on_the_list_is_refused() {
    let core = plain();
    let output = Output::with(&["Desk"]);
    core.speakers().use_output(output.clone());
    core.settings_opened();
    for edit in [Edit::Choose(2), Edit::Toggle(true)] {
        assert!(matches!(
            core.edit_setting("calls", "speaker", edit),
            Err(SettingsEditError::UnknownRow { .. })
        ));
    }
    assert_eq!(output.playing(), None);
}

#[test]
fn the_choice_is_kept_and_named_while_the_speaker_is_unplugged() {
    let dir = tempfile::tempdir().unwrap();
    let first = core_in(dir.path());
    first.speakers().use_output(Output::with(&["Headset"]));
    first.settings_opened();
    first.edit_setting("calls", "speaker", Edit::Choose(1)).unwrap();

    let next = core_in(dir.path());
    let output = Output::with(&["Desk"]);
    next.speakers().use_output(output.clone());
    assert_eq!(output.playing().as_deref(), Some("id-Headset"));
    next.settings_opened();
    let options = vec![
        "System default".to_owned(),
        "Desk".to_owned(),
        "Headset (not connected)".to_owned(),
    ];
    assert_eq!(row(&next), Some((options, 2)));

    // Picking it again keeps its real name.
    next.edit_setting("calls", "speaker", Edit::Choose(2)).unwrap();
    output.plugged.lock().unwrap().push("Headset");
    next.settings_opened();
    let (options, selected) = row(&next).unwrap();
    assert_eq!(options.get(selected).map(String::as_str), Some("Headset"));
}

#[test]
fn incoming_calls_ring_through_a_speaker_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let core = core_in(dir.path());
    let output = Output::with(&["Desk", "Headset"]);
    core.speakers().use_output(output.clone());
    core.settings_opened();
    core.edit_setting("calls", "speaker", Edit::Choose(2)).unwrap();
    let options = |last: &str| vec!["Same as above".to_owned(), "Desk".to_owned(), last.to_owned()];
    assert_eq!(row_called(&core, "ring-speaker"), Some((options("Headset"), 0)));

    core.edit_setting("calls", "ring-speaker", Edit::Choose(1)).unwrap();
    assert_eq!(output.ringing().as_deref(), Some("id-Desk"));
    assert_eq!(output.playing().as_deref(), Some("id-Headset"));
    assert_eq!(row_called(&core, "ring-speaker"), Some((options("Headset"), 1)));

    let next = core_in(dir.path());
    let output = Output::with(&["Desk"]);
    next.speakers().use_output(output.clone());
    assert_eq!(output.ringing().as_deref(), Some("id-Desk"), "not kept");
    next.settings_opened();
    next.edit_setting("calls", "ring-speaker", Edit::Choose(0)).unwrap();
    assert_eq!(output.ringing(), None);
    assert!(next.edit_setting("calls", "ring-speaker", Edit::Choose(5)).is_err());
}

#[test]
fn the_play_button_rings_once() {
    let core = plain();
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
    core.attach_events(sink);
    core.speakers().use_output(Output::with(&["Desk"]));
    core.settings_opened();
    core.edit_setting("calls", "ring-speaker", Edit::Action("ring")).unwrap();
    assert!(matches!(
        recorder.events().as_slice(),
        [Event::PlaySound { sound: SoundId::Ring, .. }]
    ));
}
