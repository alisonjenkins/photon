//! The account's sessions.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use photon_client::AccountDevice;
use photon_client::DeviceSignOut;
use photon_client::NewDevice;
use photon_client::LinkCommand;
use photon_client::LinkStep;
use photon_client::account_devices;
use photon_client::link_device;
use photon_client::rename_device;
use photon_client::sign_out_devices;

use super::*;
use crate::client_port::DevicesPort;
use crate::client_port::LinkEnd;
use crate::client_port::Password;
use crate::client_port::devices::link_end;

impl DevicesPort for RealPort {
    fn account_devices(&self) -> BoxFuture<'static, Result<Vec<AccountDevice>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            account_devices(&signed_in)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Listing your sessions",
                    source: cause(&error),
                })
        })
    }

    fn poll_new_devices(&self) -> Option<Vec<NewDevice>> {
        self.inner.live().as_mut()?.new_devices.try_latest()
    }

    fn accept_new_devices(&self, device_ids: Vec<String>) {
        if let Some(live) = self.inner.live().as_ref() {
            live.new_devices.accept(device_ids);
        }
    }

    fn rename_device(
        &self,
        device_id: String,
        name: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            rename_device(&signed_in, &device_id, &name)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Renaming the session",
                    source: cause(&error),
                })
        })
    }

    fn sign_out_devices(
        &self,
        device_ids: Vec<String>,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<DeviceSignOut, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            sign_out_devices(
                &signed_in,
                &device_ids,
                password.as_ref().map(Password::expose),
            )
            .await
            .map_err(|error| ClientPortError::Failed {
                operation: "Signing sessions out",
                source: cause(&error),
            })
        })
    }

    fn start_device_verification(
        &self,
        device_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            let own = signed_in.session.meta.user_id.clone();
            let handle = VerificationHandle::request_device(
                &signed_in.client,
                &signed_in.session_id,
                &own,
                &device_id,
            )
            .await
            .map_err(|error| ClientPortError::Failed {
                operation: "Starting verification",
                source: cause(&error),
            })?;
            inner.track_verification(handle, String::new(), true);
            Ok(())
        })
    }

    fn link_device(
        &self,
        steps: UnboundedSender<LinkStep>,
        commands: UnboundedReceiver<LinkCommand>,
    ) -> BoxFuture<'static, Result<LinkEnd, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            let linked =
                link_device(&signed_in.client, &signed_in.session_id, steps, commands).await;
            link_end(linked)
        })
    }
}
