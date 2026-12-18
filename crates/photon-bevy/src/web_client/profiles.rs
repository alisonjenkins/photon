//! People's profiles.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use serde_json::{Map, Value};

use super::*;
use crate::client_port::ProfilesPort;

impl ProfilesPort for WebClientPort {
    fn fetch_profile(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Map<String, Value>, ClientPortError>> {
        self.forward("Reading a profile", move |port| port.fetch_profile(user_id))
    }

    fn mutual_rooms(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        self.forward("Finding rooms in common", move |port| {
            port.mutual_rooms(user_id)
        })
    }
}
