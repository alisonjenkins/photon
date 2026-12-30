//! People's profiles.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::{OwnPresence, SeenPresence};
use serde_json::{Map, Value};

use super::*;
use crate::client_port::ProfilesPort;

impl ProfilesPort for FakePort {
    fn fetch_profile(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Map<String, Value>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .profile(&user_id)
                .await
                .map_err(|error| map_error("Reading a profile", error))
        })
    }

    fn mutual_rooms(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .mutual_rooms(&user_id)
                .await
                .map_err(|error| map_error("Finding rooms in common", error))
        })
    }

    fn room_name_of(
        &self,
        room_id: String,
        user_id: String,
    ) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .room_name_of(&room_id, &user_id)
                .await
                .map_err(|error| map_error("Reading a room name", error))
        })
    }

    fn save_profile_field(
        &self,
        key: &'static str,
        value: Option<Value>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .save_own_profile_field(key, value)
                .await
                .map_err(|error| map_error("Saving your profile", error))
        })
    }

    fn set_own_picture(
        &self,
        picture: Option<Vec<u8>>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("set_own_picture");
        let url = picture.map(|bytes| {
            self.client.note_upload(bytes);
            Value::from("mxc://fake.invalid/own-picture")
        });
        self.save_profile_field("avatar_url", url)
    }

    fn set_presence(
        &self,
        presence: OwnPresence,
    ) -> BoxFuture<'static, Result<OwnPresence, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_own_presence(presence)
                .await
                .map_err(|error| map_error("Setting your presence", error))
        })
    }

    fn fetch_presence(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<SeenPresence, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .fetch_presence(&user_id)
                .await
                .map_err(|error| map_error("Reading a presence", error))
        })
    }

    fn find_people(
        &self,
        term: String,
        limit: u32,
    ) -> BoxFuture<'static, Result<Vec<photon_client::FoundUser>, ClientPortError>> {
        self.log_request("find_people");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .find_people(&term, limit)
                .await
                .map_err(|error| map_error("Finding people", error))
        })
    }

    fn known_people(
        &self,
        fetch: bool,
    ) -> BoxFuture<'static, Result<Vec<photon_client::FoundUser>, ClientPortError>> {
        let partners = self.client.known_people(fetch);
        Box::pin(async move { Ok(partners) })
    }

    fn friends(&self) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        self.log_request("friends");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .friends()
                .await
                .map_err(|error| map_error("Reading your friends", error))
        })
    }

    fn set_friend(
        &self,
        user_id: String,
        friend: bool,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        self.log_request("set_friend");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_friend(&user_id, friend)
                .await
                .map_err(|error| map_error("Changing your friends", error))
        })
    }

    fn ignored_people(&self) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .ignored_people()
                .await
                .map_err(|error| map_error("Reading who you ignore", error))
        })
    }

    fn set_ignored(
        &self,
        user_id: String,
        ignored: bool,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        self.log_request("set_ignored");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_ignored(&user_id, ignored)
                .await
                .map_err(|error| map_error("Changing who you ignore", error))
        })
    }

    fn invites_blocked(&self) -> BoxFuture<'static, Result<Option<bool>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .invites_blocked()
                .await
                .map_err(|error| map_error("Reading who may invite you", error))
        })
    }

    fn block_invites(&self, block: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("block_invites");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .block_invites(block)
                .await
                .map_err(|error| map_error("Changing who may invite you", error))
        })
    }

    fn show_media(
        &self,
        _ask: bool,
    ) -> BoxFuture<'static, Result<photon_client::ShowMedia, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .show_media()
                .await
                .map_err(|error| map_error("Reading which pictures show", error))
        })
    }

    fn set_show_media(
        &self,
        choice: photon_client::ShowMedia,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("set_show_media");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_show_media(choice)
                .await
                .map_err(|error| map_error("Changing which pictures show", error))
        })
    }
}
