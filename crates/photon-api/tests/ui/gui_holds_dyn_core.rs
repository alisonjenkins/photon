// A GUI cannot hold the core, one of its areas or a view as a trait object, so every call
// through the contracts is resolved at compile time: no vtable between GUI and core
// (SC-006). It takes `C: PhotonCore` or `V: TimelineView` as a generic instead.
use photon_api::PhotonCore;
use photon_api::calls::CallApi;
use photon_api::drafts::DraftsApi;
use photon_api::encryption::EncryptionApi;
use photon_api::events::EventsApi;
use photon_api::frontend::TimelineView;
use photon_api::keymap::KeymapApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::SessionApi;
use photon_api::settings::SettingsApi;
use photon_api::share::ShareApi;
use photon_api::sounds::SoundsApi;
use photon_api::timeline::TimelineApi;

fn core(_: &dyn PhotonCore) {}
fn calls(_: &dyn CallApi) {}
fn drafts(_: &dyn DraftsApi) {}
fn encryption(_: &dyn EncryptionApi) {}
fn events(_: &dyn EventsApi) {}
fn keymap(_: &dyn KeymapApi) {}
fn rooms(_: &dyn RoomsApi) {}
fn session(_: &dyn SessionApi) {}
fn settings(_: &dyn SettingsApi) {}
fn share(_: &dyn ShareApi) {}
fn sounds(_: &dyn SoundsApi) {}
fn timeline(_: &dyn TimelineApi) {}

fn view(_: &mut dyn TimelineView) {}

fn main() {}
