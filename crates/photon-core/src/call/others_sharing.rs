//! Who else shares a screen, or only sound, in the running call (spec 021 B45).

use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_platform::call_media::CallMediaBackend;
use photon_platform::call_media::ParticipantId;

use super::remote::RemoteMedia;
use super::remote::RemotePlayback;
use super::session::CallSession;
use super::session::MembershipPort;

/// The other people sharing now, by user id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct OthersSharing {
    /// Everyone who shares a screen or sound, sorted.
    users: Vec<String>,
    /// Those of `users` with sound and no picture, sorted.
    sound_only: Vec<String>,
}

impl OthersSharing {
    fn new(screens: Vec<ParticipantId>, sounds: Vec<ParticipantId>, own: &ParticipantId) -> Self {
        let users_of = |sharers: Vec<ParticipantId>| {
            let mut users: Vec<String> = sharers
                .into_iter()
                .filter(|sharer| sharer != own)
                .map(|sharer| sharer.user_id)
                .collect();
            users.sort();
            users.dedup();
            users
        };
        let mut users = users_of(screens);
        let mut sound_only = users_of(sounds);
        sound_only.retain(|user| !users.contains(user));
        users.extend(sound_only.iter().cloned());
        users.sort();
        Self { users, sound_only }
    }

    /// What a GUI shows of them, with what `playback` says of each.
    pub(super) fn shown(self, playback: &RemotePlayback) -> RemoteMedia {
        RemoteMedia::new(self.users, playback).with_sound_only(self.sound_only)
    }
}

/// The other people sharing in `session` now. Our own device is left out; another device of
/// ours sharing is someone to watch like anyone else.
pub(super) fn others_sharing<M, G, S>(
    session: &CallSession<M, G, S>,
    own: &ParticipantId,
) -> OthersSharing
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    OthersSharing::new(session.screen_sharers(), session.sound_sharers(), own)
}

#[cfg(test)]
mod tests {
    use photon_platform::call_media::ParticipantId;

    use super::OthersSharing;

    fn device(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    /// A screen shared with its sound is one share with a picture; sound by itself is a share
    /// too, and says so.
    #[test]
    fn sound_without_a_picture_is_a_share_of_sound_only() {
        let sharing = OthersSharing::new(
            vec![device("@b:x", "B")],
            vec![device("@b:x", "B"), device("@a:x", "A")],
            &device("@me:x", "ME"),
        );
        assert_eq!(sharing.users, ["@a:x", "@b:x"]);
        assert_eq!(sharing.sound_only, ["@a:x"]);
    }

    /// This device's own sound is not a share to listen to; another device of ours is.
    #[test]
    fn our_own_device_is_left_out() {
        let own = device("@me:x", "ME");
        let sounds = vec![own.clone(), device("@me:x", "PHONE")];
        let sharing = OthersSharing::new(Vec::new(), sounds, &own);
        assert_eq!(sharing.sound_only, ["@me:x"]);
        assert_eq!(OthersSharing::new(vec![own.clone()], vec![own.clone()], &own), OthersSharing::default());
    }
}
