//! The account's sessions.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::AccountDevice;
use photon_client::DeviceSignOut;
use photon_core::client_port::DevicesPort;
use photon_core::client_port::Password;

use super::*;

impl DevicesPort for WebClientPort {
    fn account_devices(&self) -> BoxFuture<'static, Result<Vec<AccountDevice>, ClientPortError>> {
        self.forward("Listing your sessions", |port| port.account_devices())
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

    fn sign_out_devices(
        &self,
        device_ids: Vec<String>,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<DeviceSignOut, ClientPortError>> {
        self.forward("Signing sessions out", move |port| {
            port.sign_out_devices(device_ids, password)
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
