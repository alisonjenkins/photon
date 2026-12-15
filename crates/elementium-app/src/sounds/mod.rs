//! Sound effects: a sound when someone joins or leaves the call, and when someone mentions you.
//!
//! Any feature asks for a sound by writing [`PlaySound`]. [`SoundsPlugin`] checks it against the
//! user's [`SoundPrefs`], drops a repeat that comes too soon after the same sound, and hands the
//! clip to the platform's [`SoundOutput`] through [`SoundBackend`]. Without a back-end (the
//! browser build today, and headless tests) nothing plays.
//!
//! What triggers a sound:
//! - the core pushing [`Event::PlaySound`]: this device joining or leaving a call, or another
//!   person doing so while this device is in it.
//! - [`Mentioned`], written by the notification plugin when the core pushes a mention notice.
//!
//! Everything runs on change only: no timer, no frame is asked for.

pub mod page;

use std::collections::HashMap;
use std::sync::Arc;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use elementium_platform::sound::{SoundClip, SoundOutput};
use photon_api::events::Event;
use photon_core::sounds::Gate;
pub use photon_core::sounds::{REPEAT_GAP, SoundId as Sound, synth};

use crate::core_events::{CoreEvent, CoreEventsPlugin, CoreEventsSet};
use crate::notifications::Mentioned;
pub use page::{SoundPrefs, SoundsPagePlugin};

/// Play `0`, if the user's settings allow it.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaySound(pub Sound);

/// Where sounds are played. Inserted by `main` from the platform's back-ends.
#[derive(Resource, Clone)]
pub struct SoundBackend(pub Arc<dyn SoundOutput + Send + Sync>);

impl std::fmt::Debug for SoundBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoundBackend").finish_non_exhaustive()
    }
}

/// The rendered sounds, made once when the plugin is built.
#[derive(Resource, Debug)]
struct Clips(HashMap<Sound, SoundClip>);

impl Default for Clips {
    fn default() -> Self {
        Self(
            Sound::ALL
                .into_iter()
                .map(|sound| (sound, synth::clip(sound)))
                .collect(),
        )
    }
}

/// The core's [`Gate`], timed from when the plugin was built.
#[derive(Resource, Debug)]
struct Throttle {
    gate: Gate,
    start: Instant,
}

impl Default for Throttle {
    fn default() -> Self {
        Self {
            gate: Gate::default(),
            start: Instant::now(),
        }
    }
}

/// Sound effects: the triggers, the settings page, and playing through [`SoundBackend`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SoundsPlugin;

/// Orders the triggers before the player, so a sound plays in the frame that caused it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SoundTriggers;

impl Plugin for SoundsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CoreEventsPlugin>() {
            app.add_plugins(CoreEventsPlugin);
        }
        app.add_plugins(SoundsPagePlugin)
            .add_message::<PlaySound>()
            .add_message::<Mentioned>()
            .init_resource::<Throttle>()
            .init_resource::<Clips>()
            .add_systems(
                Update,
                (
                    (core_sounds.after(CoreEventsSet), mention_sounds).in_set(SoundTriggers),
                    play.after(SoundTriggers),
                ),
            );
    }
}

fn core_sounds(mut events: MessageReader<CoreEvent>, mut sounds: MessageWriter<PlaySound>) {
    for CoreEvent(event) in events.read() {
        if let Event::PlaySound(sound) = event {
            sounds.write(PlaySound(*sound));
        }
    }
}

