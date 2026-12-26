//! Everything a user can ask the core to do, and where each GUI lets them ask (spec 017).
//!
//! [`UserAction`] is exhaustive inside the workspace. [`Frontend::way_in`] must answer for
//! every one with a [`WayIn`], so a new action fails to build in every GUI until each says
//! how its user reaches it, or declines with a [`Reason`].
//!
//! This is what makes the compiler the list of what is left to build. A core call a user asks
//! for must name its action (`tests/api_methods.rs`), and the desktop client may not decline
//! one (`photon-iced/src/frontend.rs`), so what the core offers and iced lacks does not build.
//!
//! [`Frontend::way_in`]: crate::Frontend::way_in

use crate::frontend::Reason;
use crate::keymap::Action as KeyAction;

macro_rules! user_actions {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {
        /// Everything a user can ask the core to do.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum UserAction {
            $($(#[$doc])* $name,)+
        }

        impl UserAction {
            /// Every action, in the order they are declared.
            pub const ALL: &'static [Self] = &[$(Self::$name,)+];

            /// The variant's name, for logs and coverage reports.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$name => stringify!($name),)+
                }
            }
        }
    };
}

user_actions! {
    // Session.
    /// Say which server the account is on, or a user ID to find it from.
    FindServer,
    /// Send the sign-in form with a password.
    SignInPassword,
    /// Sign in through the homeserver's single sign-on.
    SignInSso,
    /// Sign in with a QR code that a phone scans.
    SignInWithPhone,
    /// Stop a sign-in that waits on the browser or a phone.
    CancelSignIn,
    /// Sign out of the account.
    SignOut,
    /// Use another account that is signed in on this device.
    SwitchAccount,
    /// Sign in to one more account.
    AddAccount,
    /// Open the passphrase-protected store, or create it, before signing in.
    UnlockStore,
    /// Delete the saved sign-in because its passphrase is lost.
    ForgetSavedSignIn,
    // Rooms.
    /// Pick a room in the list.
    OpenRoom,
    /// Step to the next room in the list.
    NextRoom,
    /// Step to the previous room in the list.
    PreviousRoom,
    /// Step to the next room with unread messages.
    NextUnreadRoom,
    /// Step to the previous room with unread messages.
    PreviousUnreadRoom,
    /// Step to the next room with a mention or an unread direct message.
    NextMention,
    /// Go back to the room that was open before.
    RoomBack,
    /// Go forward again, to the room that going back left.
    RoomForward,
    /// Open the quick room switcher.
    OpenSwitcher,
    /// Show the rooms of a space, Home or People from the rail.
    PickSpace,
    /// Put spaces in folders on the rail.
    ArrangeSpaces,
    /// Show the space below on the rail.
    NextSpace,
    /// Show the space above on the rail.
    PreviousSpace,
    /// Show only the unread rooms of the list, or the people, favourites or mentions.
    FilterRooms,
    /// Order the room list by newest message or by name.
    SortRooms,
    /// Fold a section of the room list away under its heading, or show it again.
    FoldSection,
    /// Hide the bar of spaces, or show it again.
    HideSpaces,
    /// Show or fold the room list.
    ToggleRoomList,
    /// Create a room.
    CreateRoom,
    /// Close the open room, so nothing new in it is marked read.
    CloseRoom,
    /// Leave a room, after the card asks.
    LeaveRoom,
    /// Report a message to whoever runs the homeserver.
    ReportMessage,
    /// Mark every room the list shows read.
    MarkAllRead,
    /// Mark a room in the list read, without opening it.
    MarkRoomRead,
    /// Mark a room in the list unread, to come back to.
    MarkRoomUnread,
    /// Copy a link to a room of the list.
    CopyRoomLink,
    /// Show a link to a room of the list as a code for a phone to scan.
    ShowRoomCode,
    /// Copy a link to the call this device is in.
    CopyCallLink,
    /// Make a room a favourite or low priority, or neither.
    TagRoom,
    /// Archive a room until something new is said in it, or bring it back.
    ArchiveRoom,
    /// Put a room under a heading of the user's own in the list, or under none.
    SetOwnSection,
    /// Move a room up or down under its heading in the list.
    OrderRoom,
    /// Look for people by name, to chat with or invite.
    FindPeople,
    /// Browse and search the homeserver's public rooms.
    BrowseRooms,
    /// List the rooms of a space that the user is not in.
    ExploreSpace,
    /// Join every room of a space that the account is not in.
    JoinListedRooms,
    /// Send a message on to another room.
    Forward,
    /// Look up a room by its address or a link to it, and join it.
    JoinRoom,
    /// Ask to be let in to a room that takes requests, or take the request back.
    AskToJoin,
    /// Start a direct chat.
    StartDm,
    /// Accept an invitation.
    AcceptInvite,
    /// Decline an invitation.
    DeclineInvite,
    // Timeline and composer.
    /// Type into the composer or edit its draft.
    EditDraft,
    /// Pick a command from the list a typed `/` opens.
    PickCommand,
    /// Pick an emoji from the list a typed `:name` opens.
    PickEmoji,
    /// Open the card of emoji and stickers beside the composer.
    OpenEmojiCard,
    /// Send a sticker from that card.
    SendSticker,
    /// Use a pack of that card in every room, or only where it is.
    UsePack,
    /// Offer a pack of that card no more.
    HidePack,
    /// Pick a person from the mention list.
    PickMention,
    /// Put a correction over a misspelled word.
    FixSpelling,
    /// Never mark a word as misspelled again.
    LearnWord,
    /// Send the draft.
    Send,
    /// Put the draft aside to send later, or change what waits.
    SendLater,
    /// Try to send a message again after its send failed.
    RetrySend,
    /// Drop a message whose send failed, so it is never sent.
    DeleteUnsent,
    /// Reply to a message.
    Reply,
    /// Edit a sent message.
    Edit,
    /// Delete a message.
    Delete,
    /// Copy a block of code in a message.
    CopyCode,
    /// Show what a spoiler in a message hides.
    RevealSpoiler,
    /// React to a message.
    React,
    /// Vote in a poll, or take the vote back.
    VotePoll,
    /// End a poll of one's own.
    EndPoll,
    /// Start a poll.
    CreatePoll,
    /// Plan a call for a time.
    PlanCall,
    /// Say whether one comes to a planned call.
    AnswerPlannedCall,
    /// Open a message's thread.
    OpenThread,
    /// Attach a file to the draft.
    AttachFile,
    /// Paste a picture into the draft.
    PastePicture,
    /// Record a video with the camera into the draft, or discard it.
    RecordVideo,
    /// Record a voice message, stop, send it or discard it.
    RecordVoice,
    /// Draw on, crop or turn an attached picture before it is sent.
    EditPicture,
    /// Translate a message on this computer, or hide the translation.
    TranslateMessage,
    /// Take a picture of the screen, or a part of it, into the draft.
    TakeScreenshot,
    /// Save a file or picture from the timeline.
    SaveFile,
    /// Play a video or a song, pause it, or move to another place in it.
    PlayVideo,
    /// Play a voice message, pause it, move to another place in it, or change its speed.
    PlayVoice,
    /// Write out a voice message as text, or hide that text.
    WriteOutVoice,
    /// Read a text file in the chat, without saving it.
    ReadFile,
    /// Show a saved file in its folder.
    ShowSavedFile,
    /// Hand a file straight to somebody, take one, or stop it.
    HandOverFile,
    /// View a picture full size.
    ViewPicture,
    /// Copy several messages as one text.
    CopyMessages,
    /// Copy a message's permalink.
    CopyPermalink,
    /// Open a link in a message.
    OpenLink,
    /// Load older history.
    LoadOlder,
    /// Go to a message, such as the one a reply answers.
    ShowMessage,
    /// Go back to the reply that the message shown was gone to from.
    BackToReply,
    /// Load the messages after the ones shown around an older message.
    LoadNewer,
    /// Go back from an older message to the newest ones.
    ShowLatest,
    /// Pick a message with the keyboard, to act on it with single keys.
    PickMessage,
    /// Go to a day in the open room.
    JumpToDate,
    /// Search the messages of a room or of every room.
    SearchMessages,
    /// List the messages that mention the user, from every room.
    ShowMentions,
    // Calls and sharing.
    /// List the calls of the past, to call back from.
    ShowPastCalls,
    /// Join the open room's call, go back to it, or leave it.
    JoinOrLeaveCall,
    /// Check the microphone, camera and speaker before joining a call.
    CheckDevices,
    /// Join the call that rings.
    AnswerCall,
    /// Decline the call that rings.
    DeclineCall,
    /// Receive a person's stream again that was paused for crashing the decoder.
    RetryPausedMedia,
    /// Ring one more person into the call.
    RingPerson,
    /// Raise a hand in the call, or lower it.
    RaiseHand,
    /// Show an emoji on your tile for everyone in the call.
    ReactInCall,
    /// Play a sound into the call for everyone to hear.
    PlayCallSound,
    /// Mute or unmute the microphone.
    ToggleMicrophone,
    /// Hear nobody and mute the microphone in one press, or undo it.
    ToggleDeafen,
    /// Ask someone in the call to mute their microphone.
    AskToMute,
    /// Lock the call to the people in it, or open it, as a moderator of its room.
    LockCall,
    /// Let someone who waits into a locked call.
    LetIntoCall,
    /// Take someone out of the call, as a moderator of its room.
    TakeOutOfCall,
    /// Show everybody in the call a video of the chat.
    ShowVideoToCall,
    /// Watch the video shown to the call, or watch it no longer.
    WatchTogether,
    /// Send away those who ask this user to mute, without muting.
    DismissMuteAsk,
    /// Give the call a stage, on which only some are heard, or take it away.
    SetStage,
    /// Let someone speak on the stage of the call, or have them listen again.
    LetSpeak,
    /// Split the call into breakout rooms.
    SplitCall,
    /// Put someone in a breakout room, or back in the main room.
    MoveToGroup,
    /// Bring everybody back from the breakout rooms.
    EndGroups,
    /// Hold a key to be heard, while push to talk is on.
    PushToTalk,
    /// Show what people in the call say, written down.
    ShowCaptions,
    /// Record the call's sound to a file.
    RecordCall,
    /// Turn the camera on or off.
    ToggleCamera,
    /// Hide the emoji one participant sends, for the user only, or show them again.
    HideCallReactions,
    /// Hear a person over the others in calls, or like them again.
    HearFirst,
    /// Say what the call is about.
    SetCallTopic,
    /// Open the device picker.
    PickDevice,
    /// Share a screen or window, or stop.
    ToggleScreenShare,
    /// Save the last moments of the own share as a video.
    SaveClip,
    /// Share only a part of a screen or window, or mark another part of the live share.
    SharePart,
    /// Share a second camera beside the user's own, as a screen is shared.
    ShareCamera,
    /// Share what OBS streams, or stop.
    ToggleObsShare,
    /// Share the sound of an application, with no picture.
    ShareSound,
    /// Step to the next share audio source.
    NextShareAudio,
    /// Pause the own share, or go on with it.
    PauseShare,
    /// Follow the active browser tab while sharing.
    FollowActiveTab,
    /// Show or fold the chat in a call.
    ToggleWatchChat,
    /// Look at another person's shared screen before watching it, or stop.
    PreviewShare,
    /// Watch another person's shared screen, or stop.
    WatchShare,
    /// Draw on a shared screen, or point at a place on it, for everybody who watches.
    DrawOnShare,
    /// Use the mouse and keyboard of a screen somebody shares: ask to, do it, or stop.
    ControlScreen,
    /// Let somebody use this computer's mouse and keyboard while its screen is shared, say no,
    /// or take it back.
    LetControlScreen,
    /// Set how loud one participant is, for the user only.
    SetParticipantVolume,
    // People.
    /// Open a person's profile card from their name or picture.
    OpenProfile,
    /// Change something on one's own profile.
    EditProfile,
    /// Show or close the open room's member list.
    ToggleMemberList,
    /// List the open room's threads, or close the list.
    ListThreads,
    /// Pin a message of the open room, or unpin it.
    PinMessage,
    /// Mark the open room unread from one of its messages.
    MarkUnreadFrom,
    /// Open or close the open room's panel.
    ToggleRoomInfo,
    /// Hear a message read aloud, or stop it.
    ReadAloud,
    /// Save a message for later, or take it off the list.
    SaveMessage,
    /// Be reminded of a message later, or not any more.
    RemindMe,
    /// List the messages saved for later.
    ListSaved,
    /// Save a chat to a file.
    ExportChat,
    /// See what an edited message said before.
    SeeEdits,
    /// Open or close the list of the open room's files, or read more of it.
    ToggleRoomFiles,
    /// See the JSON a message came as.
    ViewSource,
    /// Ask again for the key of a message that will not decrypt.
    AskForKey,
    /// Show the name of a custom emoji or a sticker in its place, everywhere.
    HideEmoji,
    /// Show a message that is hidden for a word in it.
    UncoverMessage,
    /// Change the open room's name, topic or picture.
    EditRoom,
    /// Add, remove or choose the open room's addresses, or list it for anyone to find.
    ChangeAddresses,
    /// Make the open room a forum, where each message starts a post, or a chat again.
    SetForum,
    /// Choose which of a room's messages notify.
    SetRoomNotify,
    /// Add, remove or move a room of a space.
    ArrangeSpace,
    /// Make a space, which groups rooms.
    CreateSpace,
    /// Invite someone to the open room.
    InvitePerson,
    /// Let in or refuse someone who asked to join the open room.
    AnswerJoinRequest,
    /// Remove, ban or unban someone, or change their role in the open room.
    ModeratePerson,
    /// Put someone in a group of a room's people, or take them out.
    ChangeGroup,
    /// Open the packs of emoji and stickers of a room, to change them.
    OpenRoomPacks,
    /// Make one of those packs, change it or take it away.
    ChangePack,
    /// Ignore someone, or hear them again.
    IgnorePerson,
    /// Make someone a friend, or no longer one, from their card.
    SetFriend,
    /// See who the friends are, and which of them are around.
    OpenFriends,
    /// Let nothing someone writes notify, or let it again, from their card.
    MutePerson,
    /// Pick one's own presence, Do Not Disturb among them, from one's own card.
    SetPresence,
    /// Ask to be told when a person comes online, from their card.
    TellWhenOnline,
    // Sessions.
    /// List the account's sessions, everywhere it is signed in.
    ManageSessions,
    /// Say that a new sign-in to the account was one's own.
    AcceptSession,
    /// Change the name of one of the account's sessions.
    RenameSession,
    /// Sign another device in with a QR code that this window shows.
    LinkDevice,
    /// Sign another of the account's sessions out, after the list asks.
    EndSession,
    /// Open the homeserver's own page for the password and email, or to close the account.
    OpenServerPage,
    // Encryption.
    /// Start verifying this device or another user.
    StartVerification,
    /// Verify one of the account's other sessions from the list of them.
    VerifySession,
    /// Answer a verification step.
    AnswerVerification,
    /// Accept someone's changed identity without verifying it.
    AcceptIdentity,
    /// Set up recovery.
    SetUpRecovery,
    /// Restore from a recovery key.
    RestoreRecovery,
    /// Replace the recovery key with a new one.
    ChangeRecoveryKey,
    /// Check that the recovery key the user kept is the right one.
    CheckRecoveryKey,
    /// Put away the reminder to check the recovery key.
    PutOffKeyCheck,
    /// Save the room keys to a file behind a passphrase.
    ExportRoomKeys,
    /// Read room keys from a file another session or app saved.
    ImportRoomKeys,
    /// Give the account a new identity, after the card says what is lost.
    ResetIdentity,
    // App.
    /// Open the settings.
    OpenSettings,
    /// Change one setting.
    EditSetting,
    /// Lock Photon behind the PIN.
    LockApp,
    /// Type the PIN that unlocks Photon.
    UnlockApp,
    /// Set, replace or remove the PIN.
    ChangePin,
    /// Save the diagnostics file.
    SaveDiagnostics,
    /// Show the shortcuts card.
    ShowShortcuts,
}

