//! Sound effects: a sound when someone joins or leaves the call, and when someone mentions you.
//!
//! Any feature asks for a sound by writing [`PlaySound`]. [`SoundsPlugin`] checks it against the
//! user's [`SoundPrefs`], drops a repeat that comes too soon after the same sound, and hands the
//! clip to the platform's [`SoundOutput`] through [`SoundBackend`]. Without a back-end (the
//! browser build today, and headless tests) nothing plays.
//!
//! What triggers a sound lives here too, as plain readers of other features' state:
//! - [`CallMembers`] changing: this device joining or leaving a call, or another person doing
//!   so while this device is in it.
//! - [`Mentioned`], written by the notification watcher when a room's mention count rises in a
//!   room the user is not reading.
//!
//! Everything runs on change only: no timer, no frame is asked for.

pub mod page;

use crate::call::members::CallMembersRes;
use std::collections::HashMap;
use std::sync::Arc;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use elementium_platform::sound::{SoundClip, SoundOutput};
use photon_core::sounds::Gate;
pub use photon_core::sounds::{REPEAT_GAP, SoundId as Sound, call_change, synth};

use crate::call::members::CallMembers;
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

/// The call members as last seen, to tell who came and went.
#[derive(Resource, Debug, Default)]
struct LastMembers(CallMembers);

/// Sound effects: the triggers, the settings page, and playing through [`SoundBackend`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SoundsPlugin;

/// Orders the triggers before the player, so a sound plays in the frame that caused it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SoundTriggers;

impl Plugin for SoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SoundsPagePlugin)
            .add_message::<PlaySound>()
            .add_message::<Mentioned>()
            .init_resource::<CallMembersRes>()
            .init_resource::<LastMembers>()
            .init_resource::<Throttle>()
            .init_resource::<Clips>()
            .add_systems(
                Update,
                (
                    (call_sounds, mention_sounds).in_set(SoundTriggers),
                    play.after(SoundTriggers),
                ),
            );
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn call_sounds(
    members: Res<CallMembersRes>,
    mut last: ResMut<LastMembers>,
    mut sounds: MessageWriter<PlaySound>,
) {
    if !members.is_changed() || last.0 == members.0 {
        return;
    }
    if let Some(sound) = call_change(&last.0, &members) {
        sounds.write(PlaySound(sound));
    }
    last.0.clone_from(&members);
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

    use elementium_platform::call_media::ParticipantId;
    use elementium_platform::sound::SoundError;

    use super::*;
    use crate::settings::{Edit, SettingEdited};

    fn id(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    fn held(others: &[ParticipantId]) -> CallMembers {
        CallMembers {
            own: Some(id("@me:x", "ME")),
            others: others.to_vec(),
        }
    }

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
    fn joining_a_call_plays_a_sound_and_an_unchanged_call_does_not() {
        let (mut app, recorder) = app();
        app.insert_resource(CallMembersRes(held(&[id("@a:x", "A")])));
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
        app.insert_resource(CallMembersRes(held(&[])));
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
