//! The room list, opening a room, and making or answering rooms.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::{SpaceChildEdit, SpaceChildren, SpaceChildrenError};
use photon_api::account_notify::{AccountNotify, NotifyChange};
use photon_api::room_menu::Place;
use photon_api::room_notify::NotifyMode;
use photon_client::AddressChange;
use photon_client::AddressEdit;
use photon_client::AddressError;
use photon_client::FoundRoom;
use photon_client::JoinError;
use photon_client::MemberPowers;
use photon_client::GroupsError;
use photon_client::RoomGroups;
use photon_client::Timeout;
use photon_client::Moderation;
use photon_client::ModerationError;
use photon_client::RoomMember;
use photon_client::RoomPage;
use photon_client::SpaceRoomsError;
use photon_client::ask_to_join;
use photon_client::banned_members;
use photon_client::join_room;
use photon_client::look_up_room;
use photon_client::EditRoomError;
use photon_client::InviteUserError;
use photon_client::Invited;
use photon_client::ChatHistoryError;
use photon_client::ChatPart;
use photon_client::Pins;
use photon_client::PinsError;
use photon_client::RoomAddresses;
use photon_client::RoomDetails;
use photon_client::RoomDetailsError;
use photon_client::RoomEdit;
use photon_client::RoomFilesError;
use photon_client::RoomFilesPart;
use photon_client::RoomMarkError;
use photon_client::SetRoomNotifyError;
use photon_client::change_addresses;
use photon_client::edit_room;
use photon_client::invite_user;
use photon_client::chat_history;
use photon_client::Inviter;
use photon_client::invited_members;
use photon_client::inviter;
use photon_client::pins;
use photon_client::end_due_timeouts;
use photon_client::member_powers;
use photon_client::moderate;
use photon_client::room_groups;
use photon_client::set_in_group;
use photon_client::timeouts;
use photon_client::room_addresses;
use photon_client::room_bots;
use photon_client::room_details;
use photon_client::room_files;
use photon_client::account_notify;
use photon_client::change_account_notify;
use photon_client::set_room_notify;
use photon_client::set_pinned;
use photon_client::public_rooms;
use photon_client::space_rooms;
use photon_client::start_group_dm;
use photon_client::take_back_request;

use super::*;
use crate::client_port::RoomsPort;

fn dm_error(error: &StartDmError) -> ClientPortError {
    match error {
        StartDmError::InvalidUserId { user_id, .. } => ClientPortError::InvalidUserId {
            user_id: user_id.clone(),
        },
        StartDmError::OwnUserId => ClientPortError::OwnUserId,
        StartDmError::Request { .. } => ClientPortError::Failed {
            operation: "Starting the direct message",
            source: cause(error),
        },
    }
}

/// Build the live timeline of `room_id`, which may not have synced yet.
async fn open_live(
    signed_in: &SignedIn,
    room_id: &str,
    replies: photon_client::Replies,
) -> Result<TimelineHandle, ClientPortError> {
    let session_id = &signed_in.session_id;
    #[cfg(not(target_arch = "wasm32"))]
    let opened =
        TimelineHandle::open_by_id_within(signed_in, room_id, session_id, replies, ROOM_SYNC_WAIT)
            .await;
    // The browser build has no timer here to bound a wait with, so it looks once.
    #[cfg(target_arch = "wasm32")]
    let opened = TimelineHandle::open_by_id(signed_in, room_id, session_id, replies).await;
    opened.map_err(|error| map_timeline("Opening the room", room_id, &error))
}

