//! People's profiles.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::{
    MutualRoomsError, OwnPresence, PresenceError, ProfileError, RoomNameError, SaveProfileError,
    SeenPresence, fetch_presence, fetch_profile, find_people, mutual_rooms, room_name_of,
    save_own_profile_field, set_own_picture, set_own_presence,
};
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

    fn room_name_of(
        &self,
        room_id: String,
        user_id: String,
    ) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            room_name_of(&signed_in, &room_id, &user_id)
                .await
                .map_err(|error| match error {
                    RoomNameError::InvalidUserId { user_id } => {
                        ClientPortError::InvalidUserId { user_id }
                    }
                    RoomNameError::Store(_) => ClientPortError::Failed {
                        operation: "Reading a room name",
                        source: cause(&error),
                    },
                })
        })
    }

    fn save_profile_field(
        &self,
        key: &'static str,
        value: Option<Value>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            save_own_profile_field(&signed_in, key, value)
                .await
                .map_err(|error| match error {
                    SaveProfileError::InvalidValue { .. } | SaveProfileError::Save(_) => {
                        ClientPortError::Failed {
                            operation: "Saving your profile",
                            source: cause(&error),
                        }
                    }
                })
        })
    }

    fn set_own_picture(
        &self,
        picture: Option<Vec<u8>>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            set_own_picture(&signed_in, picture)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Changing your picture",
                    source: cause(&error),
                })
        })
    }

    fn set_presence(
        &self,
        presence: OwnPresence,
    ) -> BoxFuture<'static, Result<OwnPresence, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            set_own_presence(&signed_in, presence)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Setting your presence",
                    source: cause(&error),
                })
        })
    }

    fn fetch_presence(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<SeenPresence, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            fetch_presence(&signed_in, &user_id)
                .await
                .map_err(|error| match error {
                    PresenceError::InvalidUserId { user_id } => {
                        ClientPortError::InvalidUserId { user_id }
                    }
                    PresenceError::Set(_) | PresenceError::Fetch(_) => ClientPortError::Failed {
                        operation: "Reading a presence",
                        source: cause(&error),
                    },
                })
        })
    }

    fn find_people(
        &self,
        term: String,
        limit: u32,
    ) -> BoxFuture<'static, Result<Vec<photon_client::FoundUser>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            find_people(&signed_in, &term, limit)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Finding people",
                    source: cause(&error),
                })
        })
    }
}
