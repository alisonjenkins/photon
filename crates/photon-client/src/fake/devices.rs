//! The account's sessions in the fake: list, rename and sign them out.

use super::{FakeClient, FakeError, Operation};
use crate::{AccountDevice, DeviceSignOut, VerificationState};

/// How the fake homeserver has a session signed out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SignOutBy {
    /// With the account's password ([`FakeClient::with_account`]).
    #[default]
    Password,
    /// On this web page.
    Website(String),
    /// With something Photon cannot give.
    Other,
}

impl FakeClient {
    /// Give the account these sessions.
    #[must_use]
    pub fn with_devices(self, devices: Vec<AccountDevice>) -> Self {
        self.state().devices = devices;
        self
    }

    /// Have sessions signed out this way.
    #[must_use]
    pub fn with_device_sign_out(self, by: SignOutBy) -> Self {
        self.state().device_sign_out = by;
        self
    }

    /// The account's sessions.
    ///
    /// # Errors
    /// The scripted failure, or [`FakeError::SignedOut`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn account_devices(&self) -> Result<Vec<AccountDevice>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::AccountDevices)?;
        Self::signed_in(&state, Operation::AccountDevices)?;
        Ok(state.devices.clone())
    }

    /// Call the session `device_id` `name`.
    ///
    /// # Errors
    /// The scripted failure, or [`FakeError::SignedOut`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn rename_device(&self, device_id: &str, name: &str) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::RenameDevice)?;
        Self::signed_in(&state, Operation::RenameDevice)?;
        for device in &mut state.devices {
            if device.device_id == device_id {
                device.name = Some(name.to_owned());
            }
        }
        Ok(())
    }

    /// Sign the sessions `device_ids` out, the way [`Self::with_device_sign_out`] says.
    ///
    /// # Errors
    /// The scripted failure, or [`FakeError::SignedOut`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn sign_out_devices(
        &self,
        device_ids: &[String],
        password: Option<&str>,
    ) -> Result<DeviceSignOut, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SignOutDevice)?;
        Self::signed_in(&state, Operation::SignOutDevice)?;
        match &state.device_sign_out {
            SignOutBy::Website(page) => return Ok(DeviceSignOut::OnWebsite(page.clone())),
            SignOutBy::Other => return Ok(DeviceSignOut::NotOffered),
            SignOutBy::Password => {}
        }
        let Some(password) = password else {
            return Ok(DeviceSignOut::NeedsPassword);
        };
        if state.password.as_ref().map(|(_, own)| own.as_str()) != Some(password) {
            return Ok(DeviceSignOut::WrongPassword);
        }
        state.devices.retain(|device| !device_ids.contains(&device.device_id));
        Ok(DeviceSignOut::Done)
    }

    /// Start verifying the account's session `device_id`. The flow reads `Requested`.
    ///
    /// # Errors
    /// [`FakeError::NoVerification`] when the account has no such session.
    pub async fn start_device_verification(
        &self,
        device_id: &str,
    ) -> Result<VerificationState, FakeError> {
        let known = self
            .state()
            .devices
            .iter()
            .any(|device| device.device_id == device_id);
        if !known {
            return Err(FakeError::NoVerification);
        }
        self.start_verification().await
    }
}
