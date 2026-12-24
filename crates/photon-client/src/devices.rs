//! The account's sessions ("devices" in Matrix): list, rename and sign them out.

use matrix_sdk::HttpError;
use matrix_sdk::ruma::api::client::device::Device;
use matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::{
    AccountManagementActionData, DeviceDeleteData,
};
use matrix_sdk::ruma::api::client::uiaa;
use matrix_sdk::ruma::{DeviceId, OwnedDeviceId};

use crate::{AuthKind, SignedIn};

/// How far a session of the account can be trusted, as this one sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceTrust {
    /// Signed by the account's own identity, which this session has verified.
    Verified,
    /// The account's identity did not sign it.
    Unverified,
    /// This session has not verified the account's identity, so it cannot vouch for others.
    Unknown,
    /// It has no encryption keys, so there is nothing to verify.
    NoKeys,
}

/// One session of the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountDevice {
    pub device_id: String,
    pub name: Option<String>,
    /// When the homeserver last heard from it, in milliseconds since the Unix epoch.
    pub last_seen_ms: Option<u64>,
    pub last_seen_ip: Option<String>,
    pub trust: DeviceTrust,
    /// It is the session this client runs in.
    pub current: bool,
}

/// What came of signing a session out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceSignOut {
    Done,
    /// The homeserver wants the account's password first; nothing was signed out.
    NeedsPassword,
    /// The password was wrong; nothing was signed out.
    WrongPassword,
    /// The homeserver has sessions signed out on this web page of its own.
    OnWebsite(String),
    /// The homeserver wants a proof of identity that Photon cannot give.
    NotOffered,
}

