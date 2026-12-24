//! The account's other sessions: list, rename, verify and sign them out.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use photon_api::link_device::LinkFailure;
use photon_client::AccountDevice;
use photon_client::DeviceSignOut;
use photon_client::LinkCommand;
use photon_client::LinkDeviceError;
use photon_client::LinkStep;
use photon_platform::BoxFuture;

use super::*;

/// How linking another device ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkEnd {
    Linked,
    NotLinked(LinkFailure),
}

/// What the port says of a linking that ended with `answer`.
pub(super) fn link_end(answer: Result<(), LinkDeviceError>) -> Result<LinkEnd, ClientPortError> {
    let failure = match answer {
        Ok(()) => return Ok(LinkEnd::Linked),
        Err(LinkDeviceError::NotOffered) => LinkFailure::NotOffered,
        Err(LinkDeviceError::NoKeys) => LinkFailure::NotVerified,
        Err(LinkDeviceError::WrongDigits) => LinkFailure::WrongDigits,
        Err(LinkDeviceError::Expired) => LinkFailure::Expired,
        Err(LinkDeviceError::Cancelled) => LinkFailure::Refused,
        Err(error) => {
            return Err(ClientPortError::Failed {
                operation: "Linking a device",
                source: cause(&error),
            });
        }
    };
    Ok(LinkEnd::NotLinked(failure))
}

/// The account's sessions.
/// Part of [`ClientPort`].
pub trait DevicesPort {
    /// Every session of the account.
    fn account_devices(&self) -> BoxFuture<'static, Result<Vec<AccountDevice>, ClientPortError>> {
        unsupported("Listing your sessions")
    }

    /// Call the session `device_id` `name`.
    fn rename_device(
        &self,
        device_id: String,
        name: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((device_id, name));
        unsupported("Renaming the session")
    }

    /// Sign the session `device_id` out, with the account's password if the homeserver asked
    /// for it before.
    fn sign_out_device(
        &self,
        device_id: String,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<DeviceSignOut, ClientPortError>> {
        drop((device_id, password));
        unsupported("Signing the session out")
    }

    /// Ask the session `device_id` to verify with this one. The flow shows up through
    /// [`EncryptionPort::poll_verification`].
    fn start_device_verification(
        &self,
        device_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(device_id);
        unsupported("Verifying another session")
    }

    /// Sign another device in with a QR code: each step goes to `steps`, and the user's answers
    /// come from `commands`. It is given up when the sender of `commands` is dropped.
    fn link_device(
        &self,
        steps: UnboundedSender<LinkStep>,
        commands: UnboundedReceiver<LinkCommand>,
    ) -> BoxFuture<'static, Result<LinkEnd, ClientPortError>> {
        drop((steps, commands));
        unsupported("Linking a device")
    }
}

fn unsupported<T>(operation: &'static str) -> BoxFuture<'static, Result<T, ClientPortError>> {
    Box::pin(async move { Err(ClientPortError::Unsupported { operation }) })
}

impl<T: DevicesPort + ?Sized> DevicesPort for std::sync::Arc<T> {
    fn account_devices(&self) -> BoxFuture<'static, Result<Vec<AccountDevice>, ClientPortError>> {
        (**self).account_devices()
    }

    fn rename_device(
        &self,
        device_id: String,
        name: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).rename_device(device_id, name)
    }

    fn sign_out_device(
        &self,
        device_id: String,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<DeviceSignOut, ClientPortError>> {
        (**self).sign_out_device(device_id, password)
    }

    fn start_device_verification(
        &self,
        device_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).start_device_verification(device_id)
    }

    fn link_device(
        &self,
        steps: UnboundedSender<LinkStep>,
        commands: UnboundedReceiver<LinkCommand>,
    ) -> BoxFuture<'static, Result<LinkEnd, ClientPortError>> {
        (**self).link_device(steps, commands)
    }
}
