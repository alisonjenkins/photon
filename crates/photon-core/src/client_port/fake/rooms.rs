//! The room list, opening a room, and making or answering rooms.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::FoundRoom;
use photon_client::RoomDetails;
use photon_client::RoomEdit;
use photon_client::RoomPage;

use super::*;
use crate::client_port::RoomsPort;

impl RoomsPort for FakePort {
    fn room_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .members(&room_id)
                .await
                .map_err(|error| map_error("Reading the room's members", error))
        })
    }

    fn edit_room(
        &self,
        room_id: String,
        edit: RoomEdit,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("edit_room");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .edit_room(&room_id, edit)
                .await
                .map_err(|error| map_error("Changing the room", error))?;
            report_room_list(&client, &diffs, "Changing the room").await
        })
    }

    /// Waits for nothing: with `known` still true it refuses, so a test that runs what the app
    /// starts ends, and one that wants a change makes it before it asks.
    fn room_details(
        &self,
        room_id: String,
        known: Option<RoomDetails>,
    ) -> BoxFuture<'static, Result<RoomDetails, ClientPortError>> {
        self.log_request("room_details");
        let client = self.client.clone();
        Box::pin(async move {
            let details = client
                .room_details(&room_id)
                .await
                .map_err(|error| map_error("Reading the room", error))?;
            if known.as_ref() == Some(&details) {
                return Err(ClientPortError::Unsupported {
                    operation: "Waiting for the room to change",
                });
            }
            Ok(details)
        })
    }

    fn start_room_list(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            let rooms = client
                .room_list()
                .await
                .map_err(|error| map_error("Loading the room list", error))?;
            diffs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_back(vec![ListDiff::Reset { values: rooms }]);
            Ok(())
        })
    }

    fn poll_room_list(&self) -> Option<Vec<ListDiff<RoomSummary>>> {
        self.diffs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }

    fn open_room(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<OpenedRoom, ClientPortError>> {
        self.log_request("open_room");
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        let held = self.open_gate.enter();
        Box::pin(async move {
            if let Some(held) = held {
                held.await?;
            }
            // Reading the timeline is the call that fails for a room that does not exist or
            // when nobody is signed in.
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error("Opening the room", error))?;
            *timeline.lock().unwrap_or_else(PoisonError::into_inner) = OpenTimeline {
                room_id: Some(room_id.clone()),
                diffs: VecDeque::from([vec![ListDiff::Reset { values: items }]]),
            };
            Ok(OpenedRoom { room_id })
        })
    }

    fn paginate_back(&self, room_id: String) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            let page = client
                .paginate_back(&room_id, PAGE)
                .await
                .map_err(|error| map_error("Loading older messages", error))?;
            let mut open = timeline.lock().unwrap_or_else(PoisonError::into_inner);
            if open.room_id.as_deref() == Some(room_id.as_str()) && !page.items.is_empty() {
                let diffs = page
                    .items
                    .into_iter()
                    .rev()
                    .map(|value| ListDiff::PushFront { value })
                    .collect();
                open.diffs.push_back(diffs);
            }
            drop(open);
            Ok(page.reached_start)
        })
    }

    fn create_room(&self, room: NewRoom) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            let created = client
                .create_room(&room)
                .await
                .map_err(|error| map_error("Creating the room", error))?;
            let room_id = created.room_id.clone();
            diffs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_back(vec![ListDiff::PushBack { value: created }]);
            Ok(room_id)
        })
    }

    fn start_dm(&self, user_id: String) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            let room_id = client
                .start_dm(&user_id)
                .await
                .map_err(|error| map_error("Starting the direct message", error))?;
            report_room_list(&client, &diffs, "Starting the direct message").await?;
            Ok(room_id)
        })
    }

    fn public_rooms(
        &self,
        query: String,
        since: Option<String>,
    ) -> BoxFuture<'static, Result<RoomPage, ClientPortError>> {
        self.log_request("public_rooms");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .public_rooms(&query, since)
                .await
                .map_err(|error| map_error("Browsing public rooms", error))
        })
    }

    fn look_up_room(
        &self,
        address: String,
        _: Vec<String>,
    ) -> BoxFuture<'static, Result<FoundRoom, ClientPortError>> {
        self.log_request("look_up_room");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .look_up_room(&address)
                .await
                .map_err(|error| map_error("Looking up the room", error))
        })
    }

    fn join_room(
        &self,
        address: String,
        _: Vec<String>,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.log_request("join_room");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            let joined = client
                .join_room(&address)
                .await
                .map_err(|error| map_error("Joining the room", error))?;
            let room_id = joined.room_id.clone();
            diffs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_back(vec![ListDiff::PushBack { value: joined }]);
            Ok(room_id)
        })
    }

    fn accept_invite(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .accept_invite(&room_id)
                .await
                .map(drop)
                .map_err(|error| map_error("Accepting the invite", error))?;
            report_room_list(&client, &diffs, "Accepting the invite").await
        })
    }

    fn decline_invite(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .decline_invite(&room_id)
                .await
                .map_err(|error| map_error("Declining the invite", error))?;
            report_room_list(&client, &diffs, "Declining the invite").await
        })
    }

    fn leave_room(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("leave_room");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .leave_room(&room_id)
                .await
                .map_err(|error| map_error("Leaving the room", error))?;
            report_room_list(&client, &diffs, "Leaving the room").await
        })
    }
}