fn mention_sounds(mut mentions: MessageReader<Mentioned>, mut sounds: MessageWriter<PlaySound>) {
    // However many came in at once, one sound.
    if mentions.read().count() > 0 {
        sounds.write(PlaySound(Sound::Mention));
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn play(
    mut requests: MessageReader<PlaySound>,
    prefs: Res<SoundPrefs>,
    backend: Option<Res<SoundBackend>>,
    clips: Res<Clips>,
    mut throttle: ResMut<Throttle>,
) {
    for PlaySound(sound) in requests.read().copied() {
        let now = throttle.start.elapsed();
        let Some(gain) = throttle.gate.allow(sound, prefs.0, now) else {
            continue;
        };
        let (Some(backend), Some(clip)) = (backend.as_ref(), clips.0.get(&sound)) else {
            continue;
        };
        tracing::debug!(?sound, "playing sound");
        if let Err(error) = backend.0.play(clip.clone(), gain) {
            tracing::warn!(%error, ?sound, "could not play a sound");
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use std::sync::Mutex;

    use elementium_platform::sound::SoundError;

    use super::*;
    use crate::settings::{Edit, SettingEdited};

    /// Keeps what it was asked to play.
    #[derive(Default)]
    struct Recorder(Mutex<Vec<(usize, f32)>>);

    impl SoundOutput for Recorder {
        fn play(&self, clip: SoundClip, volume: f32) -> Result<(), SoundError> {
            self.0.lock().unwrap().push((clip.samples.len(), volume));
            Ok(())
        }
    }

    fn app() -> (App, Arc<Recorder>) {
        let recorder = Arc::new(Recorder::default());
        let mut app = App::new();
        app.add_plugins((crate::settings::SettingsPlugin, SoundsPlugin))
            .insert_resource(SoundBackend(recorder.clone()));
        app.update();
        (app, recorder)
    }

    fn played(recorder: &Recorder) -> Vec<(usize, f32)> {
        recorder.0.lock().unwrap().clone()
    }

    fn mention_len() -> usize {
        synth::clip(Sound::Mention).samples.len()
    }

    #[test]
    fn a_mention_plays_the_mention_sound_once_per_burst() {
        let (mut app, recorder) = app();
        app.world_mut().write_message(Mentioned {
            room_id: "!a:x".to_owned(),
        });
        app.world_mut().write_message(Mentioned {
            room_id: "!b:x".to_owned(),
        });
        app.update();
        let played = played(&recorder);
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].0, mention_len());
        assert!((played[0].1 - SoundPrefs::default().gain()).abs() < 1e-6);
    }

    #[test]
    fn a_sound_the_core_pushes_plays_once() {
        let (mut app, recorder) = app();
        app.world_mut()
            .write_message(CoreEvent(Event::PlaySound(Sound::CallJoin)));
        app.update();
        app.update();
        assert_eq!(played(&recorder).len(), 1);
        assert_eq!(
            played(&recorder)[0].0,
            synth::clip(Sound::CallJoin).samples.len()
        );
    }

    #[test]
    fn switched_off_sounds_stay_quiet() {
        let (mut app, recorder) = app();
        app.world_mut().write_message(SettingEdited {
            page: page::PAGE.id,
            row: "mentions",
            edit: Edit::Toggle(false),
        });
        app.update();
        app.world_mut().write_message(Mentioned {
            room_id: "!a:x".to_owned(),
        });
        app.update();
        assert!(played(&recorder).is_empty(), "mention sound is off");

        app.world_mut().write_message(SettingEdited {
            page: page::PAGE.id,
            row: "enabled",
            edit: Edit::Toggle(false),
        });
        app.update();
        app.world_mut()
            .write_message(CoreEvent(Event::PlaySound(Sound::CallJoin)));
        app.update();
        assert!(played(&recorder).is_empty(), "all sounds are off");
    }

    #[test]
    fn the_volume_setting_scales_what_plays() {
        let (mut app, recorder) = app();
        app.world_mut().write_message(SettingEdited {
            page: page::PAGE.id,
            row: "volume",
            edit: Edit::Number(25),
        });
        app.update();
        app.world_mut().write_message(PlaySound(Sound::CallLeave));
        app.update();
        let played = played(&recorder);
        assert_eq!(played.len(), 1);
        assert!((played[0].1 - 0.25).abs() < 1e-6);
    }

    #[test]
    fn without_a_back_end_nothing_breaks() {
        let mut app = App::new();
        app.add_plugins((crate::settings::SettingsPlugin, SoundsPlugin));
        app.world_mut().write_message(PlaySound(Sound::Mention));
        app.update();
    }
}
