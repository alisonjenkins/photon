//! Drafts kept between launches.

use photon_platform::BoxFuture;

use super::ClientPortError;

/// Drafts kept between launches.
/// Part of [`ClientPort`](super::ClientPort).
pub trait DraftsPort {
    /// What [`Self::keep_drafts`] last kept for the signed-in account.
    fn kept_drafts(&self) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the kept drafts",
            })
        })
    }

    /// Keep `drafts`, encrypted, until the account signs out; with `None`, keep nothing.
    fn keep_drafts(
        &self,
        drafts: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(drafts);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Keeping the drafts",
            })
        })
    }
}

impl<T: DraftsPort + ?Sized> DraftsPort for std::sync::Arc<T> {
    fn kept_drafts(&self) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        (**self).kept_drafts()
    }

    fn keep_drafts(
        &self,
        drafts: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).keep_drafts(drafts)
    }
}
