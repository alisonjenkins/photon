// A GUI crate must not be able to implement the core: `PhotonCore` is sealed, and the seal
// is only nameable with feature `implementor`. Every feature trait is implemented here, so
// the seal is the one thing missing.
use photon_api::calls::CallApi;
use photon_api::drafts::DraftsApi;
use photon_api::encryption::EncryptionApi;
use photon_api::keymap::KeymapApi;
use photon_api::rooms::RoomsApi;
use photon_api::sealed::Sealed;
use photon_api::session::SessionApi;
use photon_api::settings::SettingsApi;
use photon_api::share::ShareApi;
use photon_api::sounds::SoundsApi;
use photon_api::timeline::TimelineApi;
use photon_api::PhotonCore;

struct Gui;

impl Sealed for Gui {}
impl SessionApi for Gui {}
impl RoomsApi for Gui {}
impl TimelineApi for Gui {}
impl DraftsApi for Gui {}
impl EncryptionApi for Gui {}
impl CallApi for Gui {}
impl ShareApi for Gui {}
impl SettingsApi for Gui {}
impl SoundsApi for Gui {}
impl KeymapApi for Gui {}
impl PhotonCore for Gui {}

fn main() {}
