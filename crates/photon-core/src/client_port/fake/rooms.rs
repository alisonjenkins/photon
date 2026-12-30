//! The room list, opening a room, and making or answering rooms.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::{SpaceChildEdit, SpaceChildren};
use photon_api::account_notify::{AccountNotify, NotifyChange};
use photon_api::room_menu::Place;
use photon_api::room_notify::NotifyMode;
use photon_client::AddressChange;
use photon_client::AddressEdit;
use photon_client::FoundRoom;
use photon_client::Invited;
use photon_client::Inviter;
use photon_client::ChatPart;
use photon_client::Pins;
use photon_client::MemberPowers;
use photon_client::NoticeWords;
use photon_client::RoomGroups;
use photon_client::Timeout;
use photon_client::Moderation;
use photon_client::Reacted;
use photon_client::Removed;
use photon_client::RoomAddresses;
use photon_client::RoomDetails;
use photon_client::RoomEdit;
use photon_client::RoomFilesPart;
use photon_client::RoomPage;
use photon_client::RoomTag;

use super::*;
use crate::client_port::RoomsPort;

impl FakePort {
    /// Have the next notification of `room_id` say `words`, or its next one of a mention.
    pub fn set_notified_words(&self, room_id: &str, mention: bool, words: NoticeWords) {
        self.notified_words
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((room_id.to_owned(), mention), words);
    }

    /// Deliver `reacted` with the next poll, as sync does when someone reacts.
    pub fn deliver_reacted(&self, reacted: Reacted) {
        self.reacted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(reacted);
    }

    /// Deliver `removed` with the next poll, as sync does when someone removes the account.
    pub fn deliver_removed(&self, removed: Removed) {
        self.removed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(removed);
    }
}

