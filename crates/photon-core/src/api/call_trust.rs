//! [`CallTrustApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::CallsPort;
use photon_api::Observable;
use photon_api::call_trust::CallTrustApi;
use photon_api::call_trust::CallTrustVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: CallsPort> CallTrustApi for Core<P> {
    fn call_trust(&self) -> &Observable<CallTrustVm> {
        self.call_trust.vm()
    }

    fn poll_call_trust(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        if let Some((revision, mut devices)) =
            self.calls.other_devices_since(self.call_trust.revision())
        {
            // This account's own sessions are on the sessions page.
            devices.retain(|(user, _)| user != session.user().user_id.as_str());
            self.call_trust.follow(revision, devices);
        }
        if self.port.poll_trust_changed() {
            self.call_trust.changed();
        }
        let devices = self.call_trust.to_look_up()?;
        let asked = self.port.call_device_trust(devices.clone());
        let shared = Arc::clone(&self.call_trust);
        let span = tracing::info_span!("call.trust", devices = devices.len());
        Some(Box::pin(
            async move {
                let found = asked.await.inspect_err(|error| {
                    tracing::warn!(%error, "the people in the call were not checked");
                });
                shared.found(&devices, found.ok());
            }
            .instrument(span),
        ))
    }
}
