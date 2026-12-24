//! [`LinkDeviceApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::DevicesPort;
use futures_channel::mpsc::unbounded;
use futures_util::StreamExt;
use futures_util::future::join;
use photon_api::Observable;
use photon_api::link_device::LinkDeviceApi;
use photon_api::link_device::LinkDeviceVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: DevicesPort> LinkDeviceApi for Core<P> {
    fn link_device(&self) -> &Observable<Option<LinkDeviceVm>> {
        self.link_device.vm()
    }

    fn start_link(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let (run, answers) = self.link_device.start();
        let (steps, mut taken) = unbounded();
        let linking = self.port.link_device(steps, answers);
        let shared = Arc::clone(&self.link_device);
        Box::pin(
            async move {
                // Both end together: the linking drops its end of `steps` when it is over.
                let follow = async {
                    while let Some(step) = taken.next().await {
                        shared.step(run, step);
                    }
                };
                let (answer, ()) = join(linking, follow).await;
                shared.ended(run, answer);
            }
            .instrument(tracing::info_span!("link_device")),
        )
    }

    fn send_link_digits(&self, typed: &str) -> bool {
        self.link_device.digits(typed)
    }

    fn allow_link(&self) -> Option<Arc<str>> {
        self.link_device.allow()
    }

    fn close_link(&self) {
        self.link_device.close();
    }
}
