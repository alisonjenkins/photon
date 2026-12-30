//! The room list, opening a room, and making or answering rooms.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_client::{SpaceChildEdit, SpaceChildren};
use photon_platform::BoxFuture;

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
use photon_client::UnreadThreads;
use photon_client::RoomAddresses;
use photon_client::RoomDetails;
use photon_client::RoomEdit;
use photon_client::RoomFilesPart;
use photon_client::RoomPage;
use photon_client::RoomTag;

use super::*;

/// The room list, opening a room, and making or answering rooms.
/// Part of [`ClientPort`].
pub trait RoomsPort {
    /// Open the live room list. After it succeeds, [`Self::poll_room_list`] yields diffs;
    /// the first batch is a `Reset`.
    fn start_room_list(&self) -> BoxFuture<'static, Result<(), ClientPortError>>;

    /// The next batch of room-list diffs, or `None` when nothing is waiting. Never blocks.
    fn poll_room_list(&self) -> Option<Vec<ListDiff<RoomSummary>>>;

    /// Whether rooms opened from now on have the replies in their threads among their other
    /// messages too.
    fn show_replies_in_rooms(&self, show: bool) {
        let _ = show;
    }

    /// Open `room_id` and its live timeline, replacing the room opened before. After it
    /// succeeds, [`Self::poll_timeline`] yields that room's diffs.
    fn open_room(&self, room_id: String)
    -> BoxFuture<'static, Result<OpenedRoom, ClientPortError>>;

