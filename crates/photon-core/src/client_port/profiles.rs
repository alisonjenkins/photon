//! People's profiles (spec 018).

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use elementium_platform::BoxFuture;
use serde_json::{Map, Value};

use super::*;

/// People's profiles.
/// Part of [`ClientPort`].
pub trait ProfilesPort {
    /// Every field of `user_id`'s profile, unchecked: [`crate::profile::Profile::from_fields`]
    /// reads them. Ports that cannot fetch profiles say so.
    fn fetch_profile(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Map<String, Value>, ClientPortError>> {
        let _ = user_id;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading a profile",
            })
        })
    }
}

impl<T: ProfilesPort + ?Sized> ProfilesPort for std::sync::Arc<T> {
    fn fetch_profile(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Map<String, Value>, ClientPortError>> {
        (**self).fetch_profile(user_id)
    }
}