/// A button, field or menu entry a GUI's tests can find, named by the GUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ControlId(&'static str);

impl ControlId {
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        self.0
    }
}

/// Where a GUI lets the user ask for an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WayIn {
    /// A chord from the core's keymap.
    Shortcut(KeyAction),
    /// A button or field.
    Control(ControlId),
    /// A menu and its entry.
    Menu(ControlId, ControlId),
    /// The GUI does not offer this; the string is a [`Reason::WHY`].
    Declined(&'static str),
}

impl WayIn {
    /// A decline for the given reason.
    #[must_use]
    pub const fn declined<R: Reason>() -> Self {
        Self::Declined(R::WHY)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::frontend::NotYetBuilt;

    #[test]
    fn every_action_has_a_distinct_name_and_is_listed_once() {
        let names: HashSet<_> = UserAction::ALL.iter().map(|a| a.name()).collect();
        assert_eq!(names.len(), UserAction::ALL.len());
        let unique: HashSet<_> = UserAction::ALL.iter().collect();
        assert_eq!(unique.len(), UserAction::ALL.len());
    }

    #[test]
    fn every_keymap_chord_has_an_action_of_the_same_name() {
        let names: HashSet<_> = UserAction::ALL.iter().map(|a| a.name()).collect();
        for chord in KeyAction::ALL {
            let name = format!("{chord:?}");
            // Keymap names that differ from the user-facing action are listed here.
            let want = match name.as_str() {
                "ShortcutsHelp" => "ShowShortcuts",
                "StartChat" => "StartDm",
                "Upload" => "AttachFile",
                "JoinOrLeaveCall" => "JoinOrLeaveCall",
                "DevicePicker" => "PickDevice",
                "QuickSwitcher" => "OpenSwitcher",
                "VerifyDevice" => "StartVerification",
                "Recovery" => "SetUpRecovery",
                "ToggleShareAudio" => "NextShareAudio",
                other => other,
            };
            assert!(names.contains(want), "no UserAction for {name} ({want})");
        }
    }

    #[test]
    fn a_decline_carries_the_reason_text() {
        assert_eq!(
            WayIn::declined::<NotYetBuilt>(),
            WayIn::Declined(NotYetBuilt::WHY)
        );
    }

    #[test]
    fn control_ids_compare_by_name() {
        assert_eq!(ControlId::new("a"), ControlId::new("a"));
        assert_ne!(ControlId::new("a"), ControlId::new("b"));
        assert_eq!(ControlId::new("a").name(), "a");
    }
}
