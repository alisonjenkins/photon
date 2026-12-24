//! [`AppLockApi`](photon_api) for [`Core`].

use crate::Core;
use photon_api::Observable;
use photon_api::app_lock::AppLockApi;
use photon_api::app_lock::AppLockVm;
use photon_api::app_lock::PinChange;
use photon_api::app_lock::PinEntry;
use photon_api::session::BoxFuture;
use photon_api::session::Password;

impl<P> AppLockApi for Core<P> {
    fn app_lock(&self) -> &Observable<AppLockVm> {
        self.events.lock().vm()
    }

    fn lock_app(&self) -> bool {
        self.events.lock().lock()
    }

    fn unlock_app(&self, pin: Password) -> Option<BoxFuture<()>> {
        self.events.lock().unlock(pin)
    }

    fn ask_pin(&self, change: PinChange) {
        self.events.lock().ask(change);
    }

    fn close_pin(&self) {
        self.events.lock().close();
    }

    fn save_pin(&self, entry: PinEntry) -> Option<BoxFuture<()>> {
        self.events.lock().save(entry)
    }
}
