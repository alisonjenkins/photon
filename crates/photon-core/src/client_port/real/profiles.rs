//! People's profiles.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::{
    FriendsError, IgnoreError, MutualRoomsError, OwnPresence, PresenceError, ProfileError, RoomNameError,
    SaveProfileError, SeenPresence, block_invites, fetch_presence, fetch_profile, find_people,
    ignored_people, invites_blocked, mutual_rooms, room_name_of, save_own_profile_field,
    set_ignored, set_own_picture, set_own_presence,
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

    fn known_people(
        &self,
        fetch: bool,
    ) -> BoxFuture<'static, Result<Vec<photon_client::FoundUser>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            Ok(photon_client::known_people(&signed_in, fetch).await)
        })
    }

    fn friends(&self) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::friends(&signed_in)
                .await
                .map_err(|error| friends_error(&error, "Reading your friends"))
        })
    }

    fn set_friend(
        &self,
        user_id: String,
        friend: bool,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::set_friend(&signed_in, &user_id, friend)
                .await
                .map_err(|error| friends_error(&error, "Changing your friends"))
        })
    }

    fn ignored_people(&self) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            ignored_people(&signed_in)
                .await
                .map_err(|error| ignore_error(&error, "Reading who you ignore"))
        })
    }

    fn set_ignored(
        &self,
        user_id: String,
        ignored: bool,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            set_ignored(&signed_in, &user_id, ignored)
                .await
                .map_err(|error| ignore_error(&error, "Changing who you ignore"))
        })
    }

    fn invites_blocked(&self) -> BoxFuture<'static, Result<Option<bool>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            invites_blocked(&signed_in)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Reading who may invite you",
                    source: cause(&error),
                })
        })
    }

    fn block_invites(&self, block: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            block_invites(&signed_in, block)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Changing who may invite you",
                    source: cause(&error),
                })
        })
    }

    fn show_media(
        &self,
        ask: bool,
    ) -> BoxFuture<'static, Result<photon_client::ShowMedia, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::show_media(&signed_in, ask)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Reading which pictures show",
                    source: cause(&error),
                })
        })
    }

    fn set_show_media(
        &self,
        choice: photon_client::ShowMedia,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::set_show_media(&signed_in, choice)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Changing which pictures show",
                    source: cause(&error),
                })
        })
    }
}

fn friends_error(error: &FriendsError, operation: &'static str) -> ClientPortError {
    match error {
        FriendsError::InvalidUserId { user_id } => ClientPortError::InvalidUserId {
            user_id: user_id.clone(),
        },
        FriendsError::OwnUserId => ClientPortError::OwnUserId,
        FriendsError::Request(_) | FriendsError::Unreadable => ClientPortError::Failed {
            operation,
            source: cause(error),
        },
    }
}

fn ignore_error(error: &IgnoreError, operation: &'static str) -> ClientPortError {
    match error {
        IgnoreError::InvalidUserId { user_id } => ClientPortError::InvalidUserId {
            user_id: user_id.clone(),
        },
        IgnoreError::OwnUserId => ClientPortError::OwnUserId,
        IgnoreError::Request(_) | IgnoreError::Unreadable(_) => ClientPortError::Failed {
            operation,
            source: cause(error),
        },
    }
}