    /// Load older history into the open room `room_id`'s timeline. The items arrive through
    /// [`Self::poll_timeline`]; this resolves `true` once the start of the room is reached.
    fn paginate_back(&self, room_id: String) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Loading older messages",
            })
        })
    }

    /// Open `room_id` around the event `event_id`, replacing the timeline opened before. After it
    /// succeeds, [`Self::poll_timeline`] yields diffs with [`TimelineUpdate::around`] set. It
    /// gets no new events; [`Self::open_room`] goes back to the live timeline.
    fn open_room_at(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<OpenedAt, ClientPortError>> {
        let _ = (room_id, event_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Going to a message",
            })
        })
    }

    /// The id of the first event of `room_id` at `unix_ms` or after it, or else the last before it.
    fn event_near(
        &self,
        room_id: String,
        unix_ms: u64,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let _ = (room_id, unix_ms);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Finding a day",
            })
        })
    }

    /// Load newer events into `room_id`'s timeline, opened with [`Self::open_room_at`]. The
    /// items arrive through [`Self::poll_timeline`]; this resolves `true` once the newest event
    /// of the room is reached.
    fn paginate_forward(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Loading newer messages",
            })
        })
    }

    /// A `matrix.to` permalink to `event_id` in `room_id`, for others to open the message in
    /// any Matrix client. The default routes through the server in the room's id, when it
    /// names one; the real client routes by the room's members, as the spec asks.
    fn event_permalink(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let via: Vec<String> = crate::links::server_of(&room_id)
            .map(str::to_owned)
            .into_iter()
            .collect();
        let link = crate::links::permalink(&room_id, &event_id, &via);
        Box::pin(async move { Ok(link) })
    }

    /// A `matrix.to` permalink to `room_id`, for others to open or join the room. The default
    /// routes as [`Self::event_permalink`]'s does; the real client uses the room's address, if
    /// it has one.
    fn room_permalink(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let via: Vec<String> = crate::links::server_of(&room_id)
            .map(str::to_owned)
            .into_iter()
            .collect();
        let link = crate::links::room_link(&room_id, &via);
        Box::pin(async move { Ok(link) })
    }

    /// Create `room` with the signed-in account and return its id. The room reaches the room
    /// list through [`Self::poll_room_list`] once the homeserver reports it.
    fn create_room(&self, room: NewRoom) -> BoxFuture<'static, Result<String, ClientPortError>> {
        drop(room);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Creating a room",
            })
        })
    }

    /// Create the space `space` with the signed-in account and return its id. It reaches the
    /// room list like a room.
    fn create_space(&self, space: NewRoom) -> BoxFuture<'static, Result<String, ClientPortError>> {
        drop(space);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Creating a space",
            })
        })
    }

    /// Open a direct message with `user_id` and return its room id: the room the account
    /// already has with them, or a new encrypted one that invites them.
    fn start_dm(&self, user_id: String) -> BoxFuture<'static, Result<String, ClientPortError>> {
        drop(user_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Starting a direct message",
            })
        })
    }

    /// Open the direct chat with all of `user_ids`, new or already there, and return its room id.
    fn start_group_dm(
        &self,
        user_ids: Vec<String>,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        drop(user_ids);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Starting a chat with several people",
            })
        })
    }

    /// The homeserver's public rooms that `query` finds, all of them when it is blank: the page
    /// `since` names, or the first.
    fn public_rooms(
        &self,
        query: String,
        since: Option<String>,
    ) -> BoxFuture<'static, Result<RoomPage, ClientPortError>> {
        drop((query, since));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Browsing public rooms",
            })
        })
    }

    /// What the space `space_id` holds, in its order.
    fn space_children(
        &self,
        space_id: String,
    ) -> BoxFuture<'static, Result<SpaceChildren, ClientPortError>> {
        drop(space_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the rooms of a space",
            })
        })
    }

    /// Make `edit` to what the space `space_id` holds.
    fn edit_space_child(
        &self,
        space_id: String,
        edit: SpaceChildEdit,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((space_id, edit));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing the rooms of a space",
            })
        })
    }

    /// The rooms directly in the space `space_id`: the page `since` names, or the first.
    fn space_rooms(
        &self,
        space_id: String,
        since: Option<String>,
    ) -> BoxFuture<'static, Result<RoomPage, ClientPortError>> {
        drop((space_id, since));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Listing a space's rooms",
            })
        })
    }

    /// Look up the room at `address`, an alias or an id, asking the servers `via` too.
    fn look_up_room(
        &self,
        address: String,
        via: Vec<String>,
    ) -> BoxFuture<'static, Result<FoundRoom, ClientPortError>> {
        drop((address, via));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Looking up a room",
            })
        })
    }

    /// Join the room at `address`, an alias or an id, through the servers `via`, and return its
    /// id. The room list reports it through [`Self::poll_room_list`].
    fn join_room(
        &self,
        address: String,
        via: Vec<String>,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        drop((address, via));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Joining a room",
            })
        })
    }

    /// Ask to be let in to the room at `address`, an alias or an id, through the servers `via`.
    /// The people who can answer see `reason`.
    fn ask_to_join(
        &self,
        address: String,
        via: Vec<String>,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((address, via, reason));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Asking to join a room",
            })
        })
    }

    /// Take back the request to join the room `room_id`.
    fn take_back_request(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Taking back the request",
            })
        })
    }

    /// Invite `user_id` to the room `room_id`, unless they are there or banned. An invite with
    /// a `message` does not bring the keys to earlier encrypted messages.
    fn invite_user(
        &self,
        room_id: String,
        user_id: String,
        message: Option<String>,
    ) -> BoxFuture<'static, Result<Invited, ClientPortError>> {
        drop((room_id, user_id, message));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Inviting someone",
            })
        })
    }

    /// `user_id`'s place in the room `room_id`, and what the account may do about them.
    fn member_powers(
        &self,
        room_id: String,
        user_id: String,
    ) -> BoxFuture<'static, Result<MemberPowers, ClientPortError>> {
        drop((room_id, user_id));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading what you may do here",
            })
        })
    }

    /// The people invited to the room `room_id` who have not answered yet.
    fn invited_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading who is invited",
            })
        })
    }

    /// The people banned from the room `room_id`.
    fn banned_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading who is banned",
            })
        })
    }

    /// The user ids of the bots that keep the room `room_id` going.
    fn room_bots(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading which members are bots",
            })
        })
    }

    /// Do `moderation` to `user_id` in the room `room_id`.
    fn moderate(
        &self,
        room_id: String,
        user_id: String,
        moderation: Moderation,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, user_id, moderation));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing their place in the room",
            })
        })
    }

    /// The groups of the room `room_id`.
    fn room_groups(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RoomGroups, ClientPortError>> {
        let _ = room_id;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the room's groups",
            })
        })
    }

    /// Put `user_id` in the group `name` of the room `room_id`, or take them out.
    fn set_in_group(
        &self,
        room_id: String,
        user_id: String,
        name: String,
        within: bool,
    ) -> BoxFuture<'static, Result<RoomGroups, ClientPortError>> {
        drop((room_id, user_id, name));
        let _ = within;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing the group",
            })
        })
    }

    /// Everyone this account timed out, in any room.
    fn timeouts(&self) -> BoxFuture<'static, Result<Vec<Timeout>, ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading who is timed out",
            })
        })
    }

    /// End the timeouts that are over at `now`, in milliseconds since the Unix epoch, and
    /// return those left.
    fn end_due_timeouts(
        &self,
        now: u64,
    ) -> BoxFuture<'static, Result<Vec<Timeout>, ClientPortError>> {
        let _ = now;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Ending a timeout",
            })
        })
    }

    /// The addresses of the room `room_id`.
    fn room_addresses(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RoomAddresses, ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the room's addresses",
            })
        })
    }

    /// Change the addresses of the room `room_id`.
    fn change_addresses(
        &self,
        room_id: String,
        edit: AddressEdit,
    ) -> BoxFuture<'static, Result<AddressChange, ClientPortError>> {
        drop((room_id, edit));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing the room's addresses",
            })
        })
    }

    /// Change the room `room_id`'s name, topic or picture.
    fn edit_room(
        &self,
        room_id: String,
        edit: RoomEdit,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, edit));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing the room",
            })
        })
    }

    /// The newest message the room `room_id` notified about since the session went live, or its
    /// newest mention when `mention` is set. `None` where the port does not keep them.
    fn notified_message(&self, room_id: &str, mention: bool) -> Option<String> {
        let _ = (room_id, mention);
        None
    }

    /// Who wrote the message a notification about `room_id` is about, and what: the newest, or
    /// the newest mention when `mention` is set. Each is given once.
    fn notified_words(&self, room_id: &str, mention: bool) -> NoticeWords {
        let _ = (room_id, mention);
        NoticeWords::NotKept
    }

    /// The next reaction by someone else to a message of this account, in a room that is not
    /// muted. `None` when nothing waits. Never blocks.
    fn poll_reacted(&self) -> Option<Reacted> {
        None
    }

    /// The threads with replies this account has not read, of those it took part in, when they
    /// changed since the last call. Never blocks.
    fn poll_unread_threads(&self) -> Option<UnreadThreads> {
        None
    }

    /// Mark the threads of `room_id` that [`Self::poll_unread_threads`] names read. With
    /// `private`, nobody else is told.
    fn mark_threads_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, private);
        Box::pin(std::future::ready(Ok(())))
    }

    /// The next room someone else removed the account from. `None` when nothing waits. Never
    /// blocks.
    fn poll_removed(&self) -> Option<Removed> {
        None
    }

    /// Make the room `room_id` notify as `choice`, or as the account's default for `None`.
    fn set_room_notify(
        &self,
        room_id: String,
        choice: Option<NotifyMode>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, choice));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing the room's notifications",
            })
        })
    }

    /// The pictures and files of the room `room_id` sent before `from`, or the newest ones.
    fn room_files(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<RoomFilesPart, ClientPortError>> {
        drop((room_id, from));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the room's files",
            })
        })
    }

    /// What was said in the room `room_id` before `from`, or its newest messages: one part.
    fn chat_history(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<ChatPart, ClientPortError>> {
        drop((room_id, from));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the chat",
            })
        })
    }

    /// The messages pinned in the room `room_id`. With `known`, wait until it is no longer
    /// those.
    fn pins(
        &self,
        room_id: String,
        known: Option<Pins>,
    ) -> BoxFuture<'static, Result<Pins, ClientPortError>> {
        drop((room_id, known));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the pinned messages",
            })
        })
    }

    /// Pin the message `event_id` of the room `room_id`, or unpin it.
    fn set_pinned(
        &self,
        room_id: String,
        event_id: String,
        pinned: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, event_id, pinned);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Pinning a message",
            })
        })
    }

    /// The account's notification rules. With `known`, wait until they are no longer that.
    fn account_notify(
        &self,
        known: Option<AccountNotify>,
    ) -> BoxFuture<'static, Result<AccountNotify, ClientPortError>> {
        drop(known);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the account's notifications",
            })
        })
    }

    /// Make `change` to the account's notification rules.
    fn change_account_notify(
        &self,
        change: NotifyChange,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(change);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing the account's notifications",
            })
        })
    }

    /// What the room `room_id` is: its name, topic, picture, encryption and size. With `known`,
    /// wait until it is no longer that.
    fn room_details(
        &self,
        room_id: String,
        known: Option<RoomDetails>,
    ) -> BoxFuture<'static, Result<RoomDetails, ClientPortError>> {
        drop((room_id, known));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the room",
            })
        })
    }

    /// Who invited the account to `room_id`, from what this device knows, never asking the
    /// server. Ports that cannot tell return none.
    fn inviter(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Option<Inviter>, ClientPortError>> {
        drop(room_id);
        Box::pin(async { Ok(None) })
    }

    /// The ids of the rooms `user_id` invited the account to and that wait for an answer, from
    /// what this device knows.
    fn invites_from(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        drop(user_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the invites",
            })
        })
    }

    /// Join the room `room_id` the account is invited to. The room list reports the new
    /// membership through [`Self::poll_room_list`].
    fn accept_invite(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Accepting an invite",
            })
        })
    }

    /// Turn down the invite to `room_id`. The room leaves the list through
    /// [`Self::poll_room_list`].
    fn decline_invite(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Declining an invite",
            })
        })
    }

    /// Mark `room_id` read to its end, whether or not it is open. Its counts and mark clear
    /// through [`Self::poll_room_list`]. A `private` receipt tells nobody else in the room.
    fn mark_room_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, private);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Marking a room read",
            })
        })
    }

    /// Mark `room_id` unread, whatever has been read in it.
    fn mark_room_unread(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Marking a room unread",
            })
        })
    }

    /// Mark `room_id` unread from its event `event_id` on. While the mark stands, opening the
    /// room yields it as [`TimelineUpdate::unread_from`].
    fn mark_unread_from(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, event_id));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Marking a room unread",
            })
        })
    }

    /// Give `room_id` the tag `tag`, in place of the one it has.
    fn set_room_tag(
        &self,
        room_id: String,
        tag: RoomTag,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, tag));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Moving a room in the list",
            })
        })
    }

    /// Archive `room_id` until something new is said in it, or bring it back.
    fn set_room_archived(
        &self,
        room_id: String,
        archived: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, archived));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Archiving a room",
            })
        })
    }

    /// Put `room_id` under the user's own heading `section`, or under none.
    fn set_own_section(
        &self,
        room_id: String,
        section: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, section));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Moving a room in the list",
            })
        })
    }

    /// Put `room_id` at `place` among the favourites, or under the heading it is under.
    fn place_room(
        &self,
        room_id: String,
        place: Place,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, place));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Moving a room in the list",
            })
        })
    }

    /// Sort the space `room_id` among the top-level ones by `order`: up to 50 characters of
    /// printable ASCII.
    fn order_space(
        &self,
        room_id: String,
        order: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, order));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Moving a space",
            })
        })
    }

    /// Leave the joined room `room_id`. It leaves the list through [`Self::poll_room_list`].
    fn leave_room(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Leaving a room",
            })
        })
    }

    /// The joined members of `room_id`, to offer when the user types `@`. Ports that cannot
    /// list them return none.
    fn room_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        let _ = room_id;
        Box::pin(async { Ok(Vec::new()) })
    }
}

