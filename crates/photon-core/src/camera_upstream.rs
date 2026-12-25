//! Stepping aside for a camera that is processed before Photon reads it (spec 020 T080).
//!
//! A virtual camera (OBS, `v4l2loopback`, a camera fan-out) usually carries a picture
//! someone already composed, and the OS's own background effects (macOS Portrait, Windows
//! Studio Effects) already blur it: a second effect on top would blur twice or cut the person
//! out of a scene they built. So on such a camera the effect is off, unless the person said
//! "Use Photon's anyway" on that camera. Virtual cameras are left alone only while
//! [`CameraEffectPrefs::skip_virtual_cameras`] is on (D9).

use photon_api::camera_effects::{CameraEffect, CameraEffectPrefs, UpstreamCamera};
use photon_text::tr;

/// The effect that runs on `camera`, given `prefs` and what processes it upstream.
#[must_use]
pub fn camera_in_effect(
    prefs: &CameraEffectPrefs,
    camera: Option<&str>,
    upstream: Option<&UpstreamCamera>,
) -> CameraEffect {
    let anyway =
        camera.is_some_and(|camera| prefs.effects_anyway_on.iter().any(|kept| &**kept == camera));
    let step_aside = match upstream {
        None => false,
        Some(UpstreamCamera::Virtual { .. }) => prefs.skip_virtual_cameras,
        Some(UpstreamCamera::OsPortrait | UpstreamCamera::OsStudioEffects) => true,
    };
    if step_aside && !anyway {
        CameraEffect::Off
    } else {
        prefs.effect.clone()
    }
}

/// What the Camera page says of `upstream` while Photon steps aside for it.
#[must_use]
pub fn camera_upstream_note(upstream: &UpstreamCamera) -> String {
    match upstream {
        UpstreamCamera::Virtual { name } => tr!(
            "\u{201c}{name}\u{201d} is a virtual camera, so its picture is probably composed \
             already. Photon leaves it as it is.", name = name
        ),
        UpstreamCamera::OsPortrait => {
            tr!("macOS Portrait is on, so Photon leaves the background to it.").to_owned()
        }
        UpstreamCamera::OsStudioEffects => {
            tr!("Windows Studio Effects is blurring the background, so Photon leaves it to it.")
                .to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photon_api::camera_effects::{
        BlurStrength, CameraEffect, CameraEffectEdit, CameraEffectPrefs, UpstreamCamera,
    };

    use super::{camera_in_effect, camera_upstream_note};

    const BLUR: CameraEffect = CameraEffect::Blur(BlurStrength::Light);

    fn blurring() -> CameraEffectPrefs {
        CameraEffectPrefs::default().apply(CameraEffectEdit::Effect(BLUR))
    }

    fn obs() -> UpstreamCamera {
        UpstreamCamera::Virtual {
            name: "OBS Virtual Camera".to_owned(),
        }
    }

    #[test]
    fn a_plain_camera_gets_the_chosen_effect() {
        assert_eq!(camera_in_effect(&blurring(), Some("cam"), None), BLUR);
    }

    #[test]
    fn a_virtual_camera_is_left_alone_while_skipping_them_is_on() {
        let prefs = blurring();
        assert_eq!(
            camera_in_effect(&prefs, Some("obs"), Some(&obs())),
            CameraEffect::Off
        );
        let prefs = prefs.apply(CameraEffectEdit::SkipVirtualCameras(false));
        assert_eq!(camera_in_effect(&prefs, Some("obs"), Some(&obs())), BLUR);
    }

    #[test]
    fn the_os_effects_are_always_left_to_the_os() {
        let prefs = blurring().apply(CameraEffectEdit::SkipVirtualCameras(false));
        for os in [UpstreamCamera::OsPortrait, UpstreamCamera::OsStudioEffects] {
            assert_eq!(
                camera_in_effect(&prefs, Some("cam"), Some(&os)),
                CameraEffect::Off
            );
        }
    }

    #[test]
    fn use_photons_anyway_holds_for_that_camera_only() {
        let prefs = blurring().apply(CameraEffectEdit::EffectsAnyway {
            camera: Arc::from("obs"),
            on: true,
        });
        assert_eq!(camera_in_effect(&prefs, Some("obs"), Some(&obs())), BLUR);
        assert_eq!(
            camera_in_effect(&prefs, Some("other"), Some(&obs())),
            CameraEffect::Off
        );
        assert_eq!(
            camera_in_effect(&prefs, None, Some(&obs())),
            CameraEffect::Off
        );
    }

    #[test]
    fn the_note_names_the_virtual_camera() {
        assert!(camera_upstream_note(&obs()).contains("\u{201c}OBS Virtual Camera\u{201d}"));
        assert!(camera_upstream_note(&UpstreamCamera::OsPortrait).starts_with("macOS Portrait"));
    }
}
