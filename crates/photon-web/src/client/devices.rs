//! The account's sessions.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::AccountDevice;
use photon_client::DeviceSignOut;
use photon_client::NewDevice;
use photon_core::client_port::DevicesPort;
use photon_core::client_port::Password;

use super::*;

impl DevicesPort for WebClientPort {
    fn account_devices(&self) -> BoxFuture<'static, Result<Vec<AccountDevice>, ClientPortError>> {
        self.forward("Listing your sessions", |port| port.account_devices())
    }

    fn poll_new_devices(&self) -> Option<Vec<NewDevice>> {
        self.next(|inbox| &inbox.new_devices)
    }

    fn accept_new_devices(&self, device_ids: Vec<String>) {
        let posted = self
            .actor
            .post(move |port| async move { port.accept_new_devices(device_ids) });
        if !posted {
            tracing::warn!("the client has stopped; new sessions not accepted");
        }
    }

    fn rename_device(
        &self,
        device_id: String,
        name: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Renaming the session", move |port| {
            port.rename_device(device_id, name)
        })
    }

    fn sign_out_device(
        &self,
        device_id: String,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<DeviceSignOut, ClientPortError>> {
        self.forward("Signing the session out", move |port| {
            port.sign_out_device(device_id, password)
        })
    }

    fn start_device_verification(
        &self,
        device_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Starting verification", move |port| {
            port.start_device_verification(device_id)
        })
    }
}
