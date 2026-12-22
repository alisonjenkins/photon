//! What a call needs of each camera, from how the GUI's tiles stand on screen.
//!
//! A camera nobody can see is not received at all, and one drawn small is received small when
//! its sender offers a smaller version. Only cameras: a screen share is opt in already
//! ([`super::remote`]), and its sender may be unable to make the keyframe that showing it
//! again waits for (OBS).

use photon_api::frames::{FrameTarget, TileSight, VideoTrack};
use photon_platform::call_media::{CameraView, ParticipantId};

/// The shorter sides, in pixels, a camera is asked for at. A tile is rounded up to the next
/// one, so dragging a window's edge does not send the SFU a new size for every pixel. A tile
/// larger than the last gets the camera whole.
const SHORT_SIDES: [u32; 5] = [180, 360, 540, 720, 1080];

/// What is needed of a camera whose tile stands as `sight`.
#[must_use]
pub fn camera_view(sight: TileSight) -> CameraView {
    let (width, height) = match sight {
        TileSight::Hidden => return CameraView::Hidden,
        TileSight::Drawn { width, height } => (width, height),
    };
    let (short, long) = (width.min(height), width.max(height));
    let Some(side) = SHORT_SIDES.into_iter().find(|side| *side >= short) else {
        return CameraView::Full;
    };
    // The long side only says which way up the picture is and must not vary with rounding, so
    // it is 16:9 for every picture that is not square.
    let long = if long == short {
        side
    } else {
        side.saturating_mul(16).div_ceil(9)
    };
    let (width, height) = if width < height {
        (side, long)
    } else {
        (long, side)
    };
    CameraView::Within { width, height }
}

/// What is needed of each camera in `sights`, sorted so that the same needs compare equal.
#[must_use]
pub fn camera_views<'a>(
    sights: impl IntoIterator<Item = &'a (FrameTarget, TileSight)>,
) -> Vec<(ParticipantId, CameraView)> {
    let mut views: Vec<_> = sights
        .into_iter()
        .filter(|(target, _)| target.track == VideoTrack::Camera)
        .map(|(target, sight)| {
            let who = ParticipantId {
                user_id: target.user.as_str().to_owned(),
                device_id: target.device.as_str().to_owned(),
            };
            (who, camera_view(*sight))
        })
        .collect();
    views.sort_by(|(a, _), (b, _)| (&a.user_id, &a.device_id).cmp(&(&b.user_id, &b.device_id)));
    views
}

/// The tiles in `sights` nobody can see.
#[must_use]
pub fn hidden_tiles(sights: &[(FrameTarget, TileSight)]) -> Vec<FrameTarget> {
    sights
        .iter()
        .filter(|(_, sight)| *sight == TileSight::Hidden)
        .map(|(target, _)| target.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use photon_api::ids::{DeviceId, UserId};

    use super::*;

    const fn drawn(width: u32, height: u32) -> TileSight {
        TileSight::Drawn { width, height }
    }

    const fn within(width: u32, height: u32) -> CameraView {
        CameraView::Within { width, height }
    }

    #[test]
    fn a_tile_is_rounded_up_to_the_next_size_a_camera_comes_in() {
        assert_eq!(camera_view(drawn(240, 135)), within(320, 180));
        assert_eq!(camera_view(drawn(320, 180)), within(320, 180));
        assert_eq!(camera_view(drawn(322, 181)), within(640, 360));
        assert_eq!(camera_view(drawn(1920, 1080)), within(1920, 1080));
        assert_eq!(camera_view(drawn(2560, 1440)), CameraView::Full);
    }

    #[test]
    fn a_portrait_camera_is_asked_for_by_its_width() {
        assert_eq!(camera_view(drawn(200, 356)), within(360, 640));
        assert_eq!(camera_view(drawn(300, 300)), within(360, 360));
    }

    #[test]
    fn a_hidden_tile_needs_nothing() {
        assert_eq!(camera_view(TileSight::Hidden), CameraView::Hidden);
    }

    #[test]
    fn only_cameras_are_named_and_in_one_order() {
        let tile = |user: &str, track| FrameTarget {
            user: UserId::new(user),
            device: DeviceId::new("D"),
            track,
        };
        let a = (tile("@a:x", VideoTrack::Camera), TileSight::Hidden);
        let b = (tile("@b:x", VideoTrack::Camera), drawn(320, 180));
        let screen = (tile("@a:x", VideoTrack::Screen), TileSight::Hidden);
        let views = camera_views(&[b.clone(), screen.clone(), a.clone()]);
        assert_eq!(views, camera_views(&[a.clone(), b.clone()]));
        let named: Vec<_> = views
            .iter()
            .map(|(who, view)| (who.user_id.as_str(), *view))
            .collect();
        assert_eq!(
            named,
            [("@a:x", CameraView::Hidden), ("@b:x", within(320, 180))]
        );
        assert_eq!(
            hidden_tiles(&[a.clone(), b, screen.clone()]),
            [a.0, screen.0]
        );
    }
}
