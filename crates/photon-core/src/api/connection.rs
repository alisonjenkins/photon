//! [`ConnectionApi`](photon_api) for [`Core`].

use photon_api::Observable;
use photon_api::UserId;
use photon_api::connection::ConnectionApi;
use photon_api::connection::ConnectionVm;

use crate::Core;

impl<P> ConnectionApi for Core<P> {
    fn connection(&self) -> &Observable<Option<ConnectionVm>> {
        self.calls.connection().vm()
    }

    fn watch_connection(&self, user: Option<&UserId>) {
        self.calls.connection().watch(user);
    }
}
