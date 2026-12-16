//! Sound effects: a sound when someone joins or leaves the call, and when someone mentions you.
//!
//! Which sound plays, and how loud, is the core's: it pushes [`Event::PlaySound`] when this
//! device joins or leaves a call, when another person does so while this device is in it, once
//! for each burst of mentions in rooms the user is not reading, and for the sounds page's test
//! button, each only when the user's sound settings and the repeat gap allow it.
//! [`SoundsPlugin`] hands the clip to the platform's [`SoundOutput`] through [`SoundBackend`]
//! at the volume given. Without a back-end (the browser build today, and headless tests)
//! nothing plays.
//!
//! Everything runs on change only: no timer, no frame is asked for.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;
use elementium_platform::sound::{SoundClip, SoundOutput};
use photon_api::events::Event;
pub use photon_core::sounds::{SoundId as Sound, synth};

use crate::core_events::{CoreEvent, CoreEventsPlugin, CoreEventsSet};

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

/// Sound effects: playing what the core pushes through [`SoundBackend`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SoundsPlugin;

impl Plugin for SoundsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CoreEventsPlugin>() {
            app.add_plugins(CoreEventsPlugin);
        }
        app.init_resource::<Clips>()
            .add_systems(Update, play.after(CoreEventsSet));
    }
}

/// The gain a pushed volume of 0 to 100 plays at.
fn gain(volume: u8) -> f32 {
    f32::from(volume.min(100)) / 100.0
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn play(
    mut events: MessageReader<CoreEvent>,
    backend: Option<Res<SoundBackend>>,
    clips: Res<Clips>,
) {
    for CoreEvent(event) in events.read() {
        let Event::PlaySound { sound, volume } = *event else {
            continue;
        };
        let gain = gain(volume);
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
        app.add_plugins(SoundsPlugin)
            .insert_resource(SoundBackend(recorder.clone()));
        app.update();
        (app, recorder)
    }

    fn played(recorder: &Recorder) -> Vec<(usize, f32)> {
        recorder.0.lock().unwrap().clone()
    }

    fn push(app: &mut App, sound: Sound, volume: u8) {
        app.world_mut()
            .write_message(CoreEvent(Event::PlaySound { sound, volume }));
        app.update();
    }

    #[test]
    fn a_pushed_sound_plays_its_clip_at_the_volume_given() {
        let (mut app, recorder) = app();
        push(&mut app, Sound::Mention, 35);
        let played = played(&recorder);
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].0, synth::clip(Sound::Mention).samples.len());
        assert!((played[0].1 - 0.35).abs() < 1e-6);
    }

    #[test]
    fn a_sound_the_core_pushes_plays_once() {
        let (mut app, recorder) = app();
        push(&mut app, Sound::CallJoin, 100);
        app.update();
        assert_eq!(played(&recorder).len(), 1);
        assert_eq!(
            played(&recorder)[0].0,
            synth::clip(Sound::CallJoin).samples.len()
        );
    }

    #[test]
    fn a_volume_past_full_plays_at_full() {
        let (mut app, recorder) = app();
        push(&mut app, Sound::CallLeave, 250);
        assert!((played(&recorder)[0].1 - 1.0).abs() < 1e-6);
    }

    #[test]
    fn without_a_back_end_nothing_breaks() {
        let mut app = App::new();
        app.add_plugins(SoundsPlugin);
        push(&mut app, Sound::Mention, 60);
    }
}