impl RoomsPort for RealPort {
    fn start_room_list(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let sync = inner
                .live()
                .as_ref()
                .map(|live| Arc::clone(&live.sync))
                .ok_or(ClientPortError::NotSignedIn)?;
            let rooms = sync
                .room_list()
                .await
                .map_err(|source| ClientPortError::Failed {
                    operation: "Loading the room list",
                    source: cause(&source),
                })?;
            if let Some(live) = inner.live().as_mut() {
                live.rooms = Some(rooms);
            }
            Ok(())
        })
    }

    fn notified_message(&self, room_id: &str, mention: bool) -> Option<String> {
        self.inner
            .live()
            .as_ref()?
            .notified
            .message(room_id, mention)
    }

    fn notified_words(&self, room_id: &str, mention: bool) -> photon_client::NoticeWords {
        let live = self.inner.live();
        live.as_ref().map_or(photon_client::NoticeWords::NotKept, |live| {
            live.notified.take_words(room_id, mention)
        })
    }

    fn poll_reacted(&self) -> Option<photon_client::Reacted> {
        self.inner.live().as_mut()?.reacted.try_next()
    }

    fn poll_unread_threads(&self) -> Option<photon_client::UnreadThreads> {
        self.inner.live().as_ref()?.unread_threads.try_next()
    }

    fn poll_removed(&self) -> Option<photon_client::Removed> {
        self.inner.live().as_mut()?.removed.try_next()
    }

    fn poll_room_list(&self) -> Option<Vec<ListDiff<RoomSummary>>> {
        self.inner
            .live()
            .as_mut()?
            .rooms
            .as_mut()?
            .updates
            .try_next()
    }

    fn show_replies_in_rooms(&self, show: bool) {
        self.inner.replies_in_rooms.store(show, Ordering::Relaxed);
    }

    fn open_room(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<OpenedRoom, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        // Taken when the room is asked for, not when it has opened: the calls come in the
        // user's order, the openings finish in any order.
        let ticket = inner.room_opens.begin();
        // A thread belongs to the room it was opened in.
        inner.thread_opens.cancel();
        Box::pin(async move {
            let (signed_in, sync, kept) = inner
                .live()
                .as_ref()
                .map(|live| (live.signed_in.clone(), Arc::clone(&live.sync), live.kept_rooms()))
                .ok_or(ClientPortError::NotSignedIn)?;
            // These take the place of the rooms asked for before.
            let followed: Vec<&str> = std::iter::once(room_id.as_str())
                .chain(kept.iter().map(String::as_str))
                .collect();
            sync.subscribe_rooms(&followed)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Subscribing to the room",
                    source: cause(&error),
                })?;
            let replies = inner.replies_in_rooms.load(Ordering::Relaxed).into();
            let open_already = inner
                .live()
                .as_ref()
                .and_then(|live| live.timeline.as_ref())
                .filter(|open| open.room_id == room_id)
                .and_then(|open| open.handle.reopen(replies, &signed_in.missed_keys));
            let handle = match open_already {
                Some(reopened) => reopened.await,
                None => open_live(&signed_in, &room_id, replies).await?,
            };
            let sender = handle.sender();
            let typing = handle.typing();
            let identities = handle.identity_changes();
            if let Some(live) = inner.live().as_mut() {
                // Checked under the lock the install happens under. A room asked for after
                // this one owns the slot, even while it is still opening: installing this
                // handle over it would leave that room without updates and unable to send.
                if !inner.room_opens.is_latest(ticket) {
                    tracing::debug!(%room_id, "room opened after a newer one was asked for; dropped");
                    return Err(ClientPortError::Superseded);
                }
                live.timeline = Some(OpenTimeline {
                    room_id: room_id.clone(),
                    around: None,
                    handle,
                    sender,
                    typing,
                    identities,
                });
                live.thread = None;
            }
            Ok(OpenedRoom { room_id })
        })
    }

    fn event_near(
        &self,
        room_id: String,
        unix_ms: u64,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::event_near(&signed_in, &room_id, unix_ms)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Finding a day",
                    source: cause(&error),
                })
        })
    }

    fn open_room_at(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<OpenedAt, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        // The same slot as `open_room`: whichever was asked for last is the one shown.
        let ticket = inner.room_opens.begin();
        Box::pin(async move {
            let (signed_in, sync, kept) = inner
                .live()
                .as_ref()
                .map(|live| (live.signed_in.clone(), Arc::clone(&live.sync), live.kept_rooms()))
                .ok_or(ClientPortError::NotSignedIn)?;
            // These take the place of the rooms asked for before.
            let followed: Vec<&str> = std::iter::once(room_id.as_str())
                .chain(kept.iter().map(String::as_str))
                .collect();
            // Typing and read state still come by sync while an older part shows.
            sync.subscribe_rooms(&followed)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Subscribing to the room",
                    source: cause(&error),
                })?;
            let (handle, thread_root) =
                TimelineHandle::open_at(&signed_in, &room_id, &event_id, &signed_in.session_id)
                    .await
                    .map_err(|error| map_timeline("Going to a message", &room_id, &error))?;
            let sender = handle.sender();
            let typing = handle.typing();
            let identities = handle.identity_changes();
            if let Some(live) = inner.live().as_mut() {
                if !inner.room_opens.is_latest(ticket) {
                    tracing::debug!(%room_id, "message found after another room was asked for; dropped");
                    return Err(ClientPortError::Superseded);
                }
                live.timeline = Some(OpenTimeline {
                    room_id: room_id.clone(),
                    around: Some(event_id),
                    handle,
                    sender,
                    typing,
                    identities,
                });
            }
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
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let pager = inner
                .live()
                .as_ref()
                .ok_or(ClientPortError::NotSignedIn)?
                .timeline
                .as_ref()
                .filter(|open| open.room_id == room_id)
                .map(|open| open.handle.pager());
            let pager = pager.ok_or_else(|| ClientPortError::UnknownRoom {
                room_id: room_id.clone(),
            })?;
            pager
                .paginate_forward(HISTORY_PAGE)
                .await
                .map_err(|error| map_timeline("Loading newer messages", &room_id, &error))
        })
    }

    fn room_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<photon_client::RoomMember>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            room_members(&signed_in, &room_id)
                .await
                .map_err(|error| match error {
                    MembersError::UnknownRoom { .. } => ClientPortError::UnknownRoom { room_id },
                    MembersError::Load(_) => ClientPortError::Failed {
                        operation: "Reading the room's members",
                        source: cause(&error),
                    },
                })
        })
    }

    fn room_addresses(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RoomAddresses, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            room_addresses(&signed_in, &room_id)
                .await
                .map_err(|error| address_error(&error, "Reading the room's addresses", room_id))
        })
    }

    fn change_addresses(
        &self,
        room_id: String,
        edit: AddressEdit,
    ) -> BoxFuture<'static, Result<AddressChange, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            change_addresses(&signed_in, &room_id, edit)
                .await
                .map_err(|error| address_error(&error, "Changing the room's addresses", room_id))
        })
    }

    fn edit_room(
        &self,
        room_id: String,
        edit: RoomEdit,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            edit_room(&signed_in, &room_id, edit)
                .await
                .map_err(|error| match error {
                    EditRoomError::UnknownRoom { .. } => ClientPortError::UnknownRoom { room_id },
                    EditRoomError::NotAPicture
                    | EditRoomError::InvalidLevel { .. }
                    | EditRoomError::Request(_)
                    | EditRoomError::Keeping(_) => ClientPortError::Failed {
                        operation: "Changing the room",
                        source: cause(&error),
                    },
                })
        })
    }

    fn member_powers(
        &self,
        room_id: String,
        user_id: String,
    ) -> BoxFuture<'static, Result<MemberPowers, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            member_powers(&signed_in, &room_id, &user_id)
                .await
                .map_err(|error| moderation_error(&error, "Reading what you may do here", room_id))
        })
    }

    fn banned_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            banned_members(&signed_in, &room_id)
                .await
                .map_err(|error| moderation_error(&error, "Reading who is banned", room_id))
        })
    }

    fn room_bots(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            Ok(room_bots(&signed_in, &room_id).await)
        })
    }

    fn invited_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            invited_members(&signed_in, &room_id)
                .await
                .map_err(|error| moderation_error(&error, "Reading who is invited", room_id))
        })
    }

    fn room_groups(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RoomGroups, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            room_groups(&signed_in, &room_id)
                .await
                .map_err(|error| moderation_error(&error, "Reading the room's groups", room_id))
        })
    }

    fn set_in_group(
        &self,
        room_id: String,
        user_id: String,
        name: String,
        within: bool,
    ) -> BoxFuture<'static, Result<RoomGroups, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            set_in_group(&signed_in, &room_id, &user_id, &name, within)
                .await
                .map_err(|error| groups_error(error, room_id))
        })
    }

    fn moderate(
        &self,
        room_id: String,
        user_id: String,
        moderation: Moderation,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            moderate(&signed_in, &room_id, &user_id, moderation)
                .await
                .map_err(|error| moderation_error(&error, "Changing their place in the room", room_id))
        })
    }

    fn timeouts(&self) -> BoxFuture<'static, Result<Vec<Timeout>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            timeouts(&signed_in)
                .await
                .map_err(|error| moderation_error(&error, "Reading who is timed out", String::new()))
        })
    }

    fn end_due_timeouts(
        &self,
        now: u64,
    ) -> BoxFuture<'static, Result<Vec<Timeout>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            end_due_timeouts(&signed_in, now)
                .await
                .map_err(|error| moderation_error(&error, "Ending a timeout", String::new()))
        })
    }

    fn set_room_notify(
        &self,
        room_id: String,
        choice: Option<NotifyMode>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            set_room_notify(&signed_in, &room_id, choice)
                .await
                .map_err(|error| match error {
                    SetRoomNotifyError::UnknownRoom { .. } => {
                        ClientPortError::UnknownRoom { room_id }
                    }
                    SetRoomNotifyError::Request(_) => ClientPortError::Failed {
                        operation: "Changing the room's notifications",
                        source: cause(&error),
                    },
                })
        })
    }

    fn account_notify(
        &self,
        known: Option<AccountNotify>,
    ) -> BoxFuture<'static, Result<AccountNotify, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            Ok(account_notify(&signed_in, known).await)
        })
    }

    fn change_account_notify(
        &self,
        change: NotifyChange,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            change_account_notify(&signed_in, change)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Changing the account's notifications",
                    source: cause(&error),
                })
        })
    }

    fn invite_user(
        &self,
        room_id: String,
        user_id: String,
        message: Option<String>,
    ) -> BoxFuture<'static, Result<Invited, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            invite_user(&signed_in, &room_id, &user_id, message.as_deref())
                .await
                .map_err(|error| match error {
                    InviteUserError::UnknownRoom { .. } => ClientPortError::UnknownRoom { room_id },
                    InviteUserError::InvalidUserId { .. } | InviteUserError::Request(_) => {
                        ClientPortError::Failed {
                            operation: "Inviting someone",
                            source: cause(&error),
                        }
                    }
                })
        })
    }

    fn room_files(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<RoomFilesPart, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            room_files(&signed_in, &room_id, from)
                .await
                .map_err(|error| match error {
                    RoomFilesError::UnknownRoom { room_id } => {
                        ClientPortError::UnknownRoom { room_id }
                    }
                    RoomFilesError::Read { .. } => ClientPortError::Failed {
                        operation: "Reading the room's files",
                        source: cause(&error),
                    },
                })
        })
    }

    fn chat_history(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<ChatPart, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            chat_history(&signed_in, &room_id, from)
                .await
                .map_err(|error| match error {
                    ChatHistoryError::UnknownRoom { room_id } => {
                        ClientPortError::UnknownRoom { room_id }
                    }
                    ChatHistoryError::Read { .. } => ClientPortError::Failed {
                        operation: "Reading the chat",
                        source: cause(&error),
                    },
                })
        })
    }

    fn pins(
        &self,
        room_id: String,
        known: Option<Pins>,
    ) -> BoxFuture<'static, Result<Pins, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            pins(&signed_in, &room_id, known)
                .await
                .map_err(|error| pins_failed("Reading the pinned messages", room_id, &error))
        })
    }

    fn set_pinned(
        &self,
        room_id: String,
        event_id: String,
        pinned: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            set_pinned(&signed_in, &room_id, &event_id, pinned)
                .await
                .map_err(|error| pins_failed("Pinning a message", room_id, &error))
        })
    }

    fn room_details(
        &self,
        room_id: String,
        known: Option<RoomDetails>,
    ) -> BoxFuture<'static, Result<RoomDetails, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            room_details(&signed_in, &room_id, known)
                .await
                .map_err(|error| match error {
                    RoomDetailsError::UnknownRoom { .. } => {
                        ClientPortError::UnknownRoom { room_id }
                    }
                    RoomDetailsError::Closed { .. } => ClientPortError::Failed {
                        operation: "Reading the room",
                        source: cause(&error),
                    },
                })
        })
    }

    fn paginate_back(&self, room_id: String) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let pager = inner
                .live()
                .as_ref()
                .ok_or(ClientPortError::NotSignedIn)?
                .timeline
                .as_ref()
                .filter(|open| open.room_id == room_id)
                .map(|open| open.handle.pager());
            let pager = pager.ok_or_else(|| ClientPortError::UnknownRoom {
                room_id: room_id.clone(),
            })?;
            pager
                .paginate_back(HISTORY_PAGE)
                .await
                .map_err(|error| map_timeline("Loading older messages", &room_id, &error))
        })
    }

    fn event_permalink(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            event_permalink(&signed_in, &room_id, &event_id)
                .await
                .map_err(|error| map_permalink("Copying the message link", room_id, &error))
        })
    }

    fn room_permalink(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::room_permalink(&signed_in, &room_id)
                .await
                .map_err(|error| map_permalink("Copying the room's link", room_id, &error))
        })
    }

    fn create_room(&self, room: NewRoom) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            create_room(&signed_in, &room)
                .await
                .map_err(|error| not_created(error, "Creating the room"))
        })
    }

    fn create_space(&self, space: NewRoom) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::create_space(&signed_in, &space)
                .await
                .map_err(|error| not_created(error, "Creating the space"))
        })
    }

    fn start_dm(&self, user_id: String) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            start_dm(&signed_in, &user_id)
                .await
                .map_err(|error| dm_error(&error))
        })
    }

    fn start_group_dm(
        &self,
        user_ids: Vec<String>,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            start_group_dm(&signed_in, &user_ids)
                .await
                .map_err(|error| dm_error(&error))
        })
    }

    fn public_rooms(
        &self,
        query: String,
        since: Option<String>,
    ) -> BoxFuture<'static, Result<RoomPage, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            public_rooms(&signed_in, &query, since)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Browsing public rooms",
                    source: cause(&error),
                })
        })
    }

    fn space_children(
        &self,
        space_id: String,
    ) -> BoxFuture<'static, Result<SpaceChildren, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::space_children(&signed_in, &space_id)
                .await
                .map_err(|error| space_failure(error, "Reading the rooms of the space"))
        })
    }

    fn edit_space_child(
        &self,
        space_id: String,
        edit: SpaceChildEdit,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::edit_space_child(&signed_in, &space_id, &edit)
                .await
                .map_err(|error| space_failure(error, "Changing the rooms of the space"))
        })
    }

    fn space_rooms(
        &self,
        space_id: String,
        since: Option<String>,
    ) -> BoxFuture<'static, Result<RoomPage, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            space_rooms(&signed_in, &space_id, since)
                .await
                .map_err(|error| match error {
                    SpaceRoomsError::UnknownSpace { room_id } => {
                        ClientPortError::UnknownRoom { room_id }
                    }
                    SpaceRoomsError::Request(_) => ClientPortError::Failed {
                        operation: "Listing a space's rooms",
                        source: cause(&error),
                    },
                })
        })
    }

    fn look_up_room(
        &self,
        address: String,
        via: Vec<String>,
    ) -> BoxFuture<'static, Result<FoundRoom, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            look_up_room(&signed_in, &address, &via)
                .await
                .map_err(|error| map_join("Looking up the room", address, &error))
        })
    }

    fn join_room(
        &self,
        address: String,
        via: Vec<String>,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            join_room(&signed_in, &address, &via)
                .await
                .map_err(|error| map_join("Joining the room", address, &error))
        })
    }

    fn ask_to_join(
        &self,
        address: String,
        via: Vec<String>,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            ask_to_join(&signed_in, &address, &via, reason)
                .await
                .map_err(|error| map_join("Asking to join the room", address, &error))
        })
    }

    fn take_back_request(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            take_back_request(&signed_in, &room_id)
                .await
                .map_err(|error| map_join("Taking back the request", room_id, &error))
        })
    }

    fn inviter(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Option<Inviter>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            inviter(&signed_in, &room_id)
                .await
                .map_err(|error| map_invite("Reading the invite", error))
        })
    }

    fn invites_from(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            Ok(photon_client::invites_from(&signed_in, &user_id).await)
        })
    }

    fn accept_invite(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            accept_invite(&signed_in, &room_id)
                .await
                .map_err(|error| map_invite("Accepting the invite", error))
        })
    }

    fn decline_invite(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            decline_invite(&signed_in, &room_id)
                .await
                .map_err(|error| map_invite("Declining the invite", error))
        })
    }

    fn mark_threads_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let marking = inner
                .live()
                .as_ref()
                .ok_or(ClientPortError::NotSignedIn)?
                .unread_threads
                .read_all(&room_id, private);
            marking.await.map_err(|error| ClientPortError::Failed {
                operation: "Marking the room's threads read",
                source: cause(&error),
            })
        })
    }

    fn mark_room_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::mark_room_read(&signed_in, &room_id, private)
                .await
                .map_err(|error| map_mark("Marking the room read", error))
        })
    }

    fn mark_room_unread(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::mark_room_unread(&signed_in, &room_id)
                .await
                .map_err(|error| map_mark("Marking the room unread", error))
        })
    }

    fn mark_unread_from(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::mark_unread_from(&signed_in, &room_id, &event_id)
                .await
                .map_err(|error| map_mark("Marking the room unread", error))
        })
    }

    fn set_room_tag(&self, room_id: String, tag: photon_client::RoomTag) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::set_room_tag(&signed_in, &room_id, tag)
                .await
                .map_err(|error| map_mark("Moving the room in the list", error))
        })
    }

    fn set_room_archived(&self, room_id: String, archived: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::set_room_archived(&signed_in, &room_id, archived)
                .await
                .map_err(|error| map_mark("Archiving the room", error))
        })
    }

    fn set_own_section(
        &self,
        room_id: String,
        section: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::set_own_section(&signed_in, &room_id, section.as_deref())
                .await
                .map_err(|error| map_mark("Moving the room in the list", error))
        })
    }

    fn place_room(
        &self,
        room_id: String,
        place: Place,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::place_room(&signed_in, &room_id, place)
                .await
                .map_err(|error| map_mark("Moving the room in the list", error))
        })
    }

    fn order_space(
        &self,
        room_id: String,
        order: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::order_space(&signed_in, &room_id, &order)
                .await
                .map_err(|error| map_mark("Moving the space", error))
        })
    }

    fn leave_room(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            leave_room(&signed_in, &room_id)
                .await
                .map_err(|error| match error {
                    LeaveError::UnknownRoom { room_id } => ClientPortError::UnknownRoom { room_id },
                    LeaveError::Request { .. } => ClientPortError::Failed {
                        operation: "Leaving the room",
                        source: cause(&error),
                    },
                })
        })
    }
}