/// Why the account's sessions could not be read or changed.
#[derive(Debug, thiserror::Error)]
pub enum DevicesError {
    #[error("the homeserver did not list the account's sessions")]
    List(#[source] HttpError),
    #[error("reading the account's keys from the local store")]
    Keys(#[source] matrix_sdk::Error),
    #[error("the homeserver did not rename the session")]
    Rename(#[source] HttpError),
    #[error("the homeserver did not sign the session out")]
    SignOut(#[source] HttpError),
}

/// Every session of the account, as the homeserver lists them.
///
/// # Errors
/// [`DevicesError`] when the homeserver or the local key store cannot be read.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "devices.list", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn account_devices(signed_in: &SignedIn) -> Result<Vec<AccountDevice>, DevicesError> {
    let client = &signed_in.client;
    let listed = client.devices().await.map_err(DevicesError::List)?.devices;
    let Some(own) = client.user_id() else {
        return Ok(Vec::new());
    };
    let encryption = client.encryption();
    let keys = encryption
        .get_user_devices(own)
        .await
        .map_err(DevicesError::Keys)?;
    let identity_verified = encryption
        .get_user_identity(own)
        .await
        .map_err(|error| DevicesError::Keys(error.into()))?
        .is_some_and(|identity| identity.is_verified());
    let current = client.device_id();
    let devices: Vec<_> = listed
        .into_iter()
        .map(|device| {
            let is_current = current == Some(&*device.device_id);
            let trust = trust(
                keys.get(&device.device_id)
                    .map(|keys| keys.is_cross_signed_by_owner()),
                identity_verified,
                is_current,
            );
            account_device(device, trust, is_current)
        })
        .collect();
    tracing::info!(devices = devices.len(), "sessions listed");
    Ok(devices)
}

/// `signed`: whether the account's identity signed the session, `None` when it has no keys.
/// A signature counts only once this session trusts that identity: until then the homeserver
/// could have made it up.
const fn trust(signed: Option<bool>, identity_verified: bool, current: bool) -> DeviceTrust {
    match signed {
        None => DeviceTrust::NoKeys,
        Some(true) if identity_verified => DeviceTrust::Verified,
        Some(_) if !identity_verified && !current => DeviceTrust::Unknown,
        Some(_) => DeviceTrust::Unverified,
    }
}

fn account_device(device: Device, trust: DeviceTrust, current: bool) -> AccountDevice {
    AccountDevice {
        device_id: device.device_id.to_string(),
        name: device.display_name.filter(|name| !name.trim().is_empty()),
        last_seen_ms: device.last_seen_ts.map(|at| at.get().into()),
        last_seen_ip: device.last_seen_ip.filter(|ip| !ip.is_empty()),
        trust,
        current,
    }
}

/// Call the session `device_id` `name`.
///
/// # Errors
/// [`DevicesError::Rename`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "devices.rename", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn rename_device(
    signed_in: &SignedIn,
    device_id: &str,
    name: &str,
) -> Result<(), DevicesError> {
    let device = <&DeviceId>::from(device_id);
    signed_in
        .client
        .rename_device(device, name)
        .await
        .map_err(DevicesError::Rename)?;
    tracing::info!("session renamed");
    Ok(())
}

/// Sign the sessions `device_ids` out, with the account's `password` once the homeserver has
/// asked for it. It signs out all of them or none.
///
/// An account that signed in on the homeserver's web page manages its sessions
/// there, so for those this only says where.
///
/// # Errors
/// [`DevicesError::SignOut`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "devices.sign_out", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn sign_out_devices(
    signed_in: &SignedIn,
    device_ids: &[String],
    password: Option<&str>,
) -> Result<DeviceSignOut, DevicesError> {
    let devices: Vec<_> = device_ids
        .iter()
        .map(|id| OwnedDeviceId::from(id.as_str()))
        .collect();
    if signed_in.session.meta.auth_kind == AuthKind::Oidc {
        return Ok(account_page(signed_in, &devices)
            .await
            .map_or(DeviceSignOut::NotOffered, DeviceSignOut::OnWebsite));
    }
    let Err(refused) = signed_in.client.delete_devices(&devices, None).await else {
        return Ok(DeviceSignOut::Done);
    };
    let Some(wanted) = refused.as_uiaa_response() else {
        // A homeserver can take passwords and still keep its sessions on a web page.
        return account_page(signed_in, &devices)
            .await
            .map(DeviceSignOut::OnWebsite)
            .ok_or(DevicesError::SignOut(refused));
    };
    if !takes_password(wanted) {
        tracing::info!("the homeserver takes no password to sign a session out");
        return Ok(DeviceSignOut::NotOffered);
    }
    let Some(password) = password else {
        return Ok(DeviceSignOut::NeedsPassword);
    };
    let user = uiaa::UserIdentifier::Matrix(uiaa::MatrixUserIdentifier::new(
        signed_in.session.meta.user_id.clone(),
    ));
    let mut proof = uiaa::Password::new(user, password.to_owned());
    proof.session.clone_from(&wanted.session);
    let proof = uiaa::AuthData::Password(proof);
    match signed_in.client.delete_devices(&devices, Some(proof)).await {
        Ok(_) => {
            tracing::info!(sessions = devices.len(), "other sessions signed out");
            Ok(DeviceSignOut::Done)
        }
        // Asked for the same proof again: this one did not do.
        Err(error) if error.as_uiaa_response().is_some() => Ok(DeviceSignOut::WrongPassword),
        Err(error) => Err(DevicesError::SignOut(error)),
    }
}

/// Whether the password alone is one of the ways to prove who asks.
fn takes_password(wanted: &uiaa::UiaaInfo) -> bool {
    wanted
        .flows
        .iter()
        .any(|flow| *flow.stages == [uiaa::AuthType::Password])
}

/// The homeserver's own page for signing `devices` out, if it has one: the page about one of
/// them, or the list for several.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn account_page(signed_in: &SignedIn, devices: &[OwnedDeviceId]) -> Option<String> {
    let metadata = signed_in
        .client
        .oauth()
        .cached_server_metadata()
        .await
        .inspect_err(|error| tracing::info!(%error, "the homeserver names no account page"))
        .ok()?;
    let action = match devices {
        [device] => AccountManagementActionData::DeviceDelete(DeviceDeleteData::new(device)),
        _ => AccountManagementActionData::DevicesList,
    };
    metadata
        .account_management_url_with_action(action)
        .map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_counts_only_from_an_identity_this_session_verified() {
        assert_eq!(trust(Some(true), true, false), DeviceTrust::Verified);
        assert_eq!(trust(Some(true), true, true), DeviceTrust::Verified);
        assert_eq!(trust(Some(false), true, false), DeviceTrust::Unverified);
        assert_eq!(trust(Some(true), false, false), DeviceTrust::Unknown);
        assert_eq!(trust(Some(false), false, false), DeviceTrust::Unknown);
    }

    #[test]
    fn this_session_is_unverified_until_the_identity_is_verified_and_signed_it() {
        assert_eq!(trust(Some(true), false, true), DeviceTrust::Unverified);
        assert_eq!(trust(Some(false), true, true), DeviceTrust::Unverified);
    }

    #[test]
    fn a_session_without_keys_has_nothing_to_verify() {
        assert_eq!(trust(None, true, false), DeviceTrust::NoKeys);
        assert_eq!(trust(None, false, true), DeviceTrust::NoKeys);
    }

    #[test]
    fn only_the_password_on_its_own_is_enough() {
        let info = |stages: &[uiaa::AuthType]| {
            uiaa::UiaaInfo::new(vec![uiaa::AuthFlow::new(stages.to_vec())])
        };
        assert!(takes_password(&info(&[uiaa::AuthType::Password])));
        assert!(!takes_password(&info(&[uiaa::AuthType::Sso])));
        assert!(!takes_password(&info(&[
            uiaa::AuthType::Password,
            uiaa::AuthType::EmailIdentity
        ])));
    }
}
