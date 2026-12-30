//! The room list, opening a room, and making or answering rooms.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::{SpaceChildEdit, SpaceChildren};
use super::*;
use photon_client::Reacted;
use photon_client::Removed;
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
use photon_client::RoomGroups;
use photon_client::Timeout;
use photon_client::Moderation;
use photon_client::NewRoom;
use photon_client::RoomAddresses;
use photon_client::RoomDetails;
use photon_client::RoomEdit;
use photon_client::RoomFilesPart;
use photon_client::RoomMember;
use photon_client::RoomPage;
use photon_client::UnreadThreads;
use photon_core::client_port::{OpenedAt, ProfilesPort, RoomsPort};

impl RoomsPort for WebClientPort {
    fn start_room_list(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Loading the room list", |port| port.start_room_list())
    }

    fn poll_room_list(&self) -> Option<Vec<ListDiff<RoomSummary>>> {
        self.next(|inbox| &inbox.rooms)
    }

    fn poll_unread_threads(&self) -> Option<UnreadThreads> {
        self.next(|inbox| &inbox.unread_threads)
    }

    fn mark_threads_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Marking the room's threads read", move |port| {
            port.mark_threads_read(room_id, private)
        })
    }

    fn room_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        self.forward("Reading the room's members", move |port| {
            port.room_members(room_id)
        })
    }

    fn room_addresses(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RoomAddresses, ClientPortError>> {
        self.forward("Reading the room's addresses", move |port| {
            port.room_addresses(room_id)
        })
    }

    fn change_addresses(
        &self,
        room_id: String,
        edit: AddressEdit,
    ) -> BoxFuture<'static, Result<AddressChange, ClientPortError>> {
        self.forward("Changing the room's addresses", move |port| {
            port.change_addresses(room_id, edit)
        })
    }

    fn edit_room(
        &self,
        room_id: String,
        edit: RoomEdit,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Changing the room", move |port| port.edit_room(room_id, edit))
    }

    fn member_powers(
        &self,
        room_id: String,
        user_id: String,
    ) -> BoxFuture<'static, Result<MemberPowers, ClientPortError>> {
        self.forward("Reading what you may do here", move |port| {
            port.member_powers(room_id, user_id)
        })
    }

    fn banned_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        self.forward("Reading who is banned", move |port| {
            port.banned_members(room_id)
        })
    }

    fn room_bots(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        self.forward("Reading which members are bots", move |port| {
            port.room_bots(room_id)
        })
    }

    fn invited_members(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<RoomMember>, ClientPortError>> {
        self.forward("Reading who is invited", move |port| {
            port.invited_members(room_id)
        })
    }

    fn timeouts(&self) -> BoxFuture<'static, Result<Vec<Timeout>, ClientPortError>> {
        self.forward("Reading who is timed out", move |port| port.timeouts())
    }

    fn end_due_timeouts(
        &self,
        now: u64,
    ) -> BoxFuture<'static, Result<Vec<Timeout>, ClientPortError>> {
        self.forward("Ending a timeout", move |port| port.end_due_timeouts(now))
    }

    fn room_groups(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<RoomGroups, ClientPortError>> {
        self.forward("Reading the room's groups", move |port| port.room_groups(room_id))
    }

    fn set_in_group(
        &self,
        room_id: String,
        user_id: String,
        name: String,
        within: bool,
    ) -> BoxFuture<'static, Result<RoomGroups, ClientPortError>> {
        self.forward("Changing the group", move |port| {
            port.set_in_group(room_id, user_id, name, within)
        })
    }

    fn moderate(
        &self,
        room_id: String,
        user_id: String,
        moderation: Moderation,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Changing their place in the room", move |port| {
            port.moderate(room_id, user_id, moderation)
        })
    }

    fn set_room_notify(
        &self,
        room_id: String,
        choice: Option<NotifyMode>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Changing the room's notifications", move |port| {
            port.set_room_notify(room_id, choice)
        })
    }

    fn account_notify(
        &self,
        known: Option<AccountNotify>,
    ) -> BoxFuture<'static, Result<AccountNotify, ClientPortError>> {
        self.forward("Reading the account's notifications", move |port| {
            port.account_notify(known)
        })
    }

    fn change_account_notify(
        &self,
        change: NotifyChange,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Changing the account's notifications", move |port| {
            port.change_account_notify(change)
        })
    }

    fn invite_user(
        &self,
        room_id: String,
        user_id: String,
        message: Option<String>,
    ) -> BoxFuture<'static, Result<Invited, ClientPortError>> {
        self.forward("Inviting someone", move |port| {
            port.invite_user(room_id, user_id, message)
        })
    }

    fn room_files(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<RoomFilesPart, ClientPortError>> {
        self.forward("Reading the room's files", move |port| {
            port.room_files(room_id, from)
        })
    }

    fn chat_history(
        &self,
        room_id: String,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<ChatPart, ClientPortError>> {
        self.forward("Reading the chat", move |port| {
            port.chat_history(room_id, from)
        })
    }

    fn pins(
        &self,
        room_id: String,
        known: Option<Pins>,
    ) -> BoxFuture<'static, Result<Pins, ClientPortError>> {
        self.forward("Reading the pinned messages", move |port| {
            port.pins(room_id, known)
        })
    }

    fn set_pinned(
        &self,
        room_id: String,
        event_id: String,
        pinned: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Pinning a message", move |port| {
            port.set_pinned(room_id, event_id, pinned)
        })
    }

    fn room_details(
        &self,
        room_id: String,
        known: Option<RoomDetails>,
    ) -> BoxFuture<'static, Result<RoomDetails, ClientPortError>> {
        self.forward("Reading the room", move |port| {
            port.room_details(room_id, known)
        })
    }

    fn show_replies_in_rooms(&self, show: bool) {
        let _posted = self
            .actor
            .post(move |port| async move { port.show_replies_in_rooms(show) });
    }

    fn open_room(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<OpenedRoom, ClientPortError>> {
        self.forward("Opening the room", move |port| port.open_room(room_id))
    }

    fn paginate_back(&self, room_id: String) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        self.forward("Loading older messages", move |port| {
            port.paginate_back(room_id)
        })
    }

    fn event_near(
        &self,
        room_id: String,
        unix_ms: u64,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.forward("Finding a day", move |port| {
            port.event_near(room_id, unix_ms)
        })
    }

    fn open_room_at(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<OpenedAt, ClientPortError>> {
        self.forward("Going to a message", move |port| {
            port.open_room_at(room_id, event_id)
        })
    }

    fn paginate_forward(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        self.forward("Loading newer messages", move |port| {
            port.paginate_forward(room_id)
        })
    }

    fn create_room(&self, room: NewRoom) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.forward("Creating the room", move |port| port.create_room(room))
    }

    fn create_space(&self, space: NewRoom) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.forward("Creating the space", move |port| port.create_space(space))
    }

    fn start_dm(&self, user_id: String) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.forward("Starting the direct message", move |port| {
            port.start_dm(user_id)
        })
    }

    fn start_group_dm(
        &self,
        user_ids: Vec<String>,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.forward("Starting the direct message", move |port| {
            port.start_group_dm(user_ids)
        })
    }

    fn event_permalink(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.forward("Copying the message link", move |port| {
            port.event_permalink(room_id, event_id)
        })
    }

    fn room_permalink(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.forward("Copying the room's link", move |port| {
            port.room_permalink(room_id)
        })
    }

    fn public_rooms(
        &self,
        query: String,
        since: Option<String>,
    ) -> BoxFuture<'static, Result<RoomPage, ClientPortError>> {
        self.forward("Browsing public rooms", move |port| {
            port.public_rooms(query, since)
        })
    }

    fn space_children(
        &self,
        space_id: String,
    ) -> BoxFuture<'static, Result<SpaceChildren, ClientPortError>> {
        self.forward("Reading the rooms of the space", move |port| {
            port.space_children(space_id)
        })
    }

    fn edit_space_child(
        &self,
        space_id: String,
        edit: SpaceChildEdit,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Changing the rooms of the space", move |port| {
            port.edit_space_child(space_id, edit)
        })
    }

    fn space_rooms(
        &self,
        space_id: String,
        since: Option<String>,
    ) -> BoxFuture<'static, Result<RoomPage, ClientPortError>> {
        self.forward("Listing a space's rooms", move |port| {
            port.space_rooms(space_id, since)
        })
    }

    fn look_up_room(
        &self,
        address: String,
        via: Vec<String>,
    ) -> BoxFuture<'static, Result<FoundRoom, ClientPortError>> {
        self.forward("Looking up the room", move |port| {
            port.look_up_room(address, via)
        })
    }

    fn join_room(
        &self,
        address: String,
        via: Vec<String>,
    ) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.forward("Joining the room", move |port| port.join_room(address, via))
    }

    fn ask_to_join(
        &self,
        address: String,
        via: Vec<String>,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Asking to join the room", move |port| {
            port.ask_to_join(address, via, reason)
        })
    }

    fn take_back_request(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Taking back the request", move |port| {
            port.take_back_request(room_id)
        })
    }

    fn inviter(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Option<Inviter>, ClientPortError>> {
        self.forward("Reading the invite", move |port| port.inviter(room_id))
    }

    fn invites_from(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        self.forward("Reading the invites", move |port| {
            port.invites_from(user_id)
        })
    }

    fn accept_invite(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Accepting the invite", move |port| {
            port.accept_invite(room_id)
        })
    }

    fn decline_invite(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Declining the invite", move |port| {
            port.decline_invite(room_id)
        })
    }

    fn mark_room_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Marking the room read", move |port| {
            port.mark_room_read(room_id, private)
        })
    }

    fn mark_room_unread(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Marking the room unread", move |port| {
            port.mark_room_unread(room_id)
        })
    }

    fn mark_unread_from(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Marking the room unread", move |port| {
            port.mark_unread_from(room_id, event_id)
        })
    }

    fn set_room_tag(
        &self,
        room_id: String,
        tag: photon_client::RoomTag,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Moving the room in the list", move |port| {
            port.set_room_tag(room_id, tag)
        })
    }

    fn set_room_archived(
        &self,
        room_id: String,
        archived: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Archiving the room", move |port| {
            port.set_room_archived(room_id, archived)
        })
    }

    fn set_own_section(
        &self,
        room_id: String,
        section: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Moving the room in the list", move |port| {
            port.set_own_section(room_id, section)
        })
    }

    fn place_room(
        &self,
        room_id: String,
        place: Place,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Moving the room in the list", move |port| {
            port.place_room(room_id, place)
        })
    }

    fn order_space(
        &self,
        room_id: String,
        order: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Moving the space", move |port| {
            port.order_space(room_id, order)
        })
    }

    fn leave_room(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Leaving the room", move |port| port.leave_room(room_id))
    }

    fn notified_message(&self, room_id: &str, mention: bool) -> Option<String> {
        self.here()?.notified_message(room_id, mention)
    }

    fn notified_words(&self, room_id: &str, mention: bool) -> photon_client::NoticeWords {
        self.here().map_or(photon_client::NoticeWords::NotKept, |port| {
            port.notified_words(room_id, mention)
        })
    }

    fn poll_reacted(&self) -> Option<Reacted> {
        self.here()?.poll_reacted()
    }

    fn poll_removed(&self) -> Option<Removed> {
        self.here()?.poll_removed()
    }
}

