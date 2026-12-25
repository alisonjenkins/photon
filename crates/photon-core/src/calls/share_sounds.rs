//! The sounds that can be shared with no picture (spec 021 B45), as a GUI lists them.

use std::sync::Arc;

use photon_api::share::ShareSoundVm;
use photon_platform::share_audio::AudioScope;
use photon_platform::share_audio::StreamActivity;

use crate::call::controls::ControlsStatus;

/// The sounds `controls` found, those playing first; `None` where sound cannot be shared alone.
pub(super) fn shown(controls: &ControlsStatus) -> Option<Arc<[ShareSoundVm]>> {
    let mut sounds: Vec<ShareSoundVm> = controls
        .share_sounds
        .as_ref()?
        .iter()
        .filter_map(sound_of)
        .collect();
    sounds.sort_by_key(|sound| !sound.playing);
    Some(sounds.into())
}

/// What to capture for `sound`; `None` when it is not among those `controls` found.
pub fn scope_of(controls: &ControlsStatus, sound: &ShareSoundVm) -> Option<AudioScope> {
    controls
        .share_sounds
        .iter()
        .flatten()
        .find(|found| id_of(&found.scope) == Some(&*sound.id))
        .map(|found| found.scope.clone())
}

fn sound_of(found: &StreamActivity) -> Option<ShareSoundVm> {
    let AudioScope::Application { name, .. } = &found.scope else {
        return None;
    };
    Some(ShareSoundVm {
        id: id_of(&found.scope)?.into(),
        name: name.as_str().into(),
        playing: found.playing,
    })
}

fn id_of(scope: &AudioScope) -> Option<&str> {
    match scope {
        AudioScope::Application { name, stream } => Some(stream.as_deref().unwrap_or(name)),
        AudioScope::SystemMix | AudioScope::NoAudio => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(name: &str, key: &str, playing: bool) -> StreamActivity {
        StreamActivity {
            scope: AudioScope::Application {
                name: name.to_owned(),
                stream: Some(key.to_owned()),
            },
            application: name.to_owned(),
            playing,
        }
    }

    fn found(sounds: Vec<StreamActivity>) -> ControlsStatus {
        ControlsStatus {
            share_sounds: Some(sounds),
            ..ControlsStatus::default()
        }
    }

    #[test]
    fn what_plays_is_listed_first_and_each_leads_back_to_its_stream() {
        let paused = stream("Browser", "1", false);
        let music = stream("Player", "2", true);
        let controls = found(vec![paused.clone(), music.clone()]);
        let sounds = shown(&controls).unwrap_or_default();
        let names: Vec<&str> = sounds.iter().map(|sound| &*sound.name).collect();
        assert_eq!(names, ["Player", "Browser"]);
        let scopes: Vec<_> = sounds.iter().map(|sound| scope_of(&controls, sound)).collect();
        assert_eq!(scopes, [Some(music.scope), Some(paused.scope)]);
    }

    /// Two tabs of one browser have one name, and stay two choices.
    #[test]
    fn streams_with_one_name_are_told_apart() {
        let controls = found(vec![stream("Browser", "1", true), stream("Browser", "2", true)]);
        let sounds = shown(&controls).unwrap_or_default();
        assert_eq!(sounds.len(), 2);
        assert_ne!(sounds.first().map(|s| &s.id), sounds.last().map(|s| &s.id));
    }

    #[test]
    fn a_sound_that_went_away_shares_nothing() {
        let gone = ShareSoundVm {
            id: "9".into(),
            name: "Player".into(),
            playing: true,
        };
        assert_eq!(scope_of(&found(Vec::new()), &gone), None);
        assert_eq!(shown(&ControlsStatus::default()), None);
    }
}