impl FakePort {
    /// Reveal the next older items in `timeline`, which shows `room_id`.
    pub(super) fn page_back(
        &self,
        timeline: &Arc<Mutex<OpenTimeline>>,
        room_id: String,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        let client = self.client.clone();
        let timeline = Arc::clone(timeline);
        Box::pin(async move {
            let windowed = window_items(&client, &timeline, &room_id)
                .await
                .map_err(|error| map_error("Loading older messages", error))?;
            if let Some(items) = windowed {
                let mut open = timeline.lock().unwrap_or_else(PoisonError::into_inner);
                let start = open.window.start.saturating_sub(usize::from(PAGE));
                let page = items.get(start..open.window.start).unwrap_or_default();
                if !page.is_empty() {
                    let diffs = page
                        .iter()
                        .rev()
                        .map(|value| ListDiff::PushFront {
                            value: value.clone(),
                        })
                        .collect();
                    open.diffs.push_back(diffs);
                }
                open.window.start = start;
                drop(open);
                return Ok(start == 0);
            }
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
}

impl RoomsPort for FakePort {
    fn poll_removed(&self) -> Option<Removed> {
        self.removed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }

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

    fn room_addresses(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RoomAddresses, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .room_addresses(&room_id)
                .await
                .map_err(|error| map_error("Reading the room's addresses", error))
        })
    }

    fn change_addresses(
        &self,
        room_id: String,
        edit: AddressEdit,
    ) -> BoxFuture<'static, Result<AddressChange, ClientPortError>> {
        self.log_request("change_addresses");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .change_addresses(&room_id, edit)
                .await
                .map_err(|error| map_error("Changing the room's addresses", error))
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

    fn member_powers(
        &self,
        room_id: String,
        user_id: String,
    ) -> BoxFuture<'static, Result<MemberPowers, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .member_powers(&room_id, &user_id)
                .await
                .map_err(|error| map_error("Reading what you may do here", error))
        })
    }

    fn banned_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .banned(&room_id)
                .await
                .map_err(|error| map_error("Reading who is banned", error))
        })
    }

    fn room_bots(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let bots = self.client.bots(&room_id);
        Box::pin(async move { Ok(bots) })
    }

    fn invited_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .invited_members(&room_id)
                .await
                .map_err(|error| map_error("Reading who is invited", error))
        })
    }

    fn timeouts(&self) -> BoxFuture<'static, Result<Vec<Timeout>, ClientPortError>> {
        self.log_request("timeouts");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .timeouts()
                .await
                .map_err(|error| map_error("Reading who is timed out", error))
        })
    }

    fn end_due_timeouts(
        &self,
        now: u64,
    ) -> BoxFuture<'static, Result<Vec<Timeout>, ClientPortError>> {
        self.log_request("end_due_timeouts");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .end_due_timeouts(now)
                .await
                .map_err(|error| map_error("Ending a timeout", error))
        })
    }

    fn room_groups(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RoomGroups, ClientPortError>> {
        self.log_request("room_groups");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .room_groups(&room_id)
                .await
                .map_err(|error| map_error("Reading the room's groups", error))
        })
    }

    fn set_in_group(
        &self,
        room_id: String,
        user_id: String,
        name: String,
        within: bool,
    ) -> BoxFuture<'static, Result<RoomGroups, ClientPortError>> {
        self.log_request("set_in_group");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_in_group(&room_id, &user_id, &name, within)
                .await
                .map_err(|error| map_error("Changing the group", error))
        })
    }

    fn moderate(
        &self,
        room_id: String,
        user_id: String,
        moderation: Moderation,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("moderate");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .moderate(&room_id, &user_id, moderation)
                .await
                .map_err(|error| map_error("Changing their place in the room", error))
        })
    }

    fn set_room_notify(
        &self,
        room_id: String,
        choice: Option<NotifyMode>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("set_room_notify");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_room_notify(&room_id, choice)
                .await
                .map_err(|error| map_error("Changing the room's notifications", error))
        })
    }

    fn account_notify(
        &self,
        known: Option<AccountNotify>,
    ) -> BoxFuture<'static, Result<AccountNotify, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            let rules = client.account_notify();
            if known.as_ref() == Some(&rules) {
                return Err(ClientPortError::Unsupported {
                    operation: "Waiting for the account's notifications to change",
                });
            }
            Ok(rules)
        })
    }

    fn change_account_notify(
        &self,
        change: NotifyChange,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("change_account_notify");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .change_account_notify(change)
                .await
                .map_err(|error| map_error("Changing the account's notifications", error))
        })
    }

    fn invite_user(
        &self,
        room_id: String,
        user_id: String,
        message: Option<String>,
    ) -> BoxFuture<'static, Result<Invited, ClientPortError>> {
        self.log_request("invite_user");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .invite_user(&room_id, &user_id, message.as_deref())
                .await
                .map_err(|error| map_error("Inviting someone", error))
        })
    }

    fn room_files(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<RoomFilesPart, ClientPortError>> {
        self.log_request("room_files");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .room_files(&room_id, from)
                .await
                .map_err(|error| map_error("Reading the room's files", error))
        })
    }

    fn chat_history(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<ChatPart, ClientPortError>> {
        self.log_request("chat_history");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .chat_history(&room_id, from)
                .await
                .map_err(|error| map_error("Reading the chat", error))
        })
    }

    /// Waits for nothing, like [`Self::room_details`].
    fn pins(
        &self,
        room_id: String,
        known: Option<Pins>,
    ) -> BoxFuture<'static, Result<Pins, ClientPortError>> {
        const OPERATION: &str = "Reading the pinned messages";
        let client = self.client.clone();
        Box::pin(async move {
            let pins = client
                .pins(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            if known.as_ref() == Some(&pins) {
                return Err(ClientPortError::Unsupported {
                    operation: OPERATION,
                });
            }
            Ok(pins)
        })
    }

    fn set_pinned(
        &self,
        room_id: String,
        event_id: String,
        pinned: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("set_pinned");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_pinned(&room_id, &event_id, pinned)
                .await
                .map_err(|error| map_error("Pinning a message", error))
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

    fn show_replies_in_rooms(&self, show: bool) {
        self.replies.store(show, std::sync::atomic::Ordering::Relaxed);
    }

    fn open_room(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<OpenedRoom, ClientPortError>> {
        self.log_request("open_room");
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        let held = self.open_gate.enter();
        let replies = self.replies.load(std::sync::atomic::Ordering::Relaxed).into();
        Box::pin(async move {
            if let Some(held) = held {
                held.await?;
            }
            // Reading the timeline is the call that fails for a room that does not exist or
            // when nobody is signed in.
            let items = client
                .open_timeline_with(&room_id, replies)
                .await
                .map_err(|error| map_error("Opening the room", error))?;
            *timeline.lock().unwrap_or_else(PoisonError::into_inner) = OpenTimeline {
                room_id: Some(room_id.clone()),
                unread_from: client.unread_from(&room_id),
                diffs: VecDeque::from([vec![ListDiff::Reset { values: items }]]),
                ..OpenTimeline::default()
            };
            Ok(OpenedRoom { room_id })
        })
    }

    fn notified_message(&self, room_id: &str, mention: bool) -> Option<String> {
        self.client.notified_message(room_id, mention)
    }

    fn notified_words(&self, room_id: &str, mention: bool) -> NoticeWords {
        let mut kept = self.notified_words.lock().unwrap_or_else(PoisonError::into_inner);
        kept.get_mut(&(room_id.to_owned(), mention))
            .map_or(NoticeWords::NotKept, |words| {
                std::mem::replace(words, NoticeWords::NotYet)
            })
    }

    fn poll_unread_threads(&self) -> Option<photon_client::UnreadThreads> {
        let mut unread = self.unread_threads.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut unread.1).then(|| unread.0.clone())
    }

    fn poll_reacted(&self) -> Option<Reacted> {
        self.reacted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }

    fn event_near(
        &self,
        room_id: String,
        unix_ms: u64,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.log_request("event_near");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .event_near(&room_id, unix_ms)
                .await
                .map_err(|error| map_error("Finding a day", error))
        })
    }

    fn open_room_at(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<OpenedAt, ClientPortError>> {
        self.log_request("open_room_at");
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        let held = self.open_gate.enter();
        Box::pin(async move {
            if let Some(held) = held {
                held.await?;
            }
            let (items, thread_root) = client
                .event_context(&room_id, &event_id)
                .await
                .map_err(|error| map_error("Going to a message", error))?;
            let target = thread_root.as_deref().unwrap_or(&event_id);
            let at = items
                .iter()
                .position(|item| {
                    matches!(&item.body, ItemBody::Event(event)
                        if matches!(&event.event_ref, EventRef::Remote { event_id } if event_id == target))
                })
                .unwrap_or_default();
            let page = usize::from(PAGE);
            let window =
                at.saturating_sub(page)..at.saturating_add(page).saturating_add(1).min(items.len());
            let values = items.get(window.clone()).unwrap_or_default().to_vec();
            *timeline.lock().unwrap_or_else(PoisonError::into_inner) = OpenTimeline {
                room_id: Some(room_id.clone()),
                around: Some(event_id),
                unread_from: None,
                window,
                diffs: VecDeque::from([vec![ListDiff::Reset { values }]]),
            };
            Ok(OpenedAt {
                room_id,
                thread_root,
            })
        })
    }

    fn paginate_forward(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        self.log_request("paginate_forward");
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            const OPERATION: &str = "Loading newer messages";
            let failed = |error| map_error(OPERATION, error);
            client.paginate_forward().await.map_err(failed)?;
            let Some(items) = window_items(&client, &timeline, &room_id).await.map_err(failed)?
            else {
                return Ok(true);
            };
            let mut open = timeline.lock().unwrap_or_else(PoisonError::into_inner);
            let end = open
                .window
                .end
                .saturating_add(usize::from(PAGE))
                .min(items.len());
            let page = items.get(open.window.end..end).unwrap_or_default();
            if !page.is_empty() {
                let diffs = page
                    .iter()
                    .map(|value| ListDiff::PushBack {
                        value: value.clone(),
                    })
                    .collect();
                open.diffs.push_back(diffs);
            }
            open.window.end = end;
            drop(open);
            Ok(end == items.len())
        })
    }

    fn paginate_back(&self, room_id: String) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        self.page_back(&self.timeline, room_id)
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

    fn create_space(&self, space: NewRoom) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.log_request("create_space");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            let created = client
                .create_space(&space)
                .await
                .map_err(|error| map_error("Creating the space", error))?;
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

    fn start_group_dm(
        &self,
        user_ids: Vec<String>,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            let room_id = client
                .start_group_dm(&user_ids)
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

    fn space_children(
        &self,
        space_id: String,
    ) -> BoxFuture<'static, Result<SpaceChildren, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .space_children(&space_id)
                .await
                .map_err(|error| map_error("Reading the rooms of the space", error))
        })
    }

    fn edit_space_child(
        &self,
        space_id: String,
        edit: SpaceChildEdit,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("edit_space_child");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .edit_space_child(&space_id, &edit)
                .await
                .map_err(|error| map_error("Changing the rooms of the space", error))
        })
    }

    fn space_rooms(
        &self,
        space_id: String,
        since: Option<String>,
    ) -> BoxFuture<'static, Result<RoomPage, ClientPortError>> {
        self.log_request("space_rooms");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .space_rooms(&space_id, since)
                .await
                .map_err(|error| map_error("Listing a space's rooms", error))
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

    fn ask_to_join(
        &self,
        address: String,
        _: Vec<String>,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("ask_to_join");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .ask_to_join(&address, reason)
                .await
                .map_err(|error| map_error("Asking to join the room", error))
        })
    }

    fn take_back_request(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("take_back_request");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .take_back_request(&room_id)
                .await
                .map_err(|error| map_error("Taking back the request", error))
        })
    }

    fn inviter(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Option<Inviter>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .inviter(&room_id)
                .await
                .map_err(|error| map_error("Reading the invite", error))
        })
    }

    fn invites_from(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let from = self.client.invites_from(&user_id);
        Box::pin(async move { Ok(from) })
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

    fn mark_threads_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request(if private {
            "mark_threads_read privately"
        } else {
            "mark_threads_read"
        });
        self.edit_unread_threads(|threads| threads.remove(&room_id).is_some());
        Box::pin(std::future::ready(Ok(())))
    }

    fn mark_room_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Marking the room read";
        self.log_request("mark_room_read");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .mark_read(&room_id, private)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            report_room_list(&client, &diffs, OPERATION).await
        })
    }

    fn room_permalink(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.log_request("room_permalink");
        let via: Vec<String> = crate::links::server_of(&room_id)
            .map(str::to_owned)
            .into_iter()
            .collect();
        let link = crate::links::room_link(&room_id, &via);
        Box::pin(async move { Ok(link) })
    }

    fn mark_room_unread(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Marking the room unread";
        self.log_request("mark_room_unread");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .mark_unread(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            report_room_list(&client, &diffs, OPERATION).await
        })
    }

    fn mark_unread_from(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Marking the room unread";
        self.log_request("mark_unread_from");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .mark_unread_from(&room_id, &event_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            report_room_list(&client, &diffs, OPERATION).await
        })
    }

    fn set_room_tag(&self, room_id: String, tag: RoomTag) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Moving the room in the list";
        self.log_request("set_room_tag");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .set_room_tag(&room_id, tag)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            report_room_list(&client, &diffs, OPERATION).await
        })
    }

    fn set_room_archived(&self, room_id: String, archived: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Archiving the room";
        self.log_request("set_room_archived");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .set_room_archived(&room_id, archived)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            report_room_list(&client, &diffs, OPERATION).await
        })
    }

    fn set_own_section(
        &self,
        room_id: String,
        section: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Moving the room in the list";
        self.log_request("set_own_section");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .set_own_section(&room_id, section)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            report_room_list(&client, &diffs, OPERATION).await
        })
    }

    fn place_room(
        &self,
        room_id: String,
        place: Place,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Moving the room in the list";
        self.log_request("place_room");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .place_room(&room_id, place)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            report_room_list(&client, &diffs, OPERATION).await
        })
    }

    fn order_space(
        &self,
        room_id: String,
        order: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Moving the space";
        self.log_request("order_space");
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .order_space(&room_id, order)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            report_room_list(&client, &diffs, OPERATION).await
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

/// All the items of `room_id`, when its open timeline is a window on them; `None` while it is
/// the live one, or another room's.
async fn window_items(
    client: &FakeClient,
    timeline: &Mutex<OpenTimeline>,
    room_id: &str,
) -> Result<Option<Vec<TimelineItem>>, FakeError> {
    let around = {
        let open = timeline.lock().unwrap_or_else(PoisonError::into_inner);
        open.around
            .clone()
            .filter(|_| open.room_id.as_deref() == Some(room_id))
    };
    match around {
        Some(event_id) => client
            .event_context(room_id, &event_id)
            .await
            .map(|(items, _)| Some(items)),
        None => Ok(None),
    }
}
