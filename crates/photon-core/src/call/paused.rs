//! Telling the user whose media is paused (spec 010, "Decoder keeps crashing on one stream").
//!
//! A stream that keeps crashing the sandboxed decoder is not received for a while. The media
//! session says which ones; the call's view model carries them as `CallVm::paused`, so a tile
//! can say so and offer to try again.

use photon_api::UserId;
use photon_api::calls::PausedVm;
use photon_api::calls::UnsupportedTrack;
use photon_platform::call_media::PausedMedia;
use photon_platform::call_media::TrackKind;
use photon_text::tr;

/// The paused streams as the view model shows them, each person's track once however many of
/// their devices it is paused for.
#[must_use]
pub fn vms(paused: &[PausedMedia]) -> Vec<PausedVm> {
    let mut shown = Vec::<PausedVm>::new();
    for media in paused {
        let track = track_of(media.track);
        let user = media.participant.user_id.as_str();
        if let Some(known) = shown
            .iter_mut()
            .find(|vm| vm.user.as_str() == user && vm.track == track)
        {
            known.can_retry |= media.can_retry;
            continue;
        }
        shown.push(PausedVm {
            user: UserId::new(user),
            track,
            notice: notice(track).into(),
            can_retry: media.can_retry,
        });
    }
    shown
}

const fn track_of(kind: TrackKind) -> UnsupportedTrack {
    match kind {
        TrackKind::Camera => UnsupportedTrack::Camera,
        TrackKind::Screen => UnsupportedTrack::Screen,
        TrackKind::Microphone => UnsupportedTrack::Microphone,
        TrackKind::ScreenAudio => UnsupportedTrack::ScreenAudio,
    }
}

/// The media's name for `track`.
#[must_use]
pub const fn kind_of(track: UnsupportedTrack) -> TrackKind {
    match track {
        UnsupportedTrack::Camera => TrackKind::Camera,
        UnsupportedTrack::Screen => TrackKind::Screen,
        UnsupportedTrack::Microphone => TrackKind::Microphone,
        UnsupportedTrack::ScreenAudio => TrackKind::ScreenAudio,
    }
}

fn notice(track: UnsupportedTrack) -> &'static str {
    match track {
        UnsupportedTrack::Camera => tr!("Paused: this camera kept crashing the decoder"),
        UnsupportedTrack::Screen => tr!("Paused: this screen share kept crashing the decoder"),
        UnsupportedTrack::Microphone => tr!("Paused: this microphone kept crashing the decoder"),
        UnsupportedTrack::ScreenAudio => {
            tr!("Paused: this screen share's sound kept crashing the decoder")
        }
    }
}

#[cfg(test)]
mod tests {
    use photon_platform::call_media::ParticipantId;

    use super::*;

    fn paused(device: &str, track: TrackKind, can_retry: bool) -> PausedMedia {
        PausedMedia {
            participant: ParticipantId {
                user_id: "@bob:x".to_owned(),
                device_id: device.to_owned(),
            },
            track,
            can_retry,
        }
    }

    #[test]
    fn a_track_paused_on_two_devices_is_said_once_and_can_be_retried_if_either_can() {
        let shown = vms(&[
            paused("ONE", TrackKind::Camera, false),
            paused("TWO", TrackKind::Camera, true),
            paused("ONE", TrackKind::Microphone, false),
        ]);
        let said: Vec<_> = shown.iter().map(|vm| (vm.track, vm.can_retry)).collect();
        assert_eq!(
            said,
            [
                (UnsupportedTrack::Camera, true),
                (UnsupportedTrack::Microphone, false)
            ]
        );
    }
}
