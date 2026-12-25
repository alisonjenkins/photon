//! Every call the core offers a GUI says which [`UserAction`] it serves, or why no user asks
//! for it.
//!
//! This is the first link in the chain that makes the compiler the list of what is left to
//! build: a new method on an `*Api` trait fails here until it names its action, a new action
//! does not build until each GUI says where its user reaches it (`Frontend::way_in`), and the
//! desktop client may not decline one (`photon-iced/src/frontend.rs`).
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a test that cannot read its input should stop"
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use photon_api::actions::UserAction::{self, *};
use syn::{Item, TraitItem};

/// Who calls a method of the core.
enum By {
    /// The user, by one of these actions.
    User(&'static [UserAction]),
    /// The GUI itself, with no user asking; the string says when.
    Gui(&'static str),
}
use By::{Gui, User};

const SHOWN: &str = "read to draw an area; the area's View trait makes the GUI show it";
const CLOSES: &str = "puts away what another action opened";
const LOOP: &str = "called as the app wakes";
const START: &str = "called once as the app starts";
const PARSES: &str = "turns text into an id or a decision; asks for nothing";

/// Every method, by trait. Sorted, so lanes adding calls do not collide.
const METHODS: &[(&str, &str, By)] = &[
    ("AccountNotifyApi", "mute_person", User(&[MutePerson])),
    ("AccountNotifyApi", "muted_people", Gui(SHOWN)),
    ("AccountNotifyApi", "poll_account_notify", Gui(LOOP)),
    ("AccountsApi", "accounts", Gui(SHOWN)),
    ("AccountsApi", "choose_account", User(&[SwitchAccount])),
    ("AccountsApi", "close_accounts", Gui(CLOSES)),
    ("AccountsApi", "leave_account", User(&[AddAccount, SwitchAccount])),
    ("AccountsApi", "open_accounts", User(&[AddAccount, SwitchAccount])),
    ("AccountsApi", "poll_other_accounts", Gui(LOOP)),
    ("AccountsApi", "read_accounts", Gui(LOOP)),
    ("AddressesApi", "change_addresses", User(&[ChangeAddresses])),
    ("AddressesApi", "load_addresses", User(&[ChangeAddresses])),
    ("AppLockApi", "app_lock", Gui(SHOWN)),
    ("AppLockApi", "ask_pin", User(&[ChangePin])),
    ("AppLockApi", "close_pin", Gui(CLOSES)),
    ("AppLockApi", "lock_app", User(&[LockApp])),
    ("AppLockApi", "save_pin", User(&[ChangePin])),
    ("AppLockApi", "unlock_app", User(&[UnlockApp])),
    ("BreakoutApi", "breakout", Gui(SHOWN)),
    ("BreakoutApi", "end_groups", User(&[EndGroups])),
    ("BreakoutApi", "move_to_group", User(&[MoveToGroup])),
    ("BreakoutApi", "split_call", User(&[SplitCall])),
    ("CallApi", "call", Gui(SHOWN)),
    ("CallApi", "choose_device", User(&[PickDevice])),
    ("CallApi", "hear_first", User(&[HearFirst])),
    ("CallApi", "idle_call", Gui(START)),
    ("CallApi", "join", User(&[JoinOrLeaveCall, AnswerCall])),
    ("CallApi", "leave", User(&[JoinOrLeaveCall])),
    ("CallApi", "list_devices", User(&[PickDevice])),
    ("CallApi", "place_voices", Gui(LOOP)),
    ("CallApi", "retry_paused", User(&[RetryPausedMedia])),
    ("CallApi", "set_call_topic", User(&[SetCallTopic])),
    ("CallApi", "set_camera_on", User(&[ToggleCamera])),
    ("CallApi", "set_deafened", User(&[ToggleDeafen])),
    ("CallApi", "set_microphone_muted", User(&[ToggleMicrophone])),
    ("CallApi", "set_participant_volume", User(&[SetParticipantVolume])),
    ("CallApi", "show_frames", Gui(LOOP)),
    ("CallApi", "show_tile_sights", Gui(LOOP)),
    ("CallApi", "watch", Gui(SHOWN)),
    ("CallApi", "watch_activity", Gui(LOOP)),
    ("CallLockApi", "let_into_call", User(&[LetIntoCall])),
    ("CallLockApi", "lock_call", User(&[LockCall])),
    ("CallLockApi", "may_lock_call", Gui(SHOWN)),
    ("CallLogApi", "clear_past_calls", User(&[ShowPastCalls])),
    ("CallLogApi", "past_calls", User(&[ShowPastCalls])),
    ("CallReactionsApi", "call_reactions", Gui(SHOWN)),
    ("CallReactionsApi", "hide_call_reactions", User(&[HideCallReactions])),
    ("CallReactionsApi", "poll_call_reactions", Gui(LOOP)),
    ("CallReactionsApi", "raise_hand", User(&[RaiseHand])),
    ("CallReactionsApi", "react_in_call", User(&[ReactInCall])),
    ("CallTrustApi", "call_trust", Gui(SHOWN)),
    ("CallTrustApi", "poll_call_trust", Gui(LOOP)),
    ("CameraEffectsApi", "camera_effects", Gui(SHOWN)),
    ("CameraEffectsApi", "edit_camera_effect", User(&[EditSetting])),
    ("CaptionsApi", "captions", Gui(SHOWN)),
    ("CaptionsApi", "show_captions", User(&[ShowCaptions])),
    ("ChatLogApi", "chat_log", User(&[CopyMessages])),
    ("CloseRoomApi", "close_room", User(&[CloseRoom])),
    ("CommandsApi", "play_invite", User(&[Send])),
    ("CommandsApi", "read_command", User(&[Send])),
    ("CommandsApi", "suggest_commands", User(&[PickCommand])),
    ("ConnectionApi", "connection", Gui(SHOWN)),
    ("ConnectionApi", "watch_connection", Gui(LOOP)),
    ("DeleteSeveralApi", "deletable", Gui(SHOWN)),
    ("DeleteSeveralApi", "delete_several", User(&[Delete])),
    ("DeviceCheckApi", "choose_checked_device", User(&[CheckDevices])),
    ("DeviceCheckApi", "close_device_check", Gui(CLOSES)),
    ("DeviceCheckApi", "device_check", Gui(SHOWN)),
    ("DeviceCheckApi", "open_device_check", User(&[CheckDevices, JoinOrLeaveCall])),
    ("DeviceCheckApi", "skip_device_check", User(&[CheckDevices])),
    ("DeviceCheckApi", "turn_checked_device", User(&[CheckDevices])),
    ("DraftsApi", "attach", User(&[AttachFile, PastePicture, TakeScreenshot])),
    ("DraftsApi", "cancel_reply", Gui(CLOSES)),
    ("DraftsApi", "clear_draft", Gui(CLOSES)),
    ("DraftsApi", "composer_draft_id", Gui(PARSES)),
    ("DraftsApi", "discard_attachment", Gui(CLOSES)),
    ("DraftsApi", "draft", Gui(SHOWN)),
    ("DraftsApi", "edit_draft", User(&[EditDraft])),
    ("DraftsApi", "mention_caret", User(&[EditDraft])),
    ("DraftsApi", "mentions", Gui(SHOWN)),
    ("DraftsApi", "outgoing", User(&[Send])),
    ("DraftsApi", "outgoing_mentions", User(&[Send])),
    ("DraftsApi", "pick_mention", User(&[PickMention])),
    ("DraftsApi", "reply", Gui(SHOWN)),
    ("DraftsApi", "reply_sent", Gui(CLOSES)),
    ("DraftsApi", "reply_to", User(&[Reply])),
    ("EditRoomApi", "edit_room", User(&[EditRoom])),
    ("EditsApi", "close_edits", Gui(CLOSES)),
    ("EditsApi", "edits", Gui(SHOWN)),
    ("EditsApi", "open_edits", User(&[SeeEdits])),
    ("EmojiApi", "emoji", Gui(SHOWN)),
    ("EmojiApi", "emoji_used", User(&[React])),
    ("EmojiApi", "finish_emoji", User(&[EditDraft])),
    ("EmojiApi", "quick_reactions", Gui(SHOWN)),
    ("EmojiApi", "suggest_emoji", User(&[PickEmoji])),
    ("EncryptionApi", "accept_identity", User(&[AcceptIdentity])),
    ("EncryptionApi", "encryption", Gui(SHOWN)),
    ("EncryptionApi", "forget_encryption", Gui(CLOSES)),
    ("EncryptionApi", "poll_encryption", Gui(LOOP)),
    ("EncryptionApi", "refresh_encryption", Gui(LOOP)),
    ("EncryptionApi", "restore_recovery", User(&[RestoreRecovery])),
    ("EncryptionApi", "setup_recovery", User(&[SetUpRecovery])),
    ("EncryptionApi", "start_verification", User(&[StartVerification, VerifySession])),
    ("EncryptionApi", "verification_step", User(&[AnswerVerification])),
    ("EncryptionApi", "verify_user", User(&[StartVerification])),
    ("EventsApi", "attach_events", Gui(START)),
    ("EventsApi", "detach_events", Gui(CLOSES)),
    ("ExploreApi", "browse_rooms", User(&[BrowseRooms])),
    ("ExploreApi", "close_explore", Gui(CLOSES)),
    ("ExploreApi", "explore_space", User(&[ExploreSpace])),
    ("ExploreApi", "exploring", Gui(SHOWN)),
    ("ExploreApi", "join_listed", User(&[JoinListedRooms])),
    ("ExploreApi", "more_rooms", User(&[BrowseRooms, ExploreSpace])),
    ("ExportApi", "choose_export", User(&[ExportChat])),
    ("ExportApi", "close_export", Gui(CLOSES)),
    ("ExportApi", "exporting", Gui(SHOWN)),
    ("ExportApi", "open_export", User(&[ExportChat])),
    ("ExportApi", "start_export", User(&[ExportChat])),
    ("FindServerApi", "find_server", User(&[FindServer])),
    ("FindServerApi", "forget_server", User(&[FindServer])),
    ("FindServerApi", "last_server", Gui("read as the sign-in form opens")),
    ("FindServerApi", "server_found", Gui(SHOWN)),
    ("ForumApi", "follow_forum", Gui(LOOP)),
    ("ForumApi", "forum", Gui(SHOWN)),
    ("ForumApi", "more_posts", User(&[ListThreads])),
    ("ForumApi", "set_forum", User(&[SetForum])),
    ("ForwardApi", "close_forward", Gui(CLOSES)),
    ("ForwardApi", "find_forward_rooms", User(&[Forward])),
    ("ForwardApi", "forward_to", User(&[Forward])),
    ("ForwardApi", "forwarding", Gui(SHOWN)),
    ("ForwardApi", "open_forward", User(&[Forward])),
    ("FriendsApi", "close_friends", Gui(CLOSES)),
    ("FriendsApi", "friends", Gui(SHOWN)),
    ("FriendsApi", "friends_refresh", Gui(LOOP)),
    ("FriendsApi", "open_friends", User(&[OpenFriends])),
    ("FriendsApi", "read_friends", Gui(LOOP)),
    ("FriendsApi", "set_friend", User(&[SetFriend])),
    ("GroupsApi", "close_groups", Gui(CLOSES)),
    ("GroupsApi", "groups", Gui(SHOWN)),
    ("GroupsApi", "open_groups", User(&[OpenProfile])),
    ("GroupsApi", "set_in_group", User(&[ChangeGroup])),
    ("HiddenWordsApi", "uncover", User(&[UncoverMessage])),
    ("IdentityResetApi", "ask_identity_reset", User(&[ResetIdentity])),
    ("IdentityResetApi", "cancel_identity_reset", Gui(CLOSES)),
    ("IdentityResetApi", "confirm_identity_reset", User(&[ResetIdentity])),
    ("IdentityResetApi", "identity_reset", Gui(SHOWN)),
    ("IgnoreApi", "ignored", Gui(SHOWN)),
    ("IgnoreApi", "read_ignored", Gui(LOOP)),
    (
        "IgnoreApi",
        "refuse_invites_from",
        User(&[DeclineInvite, IgnorePerson]),
    ),
    ("IgnoreApi", "set_ignored", User(&[IgnorePerson])),
    ("InviteApi", "invite", User(&[InvitePerson])),
    ("InviteApi", "read_who_is_there", User(&[InvitePerson])),
    ("InviteBlockApi", "block_invites", User(&[EditSetting])),
    ("InviteBlockApi", "read_invite_block", Gui(LOOP)),
    ("JoinApi", "ask_to_join", User(&[AskToJoin])),
    ("JoinApi", "close_join", Gui(CLOSES)),
    ("JoinApi", "confirm_join", User(&[JoinRoom])),
    ("JoinApi", "joining", Gui(SHOWN)),
    ("JoinApi", "look_up_room", User(&[JoinRoom, OpenLink])),
    ("JoinApi", "open_join", User(&[JoinRoom])),
    ("JoinApi", "take_back_request", User(&[AskToJoin])),
    ("JoinRequestsApi", "answer_request", User(&[AnswerJoinRequest])),
    ("JumpApi", "back_to_reply", User(&[BackToReply])),
    ("JumpApi", "load_newer", User(&[LoadNewer])),
    ("JumpApi", "notified_message", User(&[ShowMessage])),
    ("JumpApi", "show_answered", User(&[ShowMessage])),
    ("JumpApi", "show_latest", User(&[ShowLatest])),
    ("JumpApi", "show_message", User(&[ShowMessage, OpenLink])),
    ("JumpDateApi", "find_day", User(&[JumpToDate])),
    ("KeptDraftsApi", "drafted_rooms", Gui(SHOWN)),
    ("KeptDraftsApi", "keep_drafts", User(&[EditDraft])),
    ("KeptDraftsApi", "read_kept_drafts", Gui(START)),
    ("KeyCheckApi", "check_recovery_key", User(&[CheckRecoveryKey])),
    ("KeyCheckApi", "clear_key_check", Gui(CLOSES)),
    ("KeyCheckApi", "key_check", Gui(SHOWN)),
    ("KeyCheckApi", "put_off_key_check", User(&[PutOffKeyCheck])),
    ("KeymapApi", "keymap", Gui(SHOWN)),
    ("KeymapApi", "rebind", User(&[EditSetting])),
    ("KeysApi", "change_recovery_key", User(&[ChangeRecoveryKey])),
    ("KeysApi", "clear_keys_notice", Gui(CLOSES)),
    ("KeysApi", "export_room_keys", User(&[ExportRoomKeys])),
    ("KeysApi", "import_room_keys", User(&[ImportRoomKeys])),
    ("KeysApi", "keys", Gui(SHOWN)),
    ("LeaveApi", "ask_leave", User(&[LeaveRoom])),
    ("LeaveApi", "confirm_leave", User(&[LeaveRoom])),
    ("LeaveApi", "hand_over", User(&[ModeratePerson])),
    ("LeaveApi", "keep_room", Gui(CLOSES)),
    ("LeaveApi", "leaving", Gui(SHOWN)),
    ("LinkDeviceApi", "allow_link", User(&[LinkDevice])),
    ("LinkDeviceApi", "close_link", Gui(CLOSES)),
    ("LinkDeviceApi", "link_device", Gui(SHOWN)),
    ("LinkDeviceApi", "send_link_digits", User(&[LinkDevice])),
    ("LinkDeviceApi", "start_link", User(&[LinkDevice])),
    ("LinkPreviewsApi", "link_previews", Gui(SHOWN)),
    ("LinkPreviewsApi", "load_link_previews", Gui(LOOP)),
    ("LinksApi", "classify_link", User(&[OpenLink])),
    ("LinksApi", "copy_call_link", User(&[CopyCallLink])),
    ("LinksApi", "copy_permalink", User(&[CopyPermalink])),
    ("LinksApi", "copy_room_link", User(&[CopyRoomLink])),
    ("LinksApi", "room_link_code", User(&[ShowRoomCode])),
    ("MarkAllReadApi", "mark_all_read", Gui(SHOWN)),
    ("MarkAllReadApi", "mark_listed_read", User(&[MarkAllRead])),
    ("MediaApi", "downloads", Gui(SHOWN)),
    ("MediaApi", "open_saved", User(&[SaveFile])),
    ("MediaApi", "picture", User(&[ViewPicture])),
    ("MediaApi", "save_file", User(&[SaveFile])),
    ("MediaApi", "saving_line", Gui(SHOWN)),
    ("MediaApi", "show_saved", User(&[ShowSavedFile])),
    ("MembersApi", "close_members", User(&[ToggleMemberList])),
    ("MembersApi", "members", Gui(SHOWN)),
    ("MembersApi", "members_presence_refresh", Gui(LOOP)),
    ("MembersApi", "open_members", User(&[ToggleMemberList])),
    ("ModerationApi", "ask_moderation", User(&[ModeratePerson])),
    ("ModerationApi", "close_moderation", Gui(CLOSES)),
    ("ModerationApi", "confirm_moderation", User(&[ModeratePerson])),
    ("ModerationApi", "drop_moderation", Gui(CLOSES)),
    ("ModerationApi", "end_timeouts", Gui(LOOP)),
    ("ModerationApi", "moderation", Gui(SHOWN)),
    ("ModerationApi", "next_timeout", Gui(LOOP)),
    ("ModerationApi", "open_moderation", User(&[OpenProfile])),
    ("ModerationApi", "read_timeouts", Gui(START)),
    ("MuteAskApi", "ask_to_mute", User(&[AskToMute])),
    ("MuteAskApi", "dismiss_mute_asks", User(&[DismissMuteAsk])),
    ("NavigationApi", "filter_rooms", User(&[FilterRooms])),
    ("NavigationApi", "fold_section", User(&[FoldSection])),
    ("NavigationApi", "hide_rail", User(&[HideSpaces])),
    ("NavigationApi", "move_rail", User(&[PickSpace, NextSpace, PreviousSpace])),
    ("NavigationApi", "navigation", Gui(SHOWN)),
    ("NavigationApi", "show_favourites_everywhere", User(&[FilterRooms])),
    ("NavigationApi", "show_rail_entry", User(&[PickSpace])),
    ("NavigationApi", "sort_rooms", User(&[SortRooms])),
    ("NavigationApi", "spaces_of", Gui(SHOWN)),
    (
        "NavigationApi",
        "step_room",
        User(&[
            NextRoom,
            PreviousRoom,
            NextUnreadRoom,
            PreviousUnreadRoom,
            NextMention,
        ]),
    ),
    ("NavigationApi", "switcher", User(&[OpenSwitcher])),
    ("NavigationApi", "visit_room", User(&[RoomBack, RoomForward])),
    ("NoticeReplyApi", "reply_to_notice", User(&[Reply])),
    ("PeopleApi", "find_people", User(&[FindPeople])),
    ("PeopleApi", "forget_people", Gui(CLOSES)),
    ("PeopleApi", "people", Gui(SHOWN)),
    ("PhoneSignInApi", "phone_sign_in", Gui(SHOWN)),
    ("PhoneSignInApi", "send_phone_digits", User(&[SignInWithPhone])),
    ("PhoneSignInApi", "sign_in_with_phone", User(&[SignInWithPhone])),
    ("PictureEditApi", "edited_attachment", User(&[EditPicture])),
    ("PictureEditApi", "edited_picture", User(&[EditPicture])),
    ("PinsApi", "follow_pins", Gui(LOOP)),
    ("PinsApi", "pinned", Gui(SHOWN)),
    ("PinsApi", "set_pinned", User(&[PinMessage])),
    ("PlannedCallsApi", "answer_planned_call", User(&[AnswerPlannedCall])),
    ("PlannedCallsApi", "plan_call", User(&[PlanCall])),
    ("PollsApi", "create_poll", User(&[CreatePoll])),
    ("PollsApi", "end_poll", User(&[EndPoll])),
    ("PollsApi", "vote", User(&[VotePoll])),
    ("ProfilesApi", "close_profile", Gui(CLOSES)),
    ("ProfilesApi", "my_presence", Gui(SHOWN)),
    ("ProfilesApi", "notice_idle", Gui(LOOP)),
    ("ProfilesApi", "open_profile", User(&[OpenProfile])),
    ("ProfilesApi", "presence_refresh", Gui(LOOP)),
    ("ProfilesApi", "profile_card", Gui(SHOWN)),
    ("ProfilesApi", "save_profile", User(&[EditProfile])),
    ("ProfilesApi", "set_presence", User(&[SetPresence])),
    ("ProfilesApi", "tell_when_online", User(&[TellWhenOnline])),
    ("ReadAloudApi", "read_aloud", Gui(SHOWN)),
    ("ReadAloudApi", "read_message", User(&[ReadAloud])),
    ("ReadAloudApi", "stop_reading", User(&[ReadAloud])),
    ("RecordingApi", "forget_recording", Gui(CLOSES)),
    ("RecordingApi", "recording", Gui(SHOWN)),
    ("RecordingApi", "start_recording", User(&[RecordCall])),
    ("RecordingApi", "stop_recording", User(&[RecordCall])),
    ("RemindersApi", "give_reminders", Gui(LOOP)),
    ("RemindersApi", "next_reminder", Gui(LOOP)),
    ("RemindersApi", "read_reminders", Gui(START)),
    ("RemindersApi", "remind_choices", User(&[RemindMe])),
    ("RemindersApi", "reminders", Gui(SHOWN)),
    ("RemindersApi", "set_reminder", User(&[RemindMe])),
    ("RemovedApi", "dismiss_removed", Gui(CLOSES)),
    ("RemovedApi", "removed", Gui(SHOWN)),
    ("ReportApi", "close_report", Gui(CLOSES)),
    ("ReportApi", "open_report", User(&[ReportMessage])),
    ("ReportApi", "reporting", Gui(SHOWN)),
    ("ReportApi", "send_report", User(&[ReportMessage])),
    ("RingAskApi", "asks_before_ringing", User(&[JoinOrLeaveCall])),
    ("RingAskApi", "who_rings", User(&[JoinOrLeaveCall])),
    ("RingInApi", "ring_in", Gui(SHOWN)),
    ("RingInApi", "ring_person", User(&[RingPerson])),
    ("RingingApi", "decline_call", User(&[DeclineCall])),
    ("RingingApi", "dismiss_cut_off_call", Gui(CLOSES)),
    ("RingingApi", "outgoing_call", Gui(SHOWN)),
    ("RingingApi", "poll_ringing", Gui(LOOP)),
    ("RingingApi", "ringing", Gui(SHOWN)),
    ("RoomFilesApi", "close_room_files", User(&[ToggleRoomFiles])),
    ("RoomFilesApi", "more_room_files", User(&[ToggleRoomFiles])),
    ("RoomFilesApi", "open_room_files", User(&[ToggleRoomFiles])),
    ("RoomFilesApi", "room_files", Gui(SHOWN)),
    ("RoomInfoApi", "close_room_info", User(&[ToggleRoomInfo])),
    ("RoomInfoApi", "follow_room_info", Gui(LOOP)),
    ("RoomInfoApi", "open_room_info", User(&[ToggleRoomInfo])),
    ("RoomInfoApi", "room_info", Gui(SHOWN)),
    ("RoomMenuApi", "archive_room", User(&[ArchiveRoom])),
    ("RoomMenuApi", "close_room_menu", Gui(CLOSES)),
    ("RoomMenuApi", "drop_room", User(&[OrderRoom])),
    ("RoomMenuApi", "mark_notified_read", User(&[MarkRoomRead])),
    ("RoomMenuApi", "mark_room_read", User(&[MarkRoomRead])),
    ("RoomMenuApi", "mark_room_unread", User(&[MarkRoomUnread])),
    ("RoomMenuApi", "move_room", User(&[OrderRoom])),
    ("RoomMenuApi", "mute_room", User(&[SetRoomNotify])),
    (
        "RoomMenuApi",
        "open_room_menu",
        User(&[
            ArchiveRoom,
            MarkRoomRead,
            MarkRoomUnread,
            OrderRoom,
            SetOwnSection,
            SetRoomNotify,
            TagRoom,
        ]),
    ),
    ("RoomMenuApi", "read_room_menu", Gui(SHOWN)),
    ("RoomMenuApi", "room_menu", Gui(SHOWN)),
    ("RoomMenuApi", "set_own_section", User(&[SetOwnSection])),
    ("RoomMenuApi", "snooze_room", User(&[SetRoomNotify])),
    ("RoomMenuApi", "tag_room", User(&[TagRoom])),
    ("RoomNotifyApi", "set_room_alerts", User(&[SetRoomNotify])),
    ("RoomNotifyApi", "set_room_notify", User(&[SetRoomNotify])),
    ("RoomsApi", "answer_invite", User(&[AcceptInvite, DeclineInvite])),
    ("RoomsApi", "create_room", User(&[CreateRoom])),
    ("RoomsApi", "forget_dialog_results", Gui(CLOSES)),
    ("RoomsApi", "forget_invite_failure", Gui(CLOSES)),
    ("RoomsApi", "open_room", User(&[OpenRoom])),
    ("RoomsApi", "parse_room_id", Gui(PARSES)),
    ("RoomsApi", "poll_room_list", Gui(LOOP)),
    ("RoomsApi", "reject_open_room", User(&[OpenRoom])),
    ("RoomsApi", "room_list", Gui(SHOWN)),
    ("RoomsApi", "rooms", Gui(SHOWN)),
    ("RoomsApi", "start_dm", User(&[StartDm])),
    ("RoomsApi", "start_group_dm", User(&[StartDm])),
    ("RoomsApi", "start_room_list", Gui(START)),
    ("SavedApi", "close_saved_list", Gui("the list's Close button or Escape")),
    ("SavedApi", "open_saved_list", User(&[ListSaved])),
    ("SavedApi", "read_saved", Gui("read once someone signs in, for the menus")),
    ("SavedApi", "saved", Gui(SHOWN)),
    ("SavedApi", "set_saved", User(&[SaveMessage])),
    ("ScheduledApi", "drop_scheduled", User(&[SendLater])),
    ("ScheduledApi", "next_scheduled", Gui(LOOP)),
    ("ScheduledApi", "read_scheduled", Gui(START)),
    ("ScheduledApi", "schedule", User(&[SendLater])),
    ("ScheduledApi", "scheduled", Gui(SHOWN)),
    ("ScheduledApi", "send_choices", User(&[SendLater])),
    ("ScheduledApi", "send_due", Gui(LOOP)),
    ("ScheduledApi", "send_scheduled_now", User(&[SendLater])),
    ("ScheduledApi", "take_back_scheduled", User(&[SendLater])),
    ("ScreenControlApi", "act_on_screen", User(&[ControlScreen])),
    ("ScreenControlApi", "allow_control", User(&[LetControlScreen])),
    ("ScreenControlApi", "ask_for_control", User(&[ControlScreen])),
    ("ScreenControlApi", "let_go_of_screen", User(&[ControlScreen])),
    ("ScreenControlApi", "refuse_control", User(&[LetControlScreen])),
    ("ScreenControlApi", "stop_control", User(&[ControlScreen])),
    ("ScreenControlApi", "take_back_control", User(&[LetControlScreen])),
    ("SearchApi", "clear_search_index", User(&[EditSetting])),
    ("SearchApi", "close_search", Gui(CLOSES)),
    ("SearchApi", "index_messages", Gui(START)),
    ("SearchApi", "keep_search", User(&[SearchMessages])),
    ("SearchApi", "more_results", User(&[SearchMessages])),
    ("SearchApi", "open_mentions", User(&[ShowMentions])),
    ("SearchApi", "open_search", User(&[SearchMessages])),
    ("SearchApi", "read_search_index", Gui(SHOWN)),
    ("SearchApi", "search", Gui(SHOWN)),
    ("SearchApi", "search_in", User(&[SearchMessages])),
    ("SearchApi", "type_search", User(&[SearchMessages])),
    ("ServerPageApi", "server_page", User(&[OpenServerPage])),
    ("SessionApi", "ask_sign_out", User(&[SignOut])),
    ("SessionApi", "cancel_sign_in", User(&[CancelSignIn])),
    ("SessionApi", "confirm_sign_out", User(&[SignOut])),
    ("SessionApi", "keep_session", Gui(CLOSES)),
    ("SessionApi", "poll_session_ended", Gui(LOOP)),
    ("SessionApi", "poll_sign_out", Gui(LOOP)),
    ("SessionApi", "replace_sign_in", User(&[SignInPassword, SignInSso, SignInWithPhone])),
    ("SessionApi", "restore", Gui(START)),
    ("SessionApi", "session", Gui(SHOWN)),
    ("SessionApi", "sign_in_password", User(&[SignInPassword])),
    ("SessionApi", "sign_in_sso", User(&[SignInSso])),
    ("SessionApi", "sign_out", User(&[SignOut])),
    ("SessionApi", "sign_out_card", Gui(SHOWN)),
    ("SessionsApi", "accept_sessions", User(&[AcceptSession])),
    ("SessionsApi", "ask_end_session", User(&[EndSession])),
    ("SessionsApi", "close_sessions", Gui(CLOSES)),
    ("SessionsApi", "end_session", User(&[EndSession])),
    ("SessionsApi", "keep_other_session", Gui(CLOSES)),
    ("SessionsApi", "new_sessions", Gui(SHOWN)),
    ("SessionsApi", "open_sessions", User(&[ManageSessions])),
    ("SessionsApi", "rename_session", User(&[RenameSession])),
    ("SessionsApi", "sessions", Gui(SHOWN)),
    ("SettingsApi", "appearance", Gui(SHOWN)),
    ("SettingsApi", "background", Gui(SHOWN)),
    ("SettingsApi", "call_prefs", Gui(SHOWN)),
    ("SettingsApi", "edit_setting", User(&[EditSetting])),
    ("SettingsApi", "settings", User(&[OpenSettings])),
    ("SettingsApi", "settings_opened", User(&[OpenSettings])),
    ("SettingsApi", "show_telemetry", Gui(START)),
    ("SettingsApi", "stays_when_closed", Gui(LOOP)),
    ("ShareApi", "choose_share_part", User(&[SharePart])),
    ("ShareApi", "list_share_sounds", User(&[ShareSound])),
    ("ShareApi", "mark_share", User(&[DrawOnShare])),
    ("ShareApi", "next_share_audio", User(&[NextShareAudio])),
    ("ShareApi", "preview_share", User(&[PreviewShare])),
    ("ShareApi", "send_share_part", User(&[SharePart])),
    ("ShareApi", "set_follow_active_tab", User(&[FollowActiveTab])),
    ("ShareApi", "set_share_paused", User(&[PauseShare])),
    ("ShareApi", "share_camera", User(&[ShareCamera])),
    ("ShareApi", "share_sound", User(&[ShareSound])),
    ("ShareApi", "start_part_share", User(&[SharePart])),
    ("ShareApi", "start_screen_share", User(&[ToggleScreenShare])),
    ("ShareApi", "start_stream_share", User(&[ToggleObsShare])),
    ("ShareApi", "stop_share", User(&[ToggleScreenShare, ToggleObsShare])),
    ("ShareApi", "watch_share", User(&[WatchShare])),
    ("ShareClipApi", "save_clip", User(&[SaveClip])),
    ("ShareClipApi", "share_clip", Gui(SHOWN)),
    ("ShowMediaApi", "read_show_media", Gui(LOOP)),
    ("ShowMediaApi", "set_show_media", User(&[EditSetting])),
    ("ShowMediaApi", "show_media", Gui(SHOWN)),
    ("ShowMediaApi", "show_picture", User(&[ViewPicture])),
    ("SmallerApi", "shrinking", Gui(SHOWN)),
    ("SmallerApi", "shrinks_videos", Gui(SHOWN)),
    ("SmallerApi", "smaller_picture", User(&[AttachFile])),
    ("SmallerApi", "smaller_video", User(&[AttachFile])),
    ("SmallerApi", "stop_shrinking", User(&[AttachFile])),
    ("SoundsApi", "play_to_call", User(&[PlayCallSound])),
    ("SourceApi", "close_source", Gui(CLOSES)),
    ("SourceApi", "open_source", User(&[ViewSource])),
    ("SourceApi", "source", Gui(SHOWN)),
    ("SpaceFoldersApi", "change_space_folders", User(&[ArrangeSpaces])),
    ("SpaceFoldersApi", "drop_on_rail", User(&[ArrangeSpaces])),
    ("SpaceFoldersApi", "move_on_rail", User(&[ArrangeSpaces])),
    ("SpaceFoldersApi", "space_folders", Gui(SHOWN)),
    ("SpaceRoomsApi", "change_space", User(&[ArrangeSpace])),
    ("SpaceRoomsApi", "close_space_rooms", Gui(CLOSES)),
    ("SpaceRoomsApi", "open_space_rooms", User(&[ArrangeSpace])),
    ("SpaceRoomsApi", "rooms_to_add", Gui(SHOWN)),
    ("SpaceRoomsApi", "space_rooms", Gui(SHOWN)),
    ("SpacesApi", "create_space", User(&[CreateSpace])),
    ("SpellingApi", "fix_spelling", User(&[FixSpelling])),
    ("SpellingApi", "learn_word", User(&[LearnWord])),
    ("SpellingApi", "load_spelling", Gui(START)),
    ("SpellingApi", "misspelled", Gui(SHOWN)),
    ("StageApi", "let_speak", User(&[LetSpeak])),
    ("StageApi", "set_stage", User(&[SetStage])),
    ("StageApi", "stage", Gui(SHOWN)),
    ("StatusEndApi", "save_status", User(&[EditProfile])),
    ("StatusEndApi", "status_end", Gui(SHOWN)),
    ("StatusEndApi", "wait_status_end", Gui(LOOP)),
    ("StreamerApi", "details_hidden", Gui(SHOWN)),
    ("StringsApi", "text", Gui(SHOWN)),
    ("SyncApi", "poll_sync", Gui(LOOP)),
    ("SyncApi", "restart_sync", Gui("the core restarts sync itself; no GUI needs to ask")),
    ("SyncApi", "sync", Gui(SHOWN)),
    ("TakeOutApi", "may_take_out", Gui(SHOWN)),
    ("TakeOutApi", "take_out", User(&[TakeOutOfCall])),
    ("TextFileApi", "close_text_file", Gui(CLOSES)),
    ("TextFileApi", "open_text_file", User(&[ReadFile])),
    ("TextFileApi", "text_file", Gui(SHOWN)),
    ("ThreadListApi", "close_thread_list", User(&[ListThreads])),
    ("ThreadListApi", "list_threads", User(&[ListThreads])),
    ("ThreadListApi", "more_threads", User(&[ListThreads])),
    ("ThreadListApi", "thread_list", Gui(SHOWN)),
    ("ThreadWindowApi", "keep_thread", User(&[OpenThread])),
    ("ThreadWindowApi", "kept_thread", Gui(SHOWN)),
    ("ThreadWindowApi", "let_go_of_thread", Gui(CLOSES)),
    ("ThreadWindowApi", "send_file_to_kept_thread", User(&[Send, AttachFile])),
    ("ThreadWindowApi", "send_to_kept_thread", User(&[Send])),
    ("TimelineApi", "close_thread", Gui(CLOSES)),
    ("TimelineApi", "delete_unsent", User(&[DeleteUnsent])),
    ("TimelineApi", "edit", User(&[Edit])),
    ("TimelineApi", "focus_changed", Gui(LOOP)),
    ("TimelineApi", "load_older", User(&[LoadOlder])),
    ("TimelineApi", "mark_read", Gui(LOOP)),
    ("TimelineApi", "notice_typing", User(&[EditDraft])),
    ("TimelineApi", "open_thread", User(&[OpenThread])),
    ("TimelineApi", "parse_event_id", Gui(PARSES)),
    ("TimelineApi", "parse_user_id", Gui(PARSES)),
    ("TimelineApi", "pump", Gui(LOOP)),
    ("TimelineApi", "react", User(&[React])),
    ("TimelineApi", "redact", User(&[Delete])),
    ("TimelineApi", "retry_send", User(&[RetrySend])),
    ("TimelineApi", "send", User(&[Send])),
    ("TimelineApi", "send_file", User(&[Send, AttachFile])),
    ("TimelineApi", "show_room", User(&[OpenRoom])),
    ("TimelineApi", "thread", Gui(SHOWN)),
    ("TimelineApi", "timeline", Gui(SHOWN)),
    ("TranslationsApi", "hide_translation", User(&[TranslateMessage])),
    ("TranslationsApi", "translate", User(&[TranslateMessage])),
    ("TranslationsApi", "translations", Gui(SHOWN)),
    ("UnreadFromApi", "mark_unread_from", User(&[MarkUnreadFrom])),
    ("UnreadableApi", "ask_for_key", User(&[AskForKey])),
    ("VaultApi", "forget_saved", User(&[ForgetSavedSignIn])),
    ("VaultApi", "gate", Gui(START)),
    ("VaultApi", "opened", Gui(START)),
    ("VaultApi", "probe", Gui(START)),
    ("VaultApi", "retry", User(&[UnlockStore])),
    ("VaultApi", "submit", User(&[UnlockStore])),
    ("VaultApi", "vault", Gui(SHOWN)),
    ("VideoRecordingApi", "discard_video", User(&[RecordVideo])),
    ("VideoRecordingApi", "finish_video", User(&[RecordVideo])),
    ("VideoRecordingApi", "record_video", User(&[RecordVideo])),
    ("VideoRecordingApi", "records_video", Gui(SHOWN)),
    ("VideoRecordingApi", "stop_video", User(&[RecordVideo])),
    ("VideoRecordingApi", "video_recording", Gui(SHOWN)),
    ("VideosApi", "pause_video", User(&[PlayVideo])),
    ("VideosApi", "play_video", User(&[PlayVideo])),
    ("VideosApi", "plays_videos", Gui(SHOWN)),
    ("VideosApi", "show_video", Gui(SHOWN)),
    ("VideosApi", "video_playing", Gui(SHOWN)),
    ("VoiceApi", "edit_voice", User(&[EditSetting])),
    ("VoiceApi", "push_to_talk", User(&[PushToTalk])),
    ("VoiceApi", "set_mic_test", User(&[EditSetting])),
    ("VoiceApi", "voice", Gui(SHOWN)),
    ("VoiceMessagesApi", "pause_voice", User(&[PlayVoice])),
    ("VoiceMessagesApi", "play_voice", User(&[PlayVoice])),
    ("VoiceMessagesApi", "plays_voice_messages", Gui(SHOWN)),
    ("VoiceMessagesApi", "set_voice_speed", User(&[PlayVoice])),
    ("VoiceMessagesApi", "voice_playing", Gui(SHOWN)),
    ("VoiceMessagesApi", "voice_speed", Gui(SHOWN)),
    ("VoiceRecordingApi", "discard_voice", User(&[RecordVoice])),
    ("VoiceRecordingApi", "record_voice", User(&[RecordVoice])),
    ("VoiceRecordingApi", "records_voice", Gui(SHOWN)),
    ("VoiceRecordingApi", "send_voice", User(&[RecordVoice])),
    ("VoiceRecordingApi", "stop_voice", User(&[RecordVoice])),
    ("VoiceRecordingApi", "voice_recording", Gui(SHOWN)),
    ("VoiceTextsApi", "hide_voice_text", User(&[WriteOutVoice])),
    ("VoiceTextsApi", "voice_texts", Gui(SHOWN)),
    ("VoiceTextsApi", "write_out_voice", User(&[WriteOutVoice])),
    ("WatchTogetherApi", "show_to_call", User(&[ShowVideoToCall])),
    ("WatchTogetherApi", "watch_together", User(&[WatchTogether])),
    ("WatchTogetherApi", "watching_together", Gui(SHOWN)),
];

/// Actions a GUI answers with no call to the core.
const GUI_ONLY: &[(UserAction, &str)] = &[
    (CopyCode, "the code is in the row; the GUI has the clipboard"),
    (PickMessage, "each GUI moves over its own rows"),
    (RevealSpoiler, "each GUI keeps what its user has opened"),
    (SaveDiagnostics, "photon-native keeps and writes the lines"),
    (ShowShortcuts, "the GUI opens the card the keymap describes"),
    (ToggleRoomList, "each GUI lays out its own panels"),
    (ToggleWatchChat, "each GUI lays out its own panels"),
];

/// `trait method` of every `pub trait *Api` in photon-api, outside its contract suites.
fn api_methods() -> BTreeSet<(String, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(&src).expect("photon-api has a src directory") {
        let path = entry.expect("a readable entry").path();
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let text = fs::read_to_string(&path).expect("a readable source file");
        let file = syn::parse_file(&text)
            .unwrap_or_else(|error| panic!("parsing {}: {error}", path.display()));
        for item in file.items {
            let Item::Trait(item) = item else { continue };
            let name = item.ident.to_string();
            if !name.ends_with("Api") {
                continue;
            }
            for member in item.items {
                if let TraitItem::Fn(method) = member {
                    found.insert((name.clone(), method.sig.ident.to_string()));
                }
            }
        }
    }
    found
}

#[test]
fn every_core_call_names_the_action_it_serves() {
    let listed: BTreeSet<_> = METHODS
        .iter()
        .map(|(api, method, _)| ((*api).to_owned(), (*method).to_owned()))
        .collect();
    let real = api_methods();
    let unlisted: Vec<_> = real.difference(&listed).collect();
    assert!(
        unlisted.is_empty(),
        "add these core calls to METHODS with the UserAction that asks for each: {unlisted:?}"
    );
    let gone: Vec<_> = listed.difference(&real).collect();
    assert!(gone.is_empty(), "no longer on the contract: {gone:?}");
}

#[test]
fn every_action_reaches_a_core_call_or_says_why_not() {
    for &action in UserAction::ALL {
        let served = METHODS
            .iter()
            .any(|(_, _, by)| matches!(by, User(actions) if actions.contains(&action)));
        let gui_only = GUI_ONLY.iter().any(|(listed, _)| *listed == action);
        assert!(
            served != gui_only,
            "{} must be in METHODS or GUI_ONLY, and not both",
            action.name()
        );
    }
}

#[test]
fn every_exception_has_a_reason() {
    for (api, method, by) in METHODS {
        match by {
            Gui(why) => assert!(!why.is_empty(), "{api}::{method}"),
            User(actions) => assert!(!actions.is_empty(), "{api}::{method}"),
        }
    }
    assert!(GUI_ONLY.iter().all(|(_, why)| !why.is_empty()));
}

#[test]
fn the_list_is_sorted() {
    assert!(METHODS.is_sorted_by_key(|(api, method, _)| (*api, *method)));
}

/// An area added to `Frontend` must also be in the check the desktop client asserts and in the
/// parity report; both name each area as `F::Area`.
#[test]
fn every_frontend_area_is_checked_and_reported() {
    let source = include_str!("../src/frontend.rs");
    let report = include_str!("../src/parity.rs");
    let file = syn::parse_file(source).expect("frontend.rs parses");
    let mut areas = 0;
    for item in file.items {
        let Item::Trait(item) = item else { continue };
        if item.ident != "Frontend" {
            continue;
        }
        for member in item.items {
            let TraitItem::Type(area) = member else {
                continue;
            };
            areas += 1;
            let named = format!("<F::{} as ", area.ident);
            assert!(source.contains(&named), "draws_every_area skips {}", area.ident);
            assert!(report.contains(&named), "declined_views skips {}", area.ident);
        }
    }
    assert!(areas > 0, "Frontend has no areas");
}