fn map_join(operation: &'static str, address: String, error: &JoinError) -> ClientPortError {
    match error {
        JoinError::NotFound => ClientPortError::UnknownRoom { room_id: address },
        JoinError::NotInvited => ClientPortError::NotInvited,
        JoinError::Request(_) => ClientPortError::Failed {
            operation,
            source: cause(error),
        },
    }
}

fn pins_failed(operation: &'static str, room_id: String, error: &PinsError) -> ClientPortError {
    match error {
        PinsError::UnknownRoom { .. } => ClientPortError::UnknownRoom { room_id },
        PinsError::NotAMessage { .. } | PinsError::Closed { .. } | PinsError::Change(_) => {
            ClientPortError::Failed {
                operation,
                source: cause(error),
            }
        }
    }
}

fn address_error(error: &AddressError, operation: &'static str, room_id: String) -> ClientPortError {
    match error {
        AddressError::UnknownRoom { .. } => ClientPortError::UnknownRoom { room_id },
        AddressError::BadAddress | AddressError::Request(_) => ClientPortError::Failed {
            operation,
            source: cause(error),
        },
    }
}

fn groups_error(error: GroupsError, room_id: String) -> ClientPortError {
    let operation = "Changing the group";
    match error {
        GroupsError::Room(error) => moderation_error(&error, operation, room_id),
        GroupsError::Full => ClientPortError::Failed {
            operation: "Adding to a group that is full",
            source: cause(&error),
        },
    }
}

