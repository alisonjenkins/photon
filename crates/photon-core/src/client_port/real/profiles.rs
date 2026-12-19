//! People's profiles.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use elementium_client::{MutualRoomsError, ProfileError, fetch_profile, mutual_rooms};
use serde_json::{Map, Value};

use super::*;
use crate::client_port::ProfilesPort;

impl ProfilesPort for RealPort {
    fn fetch_profile(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Map<String, Value>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            fetch_profile(&signed_in, &user_id)
                .await
                .map_err(|error| match error {
                    ProfileError::InvalidUserId { user_id } => {
                        ClientPortError::InvalidUserId { user_id }
                    }
                    ProfileError::Fetch(_) => ClientPortError::Failed {
                        operation: "Reading a profile",
                        source: cause(&error),
                    },
                })
        })
    }

    fn mutual_rooms(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            mutual_rooms(&signed_in, &user_id)
                .await
                .map_err(|error| match error {
                    MutualRoomsError::InvalidUserId { user_id } => {
                        ClientPortError::InvalidUserId { user_id }
                    }
                    MutualRoomsError::Store(_) => ClientPortError::Failed {
                        operation: "Finding rooms in common",
                        source: cause(&error),
                    },
                })
        })
    }
}
