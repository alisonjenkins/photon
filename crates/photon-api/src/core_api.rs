//! `PhotonCore`: the one trait a GUI is generic over, sealed so only `photon-core` can
//! implement it (research R7).
//!
//! Rust cannot seal a trait to exactly one other crate. The sealing trait is nameable only
//! with feature `implementor`, which `scripts/check-crate-boundaries.sh` allows `photon-core`
//! alone to enable.

use crate::calls::CallApi;
use crate::drafts::DraftsApi;
use crate::encryption::EncryptionApi;
use crate::keymap::KeymapApi;
use crate::rooms::RoomsApi;
use crate::session::SessionApi;
use crate::settings::SettingsApi;
use crate::share::ShareApi;
use crate::sounds::SoundsApi;
use crate::timeline::TimelineApi;

mod private {
    /// Implemented by the core type, and only nameable with feature `implementor`.
    pub trait Sealed {}
}

#[cfg(any(test, feature = "implementor"))]
pub use private::Sealed;

/// Everything the core offers a GUI.
pub trait PhotonCore:
    private::Sealed
    + SessionApi
    + RoomsApi
    + TimelineApi
    + DraftsApi
    + EncryptionApi
    + CallApi
    + ShareApi
    + SettingsApi
    + SoundsApi
    + KeymapApi
{
}

impl<T> PhotonCore for T where
    T: private::Sealed
        + SessionApi
        + RoomsApi
        + TimelineApi
        + DraftsApi
        + EncryptionApi
        + CallApi
        + ShareApi
        + SettingsApi
        + SoundsApi
        + KeymapApi
{
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(crate::Observable<crate::settings::SettingsVm>);
    impl Sealed for Fake {}
    impl SessionApi for Fake {}
    impl RoomsApi for Fake {}
    impl TimelineApi for Fake {}
    impl DraftsApi for Fake {}
    impl EncryptionApi for Fake {}
    impl CallApi for Fake {}
    impl ShareApi for Fake {}
    impl SettingsApi for Fake {
        fn settings(&self) -> &crate::Observable<crate::settings::SettingsVm> {
            &self.0
        }

        fn edit_setting(
            &self,
            _: &str,
            _: &str,
            _: crate::settings::Edit,
        ) -> Result<(), crate::settings::SettingsEditError> {
            Ok(())
        }
    }
    impl SoundsApi for Fake {}
    impl KeymapApi for Fake {}

    const fn needs_core<C: PhotonCore>() {}

    #[test]
    fn a_type_with_every_feature_trait_and_the_seal_is_a_core() {
        needs_core::<Fake>();
    }
}
