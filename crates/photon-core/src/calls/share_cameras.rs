//! The cameras that can be shared beside the user's own (spec 021 B46), as a GUI lists them.

use std::sync::Arc;

use photon_api::calls::CallDevice;

use crate::call::controls::ControlsStatus;

/// The cameras `controls` found, without the one that films the user now: a camera is opened
/// once.
pub(super) fn shown(controls: &ControlsStatus) -> Arc<[CallDevice]> {
    let cameras = &controls.cameras;
    // Without a pick the default is in use, which is the first of the list.
    let picked = controls.camera_device.as_deref();
    let default = || cameras.first().map(|camera| camera.id.as_str());
    let used = picked.or_else(default).filter(|_| controls.camera_live);
    cameras
        .iter()
        .filter(|camera| used != Some(camera.id.as_str()))
        .map(|camera| CallDevice {
            id: camera.id.as_str().into(),
            label: camera.label.as_str().into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use photon_types::MediaDevice;
    use photon_types::MediaDeviceKind;

    use super::*;

    fn offered(live: bool, picked: Option<&str>) -> Vec<String> {
        let camera = |id: &str| MediaDevice {
            id: id.to_owned(),
            label: format!("Camera {id}"),
            kind: MediaDeviceKind::VideoInput,
        };
        let controls = ControlsStatus {
            cameras: vec![camera("1"), camera("2")],
            camera_live: live,
            camera_device: picked.map(str::to_owned),
            ..ControlsStatus::default()
        };
        shown(&controls).iter().map(|camera| camera.id.to_string()).collect()
    }

    #[test]
    fn the_camera_that_films_the_user_is_not_offered() {
        assert_eq!(offered(true, Some("2")), ["1"]);
        assert_eq!(offered(true, None), ["2"], "the default is the first");
    }

    #[test]
    fn with_their_own_camera_off_every_camera_is_offered() {
        assert_eq!(offered(false, Some("2")), ["1", "2"]);
    }
}
