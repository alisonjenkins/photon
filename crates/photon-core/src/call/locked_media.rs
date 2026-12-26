//! Telling the user why someone has no picture or sound: their media arrives, and the key
//! that opens it has not.
//!
//! The media layer says which tracks are locked now ([`MediaSession::locked_media`]), after
//! the short wait that every join has. Unlike a codec Photon cannot play, this passes: the
//! notice goes with the first frame that opens.
//!
//! [`MediaSession::locked_media`]: photon_platform::call_media::MediaSession::locked_media

use photon_api::UserId;
use photon_api::calls::{UnsupportedTrack, UnsupportedVm};
use photon_platform::call_media::{ParticipantId, TrackKind};
use photon_text::tr;

/// The tracks of the held call that arrive and cannot be decrypted now.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LockedMedia(Vec<(ParticipantId, TrackKind)>);

impl LockedMedia {
    /// Sorted, so two reports of the same tracks compare equal.
    #[must_use]
    pub fn new(mut tracks: Vec<(ParticipantId, TrackKind)>) -> Self {
        tracks.sort_by(|(a, a_track), (b, b_track)| {
            (&a.user_id, &a.device_id, place(*a_track)).cmp(&(
                &b.user_id,
                &b.device_id,
                place(*b_track),
            ))
        });
        tracks.dedup();
        Self(tracks)
    }

    /// Keep only the tracks of devices still in the call; returns whether any went.
    pub fn retain_present(&mut self, present: &[ParticipantId]) -> bool {
        let before = self.0.len();
        self.0.retain(|(device, _)| present.contains(device));
        self.0.len() != before
    }

    /// One notice for each tile it concerns: a person's own, and their screen's.
    #[must_use]
    pub fn vms(&self) -> Vec<UnsupportedVm> {
        let mut users: Vec<&str> = self
            .0
            .iter()
            .map(|(device, _)| device.user_id.as_str())
            .collect();
        users.dedup();
        users
            .into_iter()
            .flat_map(|user| [self.of_person(user), self.of_screen(user)])
            .flatten()
            .collect()
    }

    fn of_person(&self, user: &str) -> Option<UnsupportedVm> {
        let (track, notice) = match (
            self.has(user, TrackKind::Camera),
            self.has(user, TrackKind::Microphone),
        ) {
            (true, true) => (UnsupportedTrack::Camera, tr!("Their video and sound are encrypted, and the key has not arrived yet.")),
            (true, false) => (UnsupportedTrack::Camera, tr!("Their video is encrypted, and the key has not arrived yet.")),
            (false, true) => (UnsupportedTrack::Microphone, tr!("Their sound is encrypted, and the key has not arrived yet.")),
            (false, false) => return None,
        };
        Some(waiting(user, track, notice))
    }

    fn of_screen(&self, user: &str) -> Option<UnsupportedVm> {
        let (track, notice) = match (
            self.has(user, TrackKind::Screen),
            self.has(user, TrackKind::ScreenAudio),
        ) {
            (true, true) => (UnsupportedTrack::Screen, tr!("Their screen and its sound are encrypted, and the key has not arrived yet.")),
            (true, false) => (UnsupportedTrack::Screen, tr!("Their screen is encrypted, and the key has not arrived yet.")),
            (false, true) => (UnsupportedTrack::ScreenAudio, tr!("Their screen's sound is encrypted, and the key has not arrived yet.")),
            (false, false) => return None,
        };
        Some(waiting(user, track, notice))
    }

    fn has(&self, user: &str, track: TrackKind) -> bool {
        self.0
            .iter()
            .any(|(device, locked)| device.user_id == user && *locked == track)
    }
}

fn waiting(user: &str, track: UnsupportedTrack, notice: &str) -> UnsupportedVm {
    UnsupportedVm {
        user: UserId::new(user),
        track,
        notice: notice.into(),
    }
}

const fn place(track: TrackKind) -> u8 {
    match track {
        TrackKind::Camera => 0,
        TrackKind::Screen => 1,
        TrackKind::Microphone => 2,
        TrackKind::ScreenAudio => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    fn said(tracks: &[(&str, TrackKind)]) -> Vec<(String, UnsupportedTrack, String)> {
        LockedMedia::new(
            tracks
                .iter()
                .map(|(user, track)| (device(user, "D"), *track))
                .collect(),
        )
        .vms()
        .into_iter()
        .map(|vm| (vm.user.to_string(), vm.track, vm.notice.to_string()))
        .collect()
    }

    #[test]
    fn each_mix_of_tracks_has_one_notice_that_names_them() {
        let one = |track, words: &str| {
            vec![(
                "@a:x.test".to_owned(),
                track,
                format!("{words} encrypted, and the key has not arrived yet."),
            )]
        };
        let (camera, microphone) = (("@a:x.test", TrackKind::Camera), ("@a:x.test", TrackKind::Microphone));
        let (screen, audio) = (("@a:x.test", TrackKind::Screen), ("@a:x.test", TrackKind::ScreenAudio));
        for (tracks, expected) in [
            (vec![], vec![]),
            (vec![camera], one(UnsupportedTrack::Camera, "Their video is")),
            (vec![microphone], one(UnsupportedTrack::Microphone, "Their sound is")),
            (vec![microphone, camera], one(UnsupportedTrack::Camera, "Their video and sound are")),
            (vec![screen], one(UnsupportedTrack::Screen, "Their screen is")),
            (vec![audio], one(UnsupportedTrack::ScreenAudio, "Their screen's sound is")),
            (vec![audio, screen], one(UnsupportedTrack::Screen, "Their screen and its sound are")),
        ] {
            assert_eq!(said(&tracks), expected, "{tracks:?}");
        }
    }

    #[test]
    fn a_person_and_their_screen_have_a_notice_each_and_so_has_everyone() {
        let said = said(&[
            ("@b:x.test", TrackKind::Microphone),
            ("@a:x.test", TrackKind::Screen),
            ("@a:x.test", TrackKind::Camera),
        ]);
        let tiles: Vec<_> = said
            .iter()
            .map(|(user, track, _)| (user.as_str(), *track))
            .collect();
        assert_eq!(
            tiles,
            [
                ("@a:x.test", UnsupportedTrack::Camera),
                ("@a:x.test", UnsupportedTrack::Screen),
                ("@b:x.test", UnsupportedTrack::Microphone),
            ]
        );
    }

    #[test]
    fn two_devices_of_one_person_have_one_notice() {
        let locked = LockedMedia::new(vec![
            (device("@a:x.test", "A2"), TrackKind::Microphone),
            (device("@a:x.test", "A1"), TrackKind::Microphone),
        ]);
        assert_eq!(locked.vms().len(), 1);
    }

    #[test]
    fn the_same_tracks_in_another_order_are_equal() {
        let (a, b) = (
            (device("@a:x.test", "A"), TrackKind::Camera),
            (device("@a:x.test", "A"), TrackKind::Microphone),
        );
        assert_eq!(
            LockedMedia::new(vec![a.clone(), b.clone()]),
            LockedMedia::new(vec![b, a.clone(), a])
        );
    }

    #[test]
    fn a_device_that_left_is_dropped() {
        let (a, b) = (device("@a:x.test", "A"), device("@b:x.test", "B"));
        let mut locked = LockedMedia::new(vec![
            (a.clone(), TrackKind::Camera),
            (b.clone(), TrackKind::Camera),
        ]);
        assert!(!locked.retain_present(&[a.clone(), b]));
        assert!(locked.retain_present(std::slice::from_ref(&a)));
        assert_eq!(locked, LockedMedia::new(vec![(a, TrackKind::Camera)]));
    }
}
