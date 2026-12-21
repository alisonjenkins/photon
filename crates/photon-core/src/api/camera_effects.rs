//! [`CameraEffectsApi`](photon_api) for [`Core`].

use crate::Core;
use photon_api::Observable;
use photon_api::camera_effects::CameraEffectEdit;
use photon_api::camera_effects::CameraEffectVm;
use photon_api::camera_effects::CameraEffectsApi;
use photon_api::camera_effects::CameraEffectsEditError;

impl<P> CameraEffectsApi for Core<P> {
    fn camera_effects(&self) -> &Observable<CameraEffectVm> {
        self.camera_page.vm()
    }

    #[tracing::instrument(name = "camera_effects.edit", skip(self))]
    fn edit_camera_effect(&self, edit: CameraEffectEdit) -> Result<(), CameraEffectsEditError> {
        self.camera_page.edit_camera_effect(edit)
    }
}
