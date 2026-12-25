//! Keeping what the user has written and not sent, in the SDK's state store.
//!
//! The store's own place for a composer's draft is used, as the store encrypts it; what goes
//! in through `set_custom_value` it writes as it is. One entry holds every draft, under a room
//! id no homeserver gives out, so one read at start says which rooms have one.

use matrix_sdk::ComposerDraft;
use matrix_sdk::ComposerDraftType;
use matrix_sdk::StoreError;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::room_id;
use matrix_sdk_base::StateStoreDataKey;
use matrix_sdk_base::StateStoreDataValue;

use crate::SignedIn;

/// Where the drafts are: no room has this id, as `.invalid` is no server's name.
fn place() -> &'static RoomId {
    room_id!("!drafts:photon.invalid")
}

/// The store could not be read or written.
#[derive(Debug, thiserror::Error)]
#[error("the kept drafts could not be reached")]
pub struct KeptDraftsError(#[from] StoreError);

/// What [`keep_drafts`] last kept for this account, if anything.
///
/// # Errors
/// [`KeptDraftsError`] when the store cannot be read.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "drafts.read_kept", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn kept_drafts(signed_in: &SignedIn) -> Result<Option<String>, KeptDraftsError> {
    Ok(kept(signed_in, place()).await?)
}

/// Keep `drafts`, whatever the caller makes of the text, in place of what was kept; with
/// `None`, keep nothing.
///
/// # Errors
/// [`KeptDraftsError`] when the store cannot be written.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "drafts.keep", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn keep_drafts(
    signed_in: &SignedIn,
    drafts: Option<String>,
) -> Result<(), KeptDraftsError> {
    Ok(keep(signed_in, place(), drafts).await?)
}

/// The text kept at `place`, if any.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn kept(signed_in: &SignedIn, place: &RoomId) -> Result<Option<String>, StoreError> {
    let store = signed_in.client.state_store();
    let kept = store
        .get_kv_data(StateStoreDataKey::ComposerDraft(place, None))
        .await?;
    Ok(kept
        .and_then(StateStoreDataValue::into_composer_draft)
        .map(|draft| draft.plain_text))
}

/// Keep `text`, encrypted, at `place`; with `None`, keep nothing there.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn keep(
    signed_in: &SignedIn,
    place: &RoomId,
    text: Option<String>,
) -> Result<(), StoreError> {
    let store = signed_in.client.state_store();
    let key = StateStoreDataKey::ComposerDraft(place, None);
    match text {
        Some(plain_text) => {
            let draft = ComposerDraft {
                plain_text,
                html_text: None,
                draft_type: ComposerDraftType::NewMessage,
                attachments: Vec::new(),
            };
            store
                .set_kv_data(key, StateStoreDataValue::ComposerDraft(draft))
                .await?;
        }
        None => store.remove_kv_data(key).await?,
    }
    Ok(())
}