pub(super) fn moderation_error(
    error: &ModerationError,
    operation: &'static str,
    room_id: String,
) -> ClientPortError {
    match error {
        ModerationError::UnknownRoom { .. } => ClientPortError::UnknownRoom { room_id },
        ModerationError::InvalidUserId { .. }
        | ModerationError::InvalidLevel { .. }
        | ModerationError::Request(_)
        | ModerationError::Unreadable(_) => ClientPortError::Failed {
            operation,
            source: cause(error),
        },
    }
}

fn map_mark(operation: &'static str, error: RoomMarkError) -> ClientPortError {
    match error {
        RoomMarkError::UnknownRoom { room_id } => ClientPortError::UnknownRoom { room_id },
        RoomMarkError::NoHeading | RoomMarkError::Request(_) | RoomMarkError::Open(_) => ClientPortError::Failed {
            operation,
            source: cause(&error),
        },
    }
}

fn space_failure(error: SpaceChildrenError, operation: &'static str) -> ClientPortError {
    match error {
        SpaceChildrenError::UnknownRoom { room_id } => ClientPortError::UnknownRoom { room_id },
        SpaceChildrenError::NotInSpace { .. }
        | SpaceChildrenError::InvalidOrder { .. }
        | SpaceChildrenError::Request(_) => ClientPortError::Failed {
            operation,
            source: cause(&error),
        },
    }
}

fn not_created(error: CreateRoomError, operation: &'static str) -> ClientPortError {
    match error {
        CreateRoomError::InvalidUserId { user_id, .. } => {
            ClientPortError::InvalidUserId { user_id }
        }
        CreateRoomError::Request { .. } => ClientPortError::Failed {
            operation,
            source: cause(&error),
        },
    }
}

fn map_permalink(
    operation: &'static str,
    room_id: String,
    error: &PermalinkError,
) -> ClientPortError {
    match error {
        PermalinkError::InvalidId { .. } | PermalinkError::UnknownRoom { .. } => {
            ClientPortError::UnknownRoom { room_id }
        }
        PermalinkError::Routing(_) => ClientPortError::Failed {
            operation,
            source: cause(error),
        },
    }
}
