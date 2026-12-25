//! Telling the user whose media cannot be shown (spec 009 edge case, US2).
//!
//! The platform reports a track it cannot show as [`UnsupportedMedia`]. [`notice_for`] turns
//! that into a [`UnsupportedNotice`] naming the participant and the reason, and
//! [`UnsupportedNotices`] holds the ones the call UI should render, once each. The call task
//! drains the media session's reports on each tick (spec 017, T024), and the call's view
//! model carries them as `CallVm::unsupported`.

use super::locked_media::LockedMedia;
use photon_api::UserId;
use photon_api::calls::{UnsupportedTrack, UnsupportedVm};
use photon_platform::call_media::{
    ParticipantId, TrackKind, UnsupportedMedia, UnsupportedReason,
};
use photon_text::tr;

/// One participant's media the user cannot see or hear, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedNotice {
    pub participant: ParticipantId,
    /// What to call them: their display name, else their user id.
    pub who: String,
    pub track: TrackKind,
    pub reason: UnsupportedReason,
}

impl UnsupportedNotice {
    /// The sentence the UI shows.
    #[must_use]
    pub fn message(&self) -> String {
        let what = match self.track {
            TrackKind::Camera => tr!("video"),
            TrackKind::Screen => tr!("screen share"),
            TrackKind::Microphone => tr!("audio"),
            TrackKind::ScreenAudio => tr!("screen share audio"),
        };
        let why = match &self.reason {
            UnsupportedReason::Codec { codec } => {
                tr!("it uses the {codec} codec, which Photon cannot decode", codec = codec)
            }
            UnsupportedReason::Encryption { setting } => {
                tr!(
                    "it uses the {setting} encryption setting, which Photon does not support", setting = setting
                )
            }
        };
        tr!("Cannot show {who}'s {what}: {why}.", who = self.who, what = what, why = why)
    }
}

/// The notice for `media`. `display_name` is the participant's name when known; an empty one
/// counts as unknown, and the user id stands in.
#[must_use]
pub fn notice_for(media: &UnsupportedMedia, display_name: Option<&str>) -> UnsupportedNotice {
    let who = display_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(|| media.participant.user_id.clone(), str::to_owned);
    UnsupportedNotice {
        participant: media.participant.clone(),
        who,
        track: media.track,
        reason: media.reason.clone(),
    }
}

/// The notices the call UI shows, oldest first.
///
/// The same participant, track and reason is kept once however often the platform reports it.
/// Beside them is the media whose key has not come, which follows what the platform says now.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct UnsupportedNotices {
    known: Vec<UnsupportedNotice>,
    locked: LockedMedia,
}

impl UnsupportedNotices {
    /// Add `notice`; returns whether it was new.
    pub fn record(&mut self, notice: UnsupportedNotice) -> bool {
        let known = self.known.iter().any(|n| {
            n.participant == notice.participant
                && n.track == notice.track
                && n.reason == notice.reason
        });
        if !known {
            self.known.push(notice);
        }
        !known
    }

    #[must_use]
    pub fn notices(&self) -> &[UnsupportedNotice] {
        &self.known
    }

    /// Drop everything for `participant`, for when they leave or change their setup.
    pub fn clear_participant(&mut self, participant: &ParticipantId) {
        self.known.retain(|n| &n.participant != participant);
    }

    /// Keep only the notices of devices still in the call; returns whether any went.
    pub fn retain_present(&mut self, present: &[ParticipantId]) -> bool {
        let before = self.known.len();
        self.known.retain(|n| present.contains(&n.participant));
        self.locked.retain_present(present) | (self.known.len() != before)
    }

    /// Record each of `reports`, named by user id; returns whether any was new.
    pub fn record_all(&mut self, reports: &[UnsupportedMedia]) -> bool {
        reports
            .iter()
            .fold(false, |new, media| self.record(notice_for(media, None)) | new)
    }

    /// Replace the tracks whose key has not come; returns whether they changed.
    pub fn follow_locked(&mut self, locked: LockedMedia) -> bool {
        if locked == self.locked {
            return false;
        }
        tracing::info!(?locked, "the call's media without a key changed");
        self.locked = locked;
        true
    }

    /// The notices as the view model shows them.
    #[must_use]
    pub fn vms(&self) -> Vec<UnsupportedVm> {
        self.known
            .iter()
            .map(|notice| UnsupportedVm {
                user: UserId::new(notice.participant.user_id.as_str()),
                track: match notice.track {
                    TrackKind::Camera => UnsupportedTrack::Camera,
                    TrackKind::Screen => UnsupportedTrack::Screen,
                    TrackKind::Microphone => UnsupportedTrack::Microphone,
                    TrackKind::ScreenAudio => UnsupportedTrack::ScreenAudio,
                },
                notice: notice.message().into(),
            })
            .chain(self.locked.vms())
            .collect()
    }
}
