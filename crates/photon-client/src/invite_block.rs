//! Refusing every invite (MSC4380, spec 021 S9).
//!
//! The choice is account data that the homeserver acts on: it refuses new invites itself and
//! stops sending the ones waiting.

use matrix_sdk::ruma::api::{FeatureFlag, MatrixVersion, SupportedVersions};
use matrix_sdk::ruma::events::invite_permission_config::{
    InvitePermissionAction, InvitePermissionConfigEventContent,
};

use crate::SignedIn;

/// What a homeserver with the stable feature, but not yet the spec version that has it, lists.
const STABLE_FEATURE: &str = "org.matrix.msc4380.stable";

/// Why the choice was not read or changed.
#[derive(Debug, thiserror::Error)]
pub enum InviteBlockError {
    #[error("the homeserver did not say what it offers")]
    Versions(#[source] matrix_sdk::HttpError),
    #[error("the homeserver did not answer")]
    Request(#[source] matrix_sdk::Error),
}

/// Whether the account refuses every invite; `None` when its homeserver does not offer that.
///
/// # Errors
/// [`InviteBlockError`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "invite_block.read", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn invites_blocked(signed_in: &SignedIn) -> Result<Option<bool>, InviteBlockError> {
    let versions = signed_in
        .client
        .supported_versions()
        .await
        .map_err(InviteBlockError::Versions)?;
    if !offers(&versions) {
        return Ok(None);
    }
    let config = signed_in
        .client
        .account()
        .fetch_invite_permission_config()
        .await
        .map_err(InviteBlockError::Request)?;
    let action = config.and_then(|config| config.default_action);
    Ok(Some(matches!(action, Some(InvitePermissionAction::Block))))
}

/// Refuse every invite from now on, or take them again.
///
/// # Errors
/// [`InviteBlockError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "invite_block.set", skip_all, fields(session_id = %signed_in.session_id, block))]
pub async fn block_invites(signed_in: &SignedIn, block: bool) -> Result<(), InviteBlockError> {
    let mut config = InvitePermissionConfigEventContent::new();
    config.default_action = block.then_some(InvitePermissionAction::Block);
    signed_in
        .client
        .account()
        .set_invite_permission_config(config)
        .await
        .map_err(InviteBlockError::Request)?;
    tracing::info!("changed whether invites are refused");
    Ok(())
}

fn offers(versions: &SupportedVersions) -> bool {
    versions.features.contains(&FeatureFlag::from(STABLE_FEATURE))
        || versions
            .versions
            .iter()
            .any(|version| *version >= MatrixVersion::V1_18)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(versions: &[&str], features: &[(&str, bool)]) -> SupportedVersions {
        let versions: Vec<String> = versions.iter().map(ToString::to_string).collect();
        let features = features
            .iter()
            .map(|&(feature, on)| (feature.to_owned(), on))
            .collect();
        SupportedVersions::from_parts(&versions, &features)
    }

    #[test]
    fn it_is_offered_from_spec_1_18_or_by_the_stable_feature_only() {
        assert!(offers(&server(&["v1.18"], &[])));
        assert!(offers(&server(&["v1.11", "v1.19"], &[])));
        assert!(offers(&server(&["v1.11"], &[(STABLE_FEATURE, true)])));
        assert!(!offers(&server(&["v1.17"], &[])));
        assert!(!offers(&server(&["v1.11"], &[(STABLE_FEATURE, false)])));
        // It keeps the choice under another name, which this does not write.
        let unstable = [("org.matrix.msc4380", true)];
        assert!(!offers(&server(&["v1.11"], &unstable)));
    }
}
