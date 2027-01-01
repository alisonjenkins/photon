//! A video track that should have a tile.

use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_platform::call_media::{
    CallMediaBackend, FrameSlot, ParticipantId, TrackId, TrackKind,
};

use photon_api::calls::CamerasHeld;
use photon_api::frames::FrameTarget;

use super::frames::target_of;
use super::session::{CallSession, MembershipPort};

/// A video track that should have a tile.
#[derive(Debug, Clone)]
pub struct TileTrack {
    pub track_id: TrackId,
    pub kind: TrackKind,
    /// `None` for the local preview.
    pub participant: Option<ParticipantId>,
    /// The tile the GUI shows this track's pictures on.
    pub target: FrameTarget,
    pub slot: FrameSlot,
}

const fn is_video(kind: TrackKind) -> bool {
    matches!(kind, TrackKind::Camera | TrackKind::Screen)
}

/// The session's video tracks that have a frame slot: published ones first, then subscribed.
/// `own` is this device, which sends the local preview.
///
/// A remote camera turned off or held back is left out, so its owner shows as an avatar rather
/// than as the last frame the camera sent.
#[must_use]
pub fn tracks_of<M, G, S>(session: &CallSession<M, G, S>, own: &ParticipantId) -> Vec<TileTrack>
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let local = session
        .published()
        .iter()
        .map(|(kind, id)| (None, *kind, id));
    let cameras_on = session.camera_senders();
    let remote = session
        .subscribed()
        .iter()
        .filter(|(who, kind, _)| {
            *kind != TrackKind::Camera
                || (session.cameras_held() == CamerasHeld::No
                    && cameras_on.as_ref().is_none_or(|on| on.contains(who)))
        })
        .map(|(who, kind, id)| (Some(who.clone()), *kind, id));
    local
        .chain(remote)
        .filter(|(_, kind, _)| is_video(*kind))
        .filter_map(|(participant, kind, id)| {
            Some(TileTrack {
                track_id: id.clone(),
                kind,
                target: target_of(participant.as_ref().unwrap_or(own), kind)?,
                participant,
                slot: session.frame_slot(id)?,
            })
        })
        .collect()
}
