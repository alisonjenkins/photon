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

use super::*;
use crate::client_port::DevicesPort;
use crate::client_port::LinkEnd;
use crate::client_port::Password;
use crate::client_port::devices::link_end;

impl DevicesPort for FakePort {
    fn account_devices(&self) -> BoxFuture<'static, Result<Vec<AccountDevice>, ClientPortError>> {
        self.log_request("account_devices");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .account_devices()
                .await
                .map_err(|error| map_error("Listing your sessions", error))
        })
    }

    fn poll_new_devices(&self) -> Option<Vec<NewDevice>> {
        self.client.take_new_devices()
    }

    fn accept_new_devices(&self, device_ids: Vec<String>) {
        self.log_request("accept_new_devices");
        self.client.accept_new_devices(&device_ids);
    }

    fn rename_device(
        &self,
        device_id: String,
        name: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("rename_device");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .rename_device(&device_id, &name)
                .await
                .map_err(|error| map_error("Renaming the session", error))
        })
    }

    fn sign_out_devices(
        &self,
        device_ids: Vec<String>,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<DeviceSignOut, ClientPortError>> {
        self.log_request("sign_out_devices");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .sign_out_devices(&device_ids, password.as_ref().map(Password::expose))
                .await
                .map_err(|error| map_error("Signing the session out", error))
        })
    }

    fn start_device_verification(
        &self,
        device_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("start_device_verification");
        let client = self.client.clone();
        let port = self.clone();
        Box::pin(async move {
            let state = client
                .start_device_verification(&device_id)
                .await
                .map_err(|error| map_error("Starting verification", error))?;
            port.push_verification(VerificationUpdate::Began {
                other_user_id: String::new(),
                we_started: true,
                is_self: true,
            });
            port.push_verification(VerificationUpdate::State(state));
            Ok(())
        })
    }

    fn link_device(
        &self,
        steps: UnboundedSender<LinkStep>,
        commands: UnboundedReceiver<LinkCommand>,
    ) -> BoxFuture<'static, Result<LinkEnd, ClientPortError>> {
        self.log_request("link_device");
        let client = self.client.clone();
        Box::pin(async move {
            let linked = client.link_device(steps, commands).await;
            link_end(linked.map_err(|error| map_error("Linking a device", error))?)
        })
    }
}