impl<T: RoomsPort + ?Sized> RoomsPort for std::sync::Arc<T> {
    fn start_room_list(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).start_room_list()
    }

    fn poll_room_list(&self) -> Option<Vec<ListDiff<RoomSummary>>> {
        (**self).poll_room_list()
    }

    fn show_replies_in_rooms(&self, show: bool) {
        (**self).show_replies_in_rooms(show);
    }

    fn open_room(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<OpenedRoom, ClientPortError>> {
        (**self).open_room(room_id)
    }

    fn paginate_back(&self, room_id: String) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        (**self).paginate_back(room_id)
    }

    fn open_room_at(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<OpenedAt, ClientPortError>> {
        (**self).open_room_at(room_id, event_id)
    }

    fn event_near(
        &self,
        room_id: String,
        unix_ms: u64,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        (**self).event_near(room_id, unix_ms)
    }

    fn paginate_forward(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        (**self).paginate_forward(room_id)
    }

    fn event_permalink(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        (**self).event_permalink(room_id, event_id)
    }

    fn room_permalink(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        (**self).room_permalink(room_id)
    }

    fn create_room(&self, room: NewRoom) -> BoxFuture<'static, Result<String, ClientPortError>> {
        (**self).create_room(room)
    }

    fn create_space(&self, space: NewRoom) -> BoxFuture<'static, Result<String, ClientPortError>> {
        (**self).create_space(space)
    }

    fn start_dm(&self, user_id: String) -> BoxFuture<'static, Result<String, ClientPortError>> {
        (**self).start_dm(user_id)
    }

    fn start_group_dm(
        &self,
        user_ids: Vec<String>,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        (**self).start_group_dm(user_ids)
    }

    fn public_rooms(
        &self,
        query: String,
        since: Option<String>,
    ) -> BoxFuture<'static, Result<RoomPage, ClientPortError>> {
        (**self).public_rooms(query, since)
    }

    fn space_children(
        &self,
        space_id: String,
    ) -> BoxFuture<'static, Result<SpaceChildren, ClientPortError>> {
        (**self).space_children(space_id)
    }

    fn edit_space_child(
        &self,
        space_id: String,
        edit: SpaceChildEdit,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).edit_space_child(space_id, edit)
    }

    fn space_rooms(
        &self,
        space_id: String,
        since: Option<String>,
    ) -> BoxFuture<'static, Result<RoomPage, ClientPortError>> {
        (**self).space_rooms(space_id, since)
    }

    fn look_up_room(
        &self,
        address: String,
        via: Vec<String>,
    ) -> BoxFuture<'static, Result<FoundRoom, ClientPortError>> {
        (**self).look_up_room(address, via)
    }

    fn join_room(
        &self,
        address: String,
        via: Vec<String>,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        (**self).join_room(address, via)
    }

    fn ask_to_join(
        &self,
        address: String,
        via: Vec<String>,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).ask_to_join(address, via, reason)
    }

    fn take_back_request(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).take_back_request(room_id)
    }

    fn inviter(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Option<Inviter>, ClientPortError>> {
        (**self).inviter(room_id)
    }

    fn invites_from(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        (**self).invites_from(user_id)
    }

    fn accept_invite(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).accept_invite(room_id)
    }

    fn decline_invite(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).decline_invite(room_id)
    }

    fn mark_room_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).mark_room_read(room_id, private)
    }

    fn mark_room_unread(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).mark_room_unread(room_id)
    }

    fn mark_unread_from(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).mark_unread_from(room_id, event_id)
    }

    fn set_room_tag(
        &self,
        room_id: String,
        tag: RoomTag,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_room_tag(room_id, tag)
    }

    fn set_room_archived(
        &self,
        room_id: String,
        archived: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_room_archived(room_id, archived)
    }

    fn set_own_section(
        &self,
        room_id: String,
        section: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_own_section(room_id, section)
    }

    fn place_room(
        &self,
        room_id: String,
        place: Place,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).place_room(room_id, place)
    }

    fn order_space(
        &self,
        room_id: String,
        order: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).order_space(room_id, order)
    }

    fn leave_room(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).leave_room(room_id)
    }

    fn room_files(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<RoomFilesPart, ClientPortError>> {
        (**self).room_files(room_id, from)
    }

    fn chat_history(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<ChatPart, ClientPortError>> {
        (**self).chat_history(room_id, from)
    }

    fn pins(
        &self,
        room_id: String,
        known: Option<Pins>,
    ) -> BoxFuture<'static, Result<Pins, ClientPortError>> {
        (**self).pins(room_id, known)
    }

    fn set_pinned(
        &self,
        room_id: String,
        event_id: String,
        pinned: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_pinned(room_id, event_id, pinned)
    }

    fn room_details(
        &self,
        room_id: String,
        known: Option<RoomDetails>,
    ) -> BoxFuture<'static, Result<RoomDetails, ClientPortError>> {
        (**self).room_details(room_id, known)
    }

    fn notified_message(&self, room_id: &str, mention: bool) -> Option<String> {
        (**self).notified_message(room_id, mention)
    }

    fn notified_words(&self, room_id: &str, mention: bool) -> NoticeWords {
        (**self).notified_words(room_id, mention)
    }

    fn poll_reacted(&self) -> Option<Reacted> {
        (**self).poll_reacted()
    }

    fn poll_unread_threads(&self) -> Option<UnreadThreads> {
        (**self).poll_unread_threads()
    }

    fn mark_threads_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).mark_threads_read(room_id, private)
    }

    fn poll_removed(&self) -> Option<Removed> {
        (**self).poll_removed()
    }

    fn set_room_notify(
        &self,
        room_id: String,
        choice: Option<NotifyMode>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_room_notify(room_id, choice)
    }

    fn account_notify(
        &self,
        known: Option<AccountNotify>,
    ) -> BoxFuture<'static, Result<AccountNotify, ClientPortError>> {
        (**self).account_notify(known)
    }

    fn change_account_notify(
        &self,
        change: NotifyChange,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).change_account_notify(change)
    }

    fn room_addresses(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RoomAddresses, ClientPortError>> {
        (**self).room_addresses(room_id)
    }

    fn change_addresses(
        &self,
        room_id: String,
        edit: AddressEdit,
    ) -> BoxFuture<'static, Result<AddressChange, ClientPortError>> {
        (**self).change_addresses(room_id, edit)
    }

    fn edit_room(
        &self,
        room_id: String,
        edit: RoomEdit,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).edit_room(room_id, edit)
    }

    fn member_powers(
        &self,
        room_id: String,
        user_id: String,
    ) -> BoxFuture<'static, Result<MemberPowers, ClientPortError>> {
        (**self).member_powers(room_id, user_id)
    }

    fn banned_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        (**self).banned_members(room_id)
    }

    fn room_bots(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        (**self).room_bots(room_id)
    }

    fn invited_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        (**self).invited_members(room_id)
    }

    fn moderate(
        &self,
        room_id: String,
        user_id: String,
        moderation: Moderation,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).moderate(room_id, user_id, moderation)
    }

    fn room_groups(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RoomGroups, ClientPortError>> {
        (**self).room_groups(room_id)
    }

    fn set_in_group(
        &self,
        room_id: String,
        user_id: String,
        name: String,
        within: bool,
    ) -> BoxFuture<'static, Result<RoomGroups, ClientPortError>> {
        (**self).set_in_group(room_id, user_id, name, within)
    }

    fn timeouts(&self) -> BoxFuture<'static, Result<Vec<Timeout>, ClientPortError>> {
        (**self).timeouts()
    }

    fn end_due_timeouts(
        &self,
        now: u64,
    ) -> BoxFuture<'static, Result<Vec<Timeout>, ClientPortError>> {
        (**self).end_due_timeouts(now)
    }

    fn invite_user(
        &self,
        room_id: String,
        user_id: String,
        message: Option<String>,
    ) -> BoxFuture<'static, Result<Invited, ClientPortError>> {
        (**self).invite_user(room_id, user_id, message)
    }

    fn room_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        (**self).room_members(room_id)
    }
}