// Profiles ride in this slice, not a file of their own: scripts/core-imports.allow only
// shrinks, and a new web_client file would have to join it.
impl ProfilesPort for WebClientPort {
    fn fetch_profile(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<serde_json::Map<String, serde_json::Value>, ClientPortError>>
    {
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

    fn save_profile_field(
        &self,
        key: &'static str,
        value: Option<serde_json::Value>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Saving your profile", move |port| {
            port.save_profile_field(key, value)
        })
    }

    fn set_own_picture(
        &self,
        picture: Option<Vec<u8>>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Changing your picture", move |port| {
            port.set_own_picture(picture)
        })
    }

    fn set_presence(
        &self,
        presence: photon_client::OwnPresence,
    ) -> BoxFuture<'static, Result<photon_client::OwnPresence, ClientPortError>> {
        self.forward("Setting your presence", move |port| {
            port.set_presence(presence)
        })
    }

    fn fetch_presence(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<photon_client::SeenPresence, ClientPortError>> {
        self.forward("Reading a presence", move |port| {
            port.fetch_presence(user_id)
        })
    }

    fn find_people(
        &self,
        term: String,
        limit: u32,
    ) -> BoxFuture<'static, Result<Vec<photon_client::FoundUser>, ClientPortError>> {
        self.forward("Finding people", move |port| port.find_people(term, limit))
    }

    fn known_people(
        &self,
        fetch: bool,
    ) -> BoxFuture<'static, Result<Vec<photon_client::FoundUser>, ClientPortError>> {
        self.forward("Reading who you know", move |port| port.known_people(fetch))
    }

    fn friends(&self) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        self.forward("Reading your friends", move |port| port.friends())
    }

    fn set_friend(
        &self,
        user_id: String,
        friend: bool,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        self.forward("Changing your friends", move |port| {
            port.set_friend(user_id, friend)
        })
    }

    fn ignored_people(&self) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        self.forward("Reading who you ignore", move |port| port.ignored_people())
    }

    fn set_ignored(
        &self,
        user_id: String,
        ignored: bool,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        self.forward("Changing who you ignore", move |port| {
            port.set_ignored(user_id, ignored)
        })
    }

    fn invites_blocked(&self) -> BoxFuture<'static, Result<Option<bool>, ClientPortError>> {
        self.forward("Reading who may invite you", move |port| {
            port.invites_blocked()
        })
    }

    fn block_invites(&self, block: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Changing who may invite you", move |port| {
            port.block_invites(block)
        })
    }

    fn show_media(
        &self,
        ask: bool,
    ) -> BoxFuture<'static, Result<photon_client::ShowMedia, ClientPortError>> {
        self.forward("Reading which pictures show", move |port| {
            port.show_media(ask)
        })
    }

    fn set_show_media(
        &self,
        choice: photon_client::ShowMedia,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Changing which pictures show", move |port| {
            port.set_show_media(choice)
        })
    }

    fn room_name_of(
        &self,
        room_id: String,
        user_id: String,
    ) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        self.on_page("Reading a name", |port| port.room_name_of(room_id, user_id))
    }
}
