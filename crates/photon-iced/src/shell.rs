//! The iced application over any `PhotonCore`.
//!
//! The core publishes each area's view-model in an `Observable` and calls the UI wake hook
//! when one changes. The shell turns that hook into a [`Message::Woken`], copies every view-model
//! that moved into the [`IcedFrontend`], and `view()` draws what the frontend holds. A wake for
//! nothing but a video's new picture only hands the picture on (`shell/woken.rs`).

// One item per `use` line, not brace groups: rustfmt re-wraps a whole group when one name
// is added, so two lanes adding imports here used to collide. Add a line in sorted order.
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::time::Duration;

use photon_native::memory_in_call::MemoryInCall;
use photon_platform::ui_wake;
use iced::Element;
use iced::Size;
use iced::Subscription;
use iced::Task;
use iced::Widget as _;
use iced::time::Instant;
use iced::widget::text;
use iced::window;
use photon_api::DraftId;
use photon_api::EventId;
use photon_api::Millis;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::calls::Call;
use photon_api::calls::CallStatus;
use photon_api::calls::Idle;
use photon_api::calls::JoinFailed;
use photon_api::calls::Joined;
use photon_api::events::Event;
use photon_api::events::EventSink;
use photon_api::events::Surface;
use photon_api::frontend::ComposerView;
use photon_api::frontend::NotYetBuilt;
use photon_api::frontend::Reason;
use photon_api::image_packs::PackNotKept;
use photon_api::image_packs::StickerNotSent;
use photon_api::links::PermalinkFailed;
use photon_api::media::MediaKey;
use photon_api::media::SavedFile;
use photon_api::navigation::RailEntry;
use photon_api::navigation::RoomStep;
use photon_api::navigation::Visit;
use photon_api::profiles::PresenceChoice;
use photon_api::ringing::CallKind;
use photon_api::rooms::RoomRow;
use photon_api::rooms::RoomsFailure;
use photon_api::server_page::ServerPageFailed;
use photon_api::session::Session;
use photon_api::session::SessionSlot;
use photon_api::session::SignInFailed;
use photon_api::session::SignedIn;
use photon_api::session::SignedOut;
use photon_api::session::SignedOutAgain;
use photon_api::timeline::EDITS_LEFT;
use photon_api::timeline::TimelineError;
use photon_api::vault::VaultSlot;

use crate::IcedFrontend;
use crate::accounts::AccountsMsg;
use crate::alerts::Alerts;
use crate::app_lock::AppLockMsg;
use crate::attach::Attachments;
use crate::call_bar::BarMenu;
use crate::call_bar::CallBarMsg;
use crate::breakout::BreakoutMsg;
use crate::call_lock::CallLockMsg;
use crate::call_topic::CallTopicMsg;
use crate::cards::CardsMsg;
use crate::composer;
use crate::composer::ComposerMsg;
use crate::device_check::DeviceCheckMsg;
use crate::device_picker::DevicePickerMsg;
use crate::diagnostics::Diagnostics;
use crate::dialogs::DialogMsg;
use crate::direct_files::DirectFileMsg;
use crate::drag::DragMsg;
use crate::dialogs::NAME_FIELD;
use crate::dialogs::Request;
use crate::dialogs::USER_FIELD;
use crate::emoji_picker::EmojiPickerMsg;
use crate::commands::CommandMsg;
use crate::emoji_suggestions::EmojiSuggestionMsg;
use crate::encryption::EncryptionMsg;
use crate::encryption::EncryptionRequest;
use crate::events::Inbox;
use crate::explore::ExploreMsg;
use crate::export::ExportMsg;
use crate::image_viewer::ViewerMsg;
use crate::video_messages::VideoMsg;
use crate::video_recording::VideoRecordingMsg;
use crate::voice_messages::VoiceMessageMsg;
use crate::voice_recording::VoiceRecordingMsg;
use crate::image_viewer::viewer_key;
use crate::forum::ForumMsg;
use crate::forward::ForwardMsg;
use crate::identity_reset::IdentityResetMsg;
use crate::join::JoinMsg;
use crate::jump::JumpMsg;
use crate::jump_date::JumpDateMsg;
use crate::key_check::KeyCheckMsg;
use crate::keys::KeysMsg;
use crate::leave::LeaveMsg;
use crate::link_device::LinkMsg;
use crate::link_warning::LinkWarningMsg;
use crate::report::ReportMsg;
use crate::friends::FriendsMsg;
use crate::groups::GroupsMsg;
use crate::ring_ask::RingAskMsg;
use crate::ignore::IgnoreMsg;
use crate::moderation::ModerationMsg;
use crate::look;
use crate::media::FilesMsg;
use crate::mentions::MentionMsg;
use crate::menu::MenuMsg;
use crate::near_rows;
use crate::panels;
use crate::pack_editor::PackEditorMsg;
use crate::panels::GAP;
use crate::panels::PanelMsg;
use crate::past_calls::PastCallsMsg;
use crate::own_picture::OwnPictureMsg;
use crate::picture_edit::PictureEditMsg;
use crate::phone_sign_in::PhoneSignInMsg;
use crate::picture_menu::PictureCopies;
use crate::picture_menu::PictureMenuMsg;
use crate::picture_wakes;
use crate::pins::PinsMsg;
use crate::planned_calls::PlannedCallMsg;
use crate::polls::PollsMsg;
use crate::profile::ProfileMsg;
use crate::push_to_talk::TalkKeyMsg;
use crate::read_aloud::ReadAloudMsg;
use crate::room_info::RoomInfoMsg;
use crate::room_files::RoomFilesMsg;
use crate::room_filter::FilterMsg;
use crate::room_menu::RoomMenuMsg;
use crate::saved::SavedMsg;
use crate::saved_line;
use crate::search::SearchMsg;
use crate::selection::SelectionMsg;
use crate::send_files::At;
use crate::send_files::SendFilesMsg;
use crate::remind::RemindMsg;
use crate::send_later::SendLaterMsg;
use crate::sessions::SessionsMsg;
use crate::settings::SettingsMsg;
use crate::share::ShareMsg;
use crate::share_part::SharePartMsg;
use crate::share_picker::SharePickerMsg;
use crate::share_zoom::ZoomMsg;
use crate::share_zoom::zoom_key;
use crate::shortcuts::Pressed;
use crate::shortcuts::ShortcutsMsg;
use crate::sign_in::Field;
use crate::sign_in::FindServerMsg;
use crate::sign_out::SignOutMsg;
use crate::edits::EditsMsg;
use crate::source::SourceMsg;
use crate::space_folders::SpaceFoldersMsg;
use crate::space_rooms::SpaceRoomsMsg;
use crate::spelling::SpellingMsg;
use crate::spoken::SpokenMsg;
use crate::stage::StageMsg;
use crate::stage::VolumeChange;
use crate::suggestions::SuggestionKey;
use crate::switcher::SwitcherMsg;
use crate::text_file::TextFileMsg;
use crate::thread_list::ThreadListMsg;
use crate::thread_window::OwnWindow;
use crate::thread_window::ThreadWindowMsg;
use crate::timeline::TimelineMsg;
use crate::timeline::TimelineRequest;
use crate::transfers;
use crate::translations::TranslationMsg;
use crate::typed::TypedMsg;
use crate::unreadable::UnreadableMsg;
use crate::vault_gate::GateArea;
use crate::vault_gate::GateMsg;
use crate::watch::WatchMsg;
use crate::watch_together::TogetherMsg;
use photon_native::links::OpenExternal;
use photon_text::tr;

mod account_notify;
mod accounts;
mod addresses;
mod app_lock;
mod asked;
mod attach;
mod camera_effects;
mod close_room;
mod commands;
mod device_check;
mod diagnostics;
mod direct_files;
mod drag;
mod edits;
mod edit_message;
mod emoji_picker;
mod emoji_suggestions;
mod explore;
mod export;
mod find_server;
mod forum;
mod forward;
mod fullscreen;
mod hidden_emoji;
mod identity_reset;
mod idle;
use idle::IdleNews;
mod friends;
mod groups;
mod ignore;
mod join;
mod jump;
mod kept_drafts;
mod jump_date;
mod key_check;
mod keys;
mod leave;
mod link_device;
mod captions;
mod links;
mod members;
mod menu;
mod message_keys;
mod moderation;
mod on_phone;
mod own_picture;
mod pack_editor;
mod past_calls;
mod people;
mod picture_edit;
mod phone_sign_in;
mod picture_menu;
mod pictures;
mod pins;
mod planned_calls;
mod polls;
mod pop_out;
mod presence;
mod call_topic;
mod quote;
mod read_aloud;
mod ring_ask;
mod receipts;
mod refresh;
mod report;
mod call_link;
mod call_lock;
mod call_reactions;
mod breakout;
mod call_stage;
mod call_trust;
mod recording;
mod ring_in;
mod ringing;
mod removed;
mod room_files;
mod room_filter;
mod room_info;
mod room_menu;
mod room_window;
mod saved;
mod screen_control;
mod search;
mod selection;
mod send_files;
mod remind;
mod send_later;
mod server_page;
mod sessions;
mod share_camera;
mod share_sound;
mod share_part;
mod share_picker;
mod shortcuts;
mod side;
mod sign_out;
mod source;
mod space_folders;
mod space_rooms;
mod spelling;
mod spoken;
mod status_end;
mod suggestions;
mod switcher;
mod sync;
mod text_file;
mod text_shortcuts;
mod thread_list;
mod thread_window;
mod thread_window_lists;
mod translations;
mod typed;
mod uncover;
mod unread_from;
mod unreadable;
mod unsent;
mod visibility;
mod video_messages;
mod video_recording;
mod visits;
mod voice;
mod voice_messages;
mod voice_recording;
mod watch;
mod watch_together;
mod woken;
mod zoom;

pub use commands::COMPOSER_IN_USE;
pub use fullscreen::find_main;
pub use fullscreen::input_event;
pub use fullscreen::window_key;
pub use jump::MESSAGE_NOT_FOUND;
pub use kept_drafts::KeptDraftsMsg;
pub use links::LINK_NOT_OPENED;
pub use links::LINK_REFUSED;
pub use links::PERMALINK_FAILED;
pub use pins::PINS_NOT_CHANGED;
pub use unread_from::NOT_MARKED_UNREAD;
use refresh::Shown;
use sign_out::SignOutWait;
use zoom::zoom_key_pressed;

/// What the shell reacts to.
///
/// Variants stay in alphabetical order (clippy checks it), so lanes adding messages insert
/// at different lines instead of all appending at the end.
// Not `Eq`: the composer's editor actions carry pointer positions.
#[derive(Debug, Clone, PartialEq)]
#[deny(clippy::arbitrary_source_item_ordering)]
pub enum Message {
    /// Something about the accounts signed in on this device.
    Accounts(AccountsMsg),
    /// Join the call that rings in a room.
    AnswerCall(RoomId, CallKind),
    /// Join (`true`) or turn down the invite to a room.
    AnswerInvite(RoomId, bool),
    /// Something on the lock, or on the card that changes its PIN.
    AppLock(AppLockMsg),
    /// Something about the breakout rooms of the call.
    Breakout(BreakoutMsg),
    /// The chat's last call did not take place; call the other person now, for the same.
    CallBack(CallKind),
    /// Something in the call bar.
    CallBar(CallBarMsg),
    /// A join ended: the joined call, or the idle one back with the cause.
    CallJoined(Handoff<Result<Call<Joined>, JoinFailed>>),
    /// A leave ended, and the idle call is back.
    CallLeft(Handoff<Call<Idle>>),
    /// The call's lock: see [`CallLockMsg`].
    CallLock(CallLockMsg),
    /// Writing what the call is about.
    CallTopic(CallTopicMsg),
    /// Stop a single sign-on that waits on the browser.
    CancelSso,
    /// Something on the cards layer.
    Cards(CardsMsg),
    /// Close the member list.
    CloseMembers,
    /// Close the profile card.
    CloseProfile,
    /// The user asked a window to close, with its close button or the window manager.
    CloseRequested(window::Id),
    /// Something on the list a typed `/` opens, or the line about a command not done.
    Command(CommandMsg),
    /// Something in the composer.
    Composer(ComposerMsg),
    /// Copy a link to the call this device is in.
    CopyCallLink,
    /// Copy what someone is called on a game service, from their profile card.
    CopyGameName(Arc<str>),
    /// The core published something new.
    CoreChanged,
    /// Make a new account on the homeserver's own page.
    CreateAccount,
    /// Decline the call that rings in a room.
    DeclineCall(RoomId),
    /// Something on the device check before a call.
    DeviceCheck(DeviceCheckMsg),
    /// Something on the device picker.
    DevicePicker(DevicePickerMsg),
    /// Something in the create-room or start-chat dialog.
    Dialog(DialogMsg),
    /// The dialog's room or chat was made, or could not be.
    DialogDone(Result<RoomId, RoomsFailure>),
    /// Something on the cards of files handed straight to somebody.
    DirectFile(DirectFileMsg),
    /// Do not go back into the call Photon closed in.
    DismissCutOffCall,
    /// The user read about a room they were removed from.
    DismissRemoved(RoomId),
    /// A task ended with nothing to report.
    Done,
    /// A room or a space dragged into place.
    Drag(DragMsg),
    /// Something about how a message was edited.
    Edits(EditsMsg),
    /// Something on the emoji picker card.
    EmojiPicker(EmojiPickerMsg),
    /// Something on the list a typed `:name` opens.
    EmojiSuggestion(EmojiSuggestionMsg),
    /// Something on the encryption panel, or a core call it made that ended.
    Encryption(EncryptionMsg),
    /// Escape in a window: leaves full screen, or else is any other Escape.
    Escape(window::Id),
    /// Something on the card of public rooms.
    Explore(ExploreMsg),
    /// Something on the card that exports a chat.
    Export(ExportMsg),
    /// Saving a message's file, or a save that ended.
    Files(FilesMsg),
    /// Something about finding the homeserver to sign in to.
    FindServer(FindServerMsg),
    /// Tab: move keyboard focus to the next text field.
    FocusNext,
    /// Shift+Tab: move keyboard focus to the previous text field.
    FocusPrevious,
    /// Something about the open room as a forum.
    Forum(ForumMsg),
    /// Something about sending a message on to other rooms.
    Forward(ForwardMsg),
    /// Something about the friends.
    Friends(FriendsMsg),
    /// F11 in a window: its screen goes full screen, or leaves it.
    Fullscreen(window::Id),
    /// Something on the passphrase prompt, or a gate step that ended.
    Gate(GateMsg),
    /// Someone's groups in a room.
    Groups(GroupsMsg),
    /// Show the name of a custom emoji or a sticker in its place, everywhere.
    HideEmoji(MediaKey),
    /// Resetting the account's identity.
    IdentityReset(IdentityResetMsg),
    /// Something about who is ignored.
    Ignore(IgnoreMsg),
    /// The packs of custom emoji for this draft were read.
    ImagePacksRead(DraftId),
    /// The mouse or a key moved in a window, at this time: its hidden controls come back.
    Input(window::Id, Instant),
    /// An invite answer ended, or could not.
    InviteAnswered(Result<(), RoomsFailure>),
    /// Something about joining a room by its address.
    Join(JoinMsg),
    /// Something about going to one message, or back to the newest.
    Jump(JumpMsg),
    /// Something about going to a day in the open room.
    JumpDate(JumpDateMsg),
    /// The drafts of the last launch came back, or those of this one are to be kept.
    KeptDrafts(KeptDraftsMsg),
    /// Checking the recovery key, or the line that asks for it.
    KeyCheck(KeyCheckMsg),
    /// Changing the recovery key or exporting the room keys.
    Keys(KeysMsg),
    /// Something about leaving a room: its card, or a step that ended.
    Leave(LeaveMsg),
    /// Something on the card that signs another device in.
    LinkDevice(LinkMsg),
    /// Something about a link that is not what it says.
    LinkWarning(LinkWarningMsg),
    /// The window that was open before the shell, and its size.
    MainWindow(window::Id, Size),
    /// The homeserver took a mark that the open room is unread, or did not.
    MarkedUnread(bool),
    /// A refresh of the member list's presences ended: show it and start the next.
    MembersPresenceRefreshed,
    /// The member list's read ended; the core has published what it found.
    MembersRead,
    /// Something on the @mention picker.
    Mention(MentionMsg),
    /// Something about the small menus next to their buttons.
    Menu(MenuMsg),
    /// Something about the open card's person's place in the room.
    Moderation(ModerationMsg),
    /// Show the space above or below on the rail.
    MoveRail {
        down: bool,
    },
    /// Let nothing someone writes notify, or let it again.
    MutePerson { user: UserId, muted: bool },
    /// Open the open room's member list.
    OpenMembers,
    /// Open a person's profile card: their name was clicked.
    OpenProfile(UserId),
    /// The user picked a room.
    OpenRoom(RoomId),
    /// Something about one's own picture, on one's own profile card.
    OwnPicture(OwnPictureMsg),
    /// The window's size, the room list's handle, or the rooms drawer.
    /// Something about a room's packs of emoji and stickers.
    PackEditor(PackEditorMsg),
    /// Whether a pack is used in every room was kept, as this window asked where this draft is
    /// written, or was not.
    PackKept(At, DraftId, Result<(), PackNotKept>),
    Panels(PanelMsg),
    /// Something on the card of past calls.
    PastCalls(PastCallsMsg),
    /// The permalink asked for is made, to go on the clipboard, or it could not be.
    PermalinkMade(Result<Arc<str>, PermalinkFailed>),
    /// Something on the card that signs this window in with a phone.
    PhoneSignIn(PhoneSignInMsg),
    /// Something on the menu of a picture, or a picture on its way to the clipboard.
    PictureMenu(PictureMenuMsg),
    /// Something about pinned messages.
    Pins(PinsMsg),
    /// Something about a planned call.
    PlannedCall(PlannedCallMsg),
    /// An invitation to the game that runs, for the draft it was asked from; `None` when no
    /// game does.
    PlayInvite(DraftId, Option<String>),
    /// Something about polls.
    Polls(PollsMsg),
    /// A refresh of the open card's presence ended: show it and start the next.
    PresenceRefreshed,
    /// A key went down that a shortcut may use; the keymap says which, if any.
    Pressed(Pressed),
    /// Something on the profile editor, or a save it started that ended.
    Profile(ProfileMsg),
    /// The open profile card's fetch ended; the core has published what it found.
    ProfileFetched,
    /// Close the window and end the app.
    Quit,
    /// Something about reading a message aloud.
    ReadAloud(ReadAloudMsg),
    /// A failed read receipt may be due to go again.
    ReceiptDue,
    /// Something about reminders of messages.
    Remind(RemindMsg),
    /// Something about reporting a message.
    Report(ReportMsg),
    /// The restore of the saved session ended, signed in or not.
    Restored(Handoff<SessionSlot>),
    /// Something on the card that asks before a call rings someone.
    RingAsk(RingAskMsg),
    /// Ring this person into the call.
    RingPerson(UserId),
    /// Something on the open room's files page.
    RoomFiles(RoomFilesMsg),
    /// Something about which rooms the list shows.
    RoomFilter(FilterMsg),
    /// Something about the open room's panel.
    RoomInfo(RoomInfoMsg),
    /// The room list stream opened, or could not.
    RoomListStarted(Result<(), RoomsFailure>),
    /// Something on the menu of a room in the list.
    RoomMenu(RoomMenuMsg),
    /// A room finished opening, or could not.
    RoomOpened(Result<RoomId, RoomsFailure>),
    /// Something in the window that shows a whole room.
    RoomWindow(ThreadWindowMsg),
    /// The room's own window gained or lost the keyboard focus.
    RoomWindowFocused(bool),
    /// Write the diagnostics file now.
    SaveDiagnostics,
    /// Something about the messages saved for later.
    Saved(SavedMsg),
    /// Something in the message search.
    Search(SearchMsg),
    /// Something about picking several messages.
    Selection(SelectionMsg),
    /// Something about files to send.
    SendFiles(SendFilesMsg),
    /// Messages to send later.
    SendLater(SendLaterMsg),
    /// The homeserver said where its own account page is, or why it has none.
    ServerPageFound(Result<Arc<str>, ServerPageFailed>),
    /// Something on the list of the account's sessions.
    Sessions(SessionsMsg),
    /// Pick one's own presence from one's own card.
    SetPresence(PresenceChoice),
    /// Give the call a stage, or take it away.
    SetStage(bool),
    /// Something on the settings screen.
    Settings(SettingsMsg),
    /// Something on a share prompt.
    Share(ShareMsg),
    /// The card on which a part of the share is marked.
    SharePart(SharePartMsg),
    /// An answer to which screen or window to share.
    SharePicker(SharePickerMsg),
    /// Shift went down or up.
    ShiftHeld(bool),
    /// Something on the shortcuts card.
    Shortcuts(ShortcutsMsg),
    /// Show the rooms of a rail entry.
    ShowRailEntry(RailEntry),
    /// Text typed into a sign-in field.
    SignIn(Field, String),
    /// A sign-in ended, with the session it hands back.
    SignInFinished(Handoff<Result<Session<SignedIn>, SignInFailed>>),
    /// Something on the sign-out card, or its deadline.
    SignOut(SignOutMsg),
    /// A sign-out ended, and the signed-out session is back.
    SignedOut(Handoff<SignedOutAgain>),
    /// Something about a message's source.
    Source(SourceMsg),
    /// Something about the folders of spaces.
    SpaceFolders(SpaceFoldersMsg),
    /// The rooms of the space whose settings are open.
    SpaceRooms(SpaceRoomsMsg),
    /// Something about a misspelled word.
    Spelling(SpellingMsg),
    /// What a screen reader is told.
    Spoken(SpokenMsg),
    /// Something on the call stage: a tile or a person's volume menu.
    Stage(StageMsg),
    /// Open the room a step away from the open one, among the rooms the rail shows.
    StepRoom(RoomStep),
    /// A sticker sent from this window, where this draft goes, is on its way or is not.
    StickerSent(At, DraftId, Result<(), StickerNotSent>),
    /// Send the sign-in form to the core.
    SubmitSignIn,
    /// Sign in through the homeserver's single sign-on, in the user's browser.
    SubmitSso,
    /// A key the composer hands to its open suggestion list.
    Suggestion(SuggestionKey),
    /// The room switcher card.
    Switcher(SwitcherMsg),
    /// Whether the computer is set to light or dark windows.
    SystemTheme(iced::theme::Mode),
    /// A key that can be the push-to-talk key went down or up.
    TalkKey(TalkKeyMsg),
    /// Wait for a person to come online and be told, or stop waiting.
    TellWhenOnline { user: UserId, on: bool },
    /// Something about reading a text file.
    TextFile(TextFileMsg),
    /// Something about the list of the open room's threads.
    ThreadList(ThreadListMsg),
    /// Something about the thread that has a window of its own.
    ThreadWindow(ThreadWindowMsg),
    /// The window of the thread got the keyboard, or lost it.
    ThreadWindowFocused(bool),
    /// The clock moved on, to find out whether the mouse has rested long enough to hide.
    Tick(Instant),
    /// Something in the timeline.
    Timeline(TimelineMsg),
    /// A reaction or delete asked for ended, done or not; `failed` is the line to show if
    /// it failed.
    TimelineActed {
        failed: &'static str,
        result: Result<(), TimelineError>,
    },
    /// Something about the video shown to the call.
    Together(TogetherMsg),
    /// Something about a message in another language.
    Translation(TranslationMsg),
    /// Something typed or pasted while no text field had the focus.
    Typed(TypedMsg),
    /// Show a message that is hidden for a word in it.
    Uncover(EventId),
    /// Mark the open room unread from this message on.
    UnreadFrom(EventId),
    /// Something about a message that will not decrypt.
    Unreadable(UnreadableMsg),
    /// Something on the picture viewer.
    Video(VideoMsg),
    VideoRecording(VideoRecordingMsg),
    Viewer(ViewerMsg),
    /// The mouse's back or forward button, and the window it was pressed in.
    VisitButton(Visit, window::Id),
    /// Go back or forward through the rooms opened before.
    VisitRoom(Visit),
    VoiceMessage(VoiceMessageMsg),
    VoiceRecording(VoiceRecordingMsg),
    /// Something in the watch party around a watched screen.
    Watch(WatchMsg),
    /// A window is gone, closed by us or by the window system.
    WindowClosed(window::Id),
    /// The window gained (`true`) or lost keyboard focus.
    WindowFocused(bool),
    /// The core asked for a frame: it published something new, or a video has a new picture.
    Woken,
    /// A zoom key (Ctrl+=, Ctrl+−, Ctrl+0), before the shell knows whether a text field has it.
    ZoomKey(ZoomMsg),
    /// A zoom key no text field has: zoom the watched screen.
    ZoomWatched(ZoomMsg),
}

/// The focus move a key press asks for: Tab goes forward, Shift+Tab back. Any other key, or
/// Tab with another modifier held, asks for none.
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn tab_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    let Event::KeyPressed {
        key: Key::Named(Named::Tab),
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if modifiers == iced::keyboard::Modifiers::SHIFT {
        Some(Message::FocusPrevious)
    } else if modifiers.is_empty() {
        Some(Message::FocusNext)
    } else {
        None
    }
}

/// A value that is not `Clone`, carried in a message, which iced needs to be `Clone`. The
/// first `take` gets it; every clone shares the one slot.
#[derive(Debug)]
pub struct Handoff<T>(Arc<Mutex<Option<T>>>);

impl<T> Handoff<T> {
    pub fn new(value: T) -> Self {
        Self(Arc::new(Mutex::new(Some(value))))
    }

    /// The value, unless a clone of this handoff took it first.
    pub fn take(&self) -> Option<T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl<T> Clone for Handoff<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> PartialEq for Handoff<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Eq for Handoff<T> {}

/// The session the shell holds between core calls.
#[derive(Debug)]
enum Held {
    SignedOut(Session<SignedOut>),
    SignedIn(Session<SignedIn>),
    /// A core call has the session.
    Lent,
}

/// The iced app: one core and the GUI that shows it.
pub struct Shell<C> {
    core: Arc<C>,
    gui: IcedFrontend,
    session: Held,
    /// What a sign-out waiting on a call to end last heard from the core.
    sign_out: SignOutWait,
    /// The idle call a join starts from; `None` while a call is joined or a join or leave runs.
    idle: Option<Call<Idle>>,
    /// The call this window is in; `None` while not in one.
    joined: Option<Call<Joined>>,
    /// Logs the memory a call takes, for as long as it runs.
    memory_in_call: Option<MemoryInCall>,
    /// The room whose ringing call the user picked while another call was still in the way.
    answering: Option<(RoomId, CallKind)>,
    /// The user's own picture behind the panels; `None` for the night sky.
    background: Option<iced::widget::image::Handle>,
    /// The view-model versions the GUI last showed.
    shown: Shown,
    /// The look, in the accent the user chose.
    theme: iced::Theme,
    /// The computer is set to light windows, for a look that follows it.
    light_computer: bool,
    /// The passphrase prompt in front of the restore.
    gate: GateArea,
    /// The gate's token between steps.
    vault: Option<VaultSlot>,
    /// The signed-out session the gate guards until it opens.
    guarded: Option<Session<SignedOut>>,
    /// Where the core pushes its one-shot events.
    events: Arc<Inbox>,
    /// Whether the window has keyboard focus: read receipts go only while it has.
    focused: bool,
    /// Whether the person can read the open room, as the core was last told, if it was.
    told_read: Option<bool>,
    /// When a failed read receipt may go again, on [`now`]'s clock; `None` while none waits.
    receipt_due: Option<Millis>,
    /// A draft changed since the drafts were last kept.
    drafts_changed: bool,
    /// How long until a message to send later may be due; `None` while none waits.
    send_check: Option<std::time::Duration>,
    /// How long until a reminder may be due; `None` while none waits.
    remind_check: Option<std::time::Duration>,
    /// How long until a timeout the user gave someone may be over.
    timeout_check: Option<std::time::Duration>,
    /// The platform's notifier and sound player.
    alerts: Alerts,
    /// The message of a clicked notice, to go to once its room is open.
    going_to: Option<(RoomId, EventId)>,
    /// The thread to open once its room is.
    thread_to_open: Option<(RoomId, EventId)>,
    /// When a failed receipt of the room in its own window may go again.
    kept_receipt_due: Option<Millis>,
    /// The desktop's idle news, where the platform has it; see [`Shell::with_idle`].
    desktop_idle: Option<IdleNews>,
    /// The phone the app runs on; `None` on a desktop and in a page.
    phone: Option<crate::phone::Phone>,
    /// The way to the desktop's screen reader.
    reader: spoken::Reader,
    /// A line telling the user why the last thing they asked for did nothing.
    notice: Option<&'static str>,
    /// What the latest save of a file came to, such as "Saved notes.pdf to Downloads.", or
    /// of the diagnostics.
    file_notice: Option<String>,
    /// The file that was just saved, and the line that says so.
    saved: Option<(String, SavedFile)>,
    /// The lines "Save diagnostics" writes, and where.
    diagnostics: Diagnostics,
    /// Opens a link outside Photon; tests swap in one that only records.
    open_link: Arc<OpenExternal>,
    /// What was asked from outside the window; see [`Shell::with_asks`].
    outside: asked::Outside,
    /// Where pasted pictures and chosen files come from.
    attachments: Attachments,
    /// Puts pictures on the clipboard.
    picture_copies: PictureCopies,
}

impl<C: PhotonCore> Shell<C> {
    #[must_use]
    pub fn new(core: Arc<C>, session: Session<SignedOut>) -> Self {
        Self::holding(core, Held::SignedOut(session))
    }

    /// A shell that starts by restoring the saved session, and the task that does it. The
    /// shell holds no session until the restore ends, so a sign-in meanwhile is ignored.
    ///
    /// The restore waits behind the passphrase gate: where the build has one (the browser),
    /// the shell asks for the passphrase first; elsewhere the first check opens it at once.
    pub fn restoring(core: Arc<C>, session: Session<SignedOut>) -> (Self, Task<Message>) {
        let mut shell = Self::holding(core, Held::Lent);
        shell.guarded = Some(session);
        tracing::info!("checking the passphrase gate before restoring the saved session");
        let task = Task::perform(shell.core.probe(shell.core.gate()), stepped);
        (shell, task)
    }

    /// Take a passphrase-prompt message, and the gate step it starts.
    fn gate_message(&mut self, message: GateMsg) -> Task<Message> {
        match message {
            GateMsg::Typed(field, value) => {
                self.gate.edit(field, value);
                Task::none()
            }
            GateMsg::Repeat => iced::widget::operation::focus(crate::vault_gate::REPEAT_FIELD),
            GateMsg::Submit => match self.vault.take() {
                Some(VaultSlot::Asking(asking)) => {
                    let (passphrase, confirm) = self.gate.take();
                    tracing::info!("passphrase.submit");
                    Task::perform(self.core.submit(asking, passphrase, confirm), stepped)
                }
                other => self.keep_gate(other, "submit"),
            },
            GateMsg::Forget => match self.vault.take() {
                Some(VaultSlot::Asking(asking)) => {
                    tracing::info!("passphrase.forget");
                    Task::perform(self.core.forget_saved(asking), stepped)
                }
                other => self.keep_gate(other, "forget"),
            },
            GateMsg::Retry => match self.vault.take() {
                Some(VaultSlot::Unavailable(unavailable)) => {
                    tracing::info!("passphrase.retry");
                    let checking = self.core.retry(unavailable);
                    Task::perform(self.core.probe(checking), stepped)
                }
                other => self.keep_gate(other, "retry"),
            },
            GateMsg::Stepped(slot) => {
                let task = match slot.take() {
                    Some(VaultSlot::Open(open)) => {
                        if let Some(session) = self.guarded.take() {
                            tracing::info!("passphrase gate open; restoring the saved session");
                            Task::perform(self.core.opened(open, session), |slot| {
                                Message::Restored(Handoff::new(slot))
                            })
                        } else {
                            tracing::warn!("the gate opened with no session to restore");
                            Task::none()
                        }
                    }
                    Some(waiting) => {
                        self.vault = Some(waiting);
                        iced::widget::operation::focus(crate::vault_gate::PASSPHRASE_FIELD)
                    }
                    None => {
                        tracing::warn!("a gate step was delivered twice");
                        Task::none()
                    }
                };
                self.refresh();
                task
            }
        }
    }

    /// Put back a token that cannot take `step` now: a step is already running, or the
    /// gate is in another state.
    fn keep_gate(&mut self, slot: Option<VaultSlot>, step: &str) -> Task<Message> {
        tracing::debug!(step, "gate step ignored in this state");
        self.vault = slot;
        Task::none()
    }

    /// A shell over a core whose session another owner holds: it shows the core but cannot
    /// sign in.
    #[must_use]
    pub fn without_session(core: Arc<C>) -> Self {
        Self::holding(core, Held::Lent)
    }

    fn holding(core: Arc<C>, session: Held) -> Self {
        let events = Arc::new(Inbox::default());
        let sink: Arc<dyn EventSink> = Arc::<Inbox>::clone(&events);
        core.attach_events(sink);
        let mut shell = Self {
            idle: Some(core.idle_call()),
            joined: None,
            memory_in_call: None,
            answering: None,
            core,
            gui: IcedFrontend::new::<C>(),
            session,
            background: None,
            shown: Shown::default(),
            theme: crate::look::theme(),
            light_computer: false,
            sign_out: SignOutWait::default(),
            gate: GateArea::default(),
            vault: None,
            guarded: None,
            events,
            focused: true,
            told_read: None,
            receipt_due: None,
            drafts_changed: false,
            send_check: None,
            remind_check: None,
            timeout_check: None,
            alerts: Alerts::default(),
            going_to: None,
            thread_to_open: None,
            kept_receipt_due: None,
            desktop_idle: None,
            phone: None,
            reader: spoken::Reader::default(),
            notice: None,
            file_notice: None,
            saved: None,
            diagnostics: Diagnostics::default(),
            open_link: Arc::new(photon_native::links::open_external),
            outside: asked::Outside::default(),
            attachments: Attachments::default(),
            picture_copies: PictureCopies::default(),
        };
        shell.offer_quick_reactions();
        shell.refresh();
        shell
    }

    /// Start the panels from `prefs`, and call `saver` when they change.
    #[must_use]
    pub fn with_panel_prefs(
        mut self,
        prefs: panels::PanelPrefs,
        saver: panels::PrefsSaver,
    ) -> Self {
        self.gui.panels_area().with_prefs(prefs, Some(saver));
        self
    }

    /// The GUI, as the shell last filled it.
    pub const fn gui(&mut self) -> &mut IcedFrontend {
        &mut self.gui
    }

    /// Open links outside Photon through `open`, in place of the system browser.
    #[must_use]
    pub fn with_link_opener(mut self, open: Arc<OpenExternal>) -> Self {
        self.open_link = open;
        self
    }

    /// Read pasted pictures and choose files through `attachments`.
    #[must_use]
    pub fn with_attachments(mut self, attachments: Attachments) -> Self {
        self.attachments = attachments;
        self
    }

    /// Show notices and play sounds through the platform's `alerts`.
    #[must_use]
    pub fn with_alerts(mut self, alerts: Alerts) -> Self {
        self.alerts = alerts;
        self
    }

    /// Tell the core when the person goes idle or comes back, from `idle`, which gives the
    /// latest change since it was last asked (the desktop's idle watch).
    #[must_use]
    pub fn with_idle(mut self, idle: impl Fn() -> Option<bool> + Send + Sync + 'static) -> Self {
        self.desktop_idle = Some(Arc::new(idle));
        self
    }

    /// The core this shell shows.
    #[must_use]
    pub const fn core(&self) -> &Arc<C> {
        &self.core
    }

    /// One line per message, in the enum's alphabetical order; a message whose handling
    /// takes more than one call gets a method, which a new feature puts in its own file
    /// under `shell/`.
    #[allow(clippy::too_many_lines, reason = "one line for each message")]
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let done = match message {
            Message::Accounts(message) => self.accounts(message),
            Message::AnswerCall(room, kind) => self.answer_call(room, kind),
            Message::AnswerInvite(room, accept) => self.answer_invite(room, accept),
            Message::AppLock(message) => self.app_lock(message),
            Message::Breakout(message) => self.breakout(message),
            Message::CallBack(kind) => self.call_back(kind),
            Message::CallBar(message) => self.call_bar(message),
            Message::CallJoined(result) => self.call_joined(&result),
            Message::CallLeft(result) => self.call_left(&result),
            Message::CallLock(message) => {
                self.call_lock(&message);
                Task::none()
            }
            Message::CallTopic(message) => self.call_topic(message),
            Message::CancelSso => self.cancel_sso(),
            Message::Cards(CardsMsg::Dismiss) => self.dismiss_card(),
            Message::CloseMembers => self.members_changed(true),
            Message::CloseProfile => self.profile_changed(true),
            Message::CloseRequested(id) => self.close_requested(id),
            Message::Command(message) => self.command(message),
            Message::Composer(message) => self.compose(message),
            Message::CopyCallLink => self.copy_call_link(),
            Message::CopyGameName(name) => iced::clipboard::write(name.to_string()).discard(),
            Message::CoreChanged => self.core_changed(),
            Message::CreateAccount => self.submit_sso(true),
            Message::DeclineCall(room) => self.decline_call(&room),
            Message::DeviceCheck(message) => self.device_check(message),
            Message::DevicePicker(message) => self.device_picker(message),
            Message::Dialog(message) => self.dialog(message),
            Message::DialogDone(result) => self.dialog_done(result),
            Message::DirectFile(message) => self.direct_file(message),
            Message::DismissCutOffCall => self.dismiss_cut_off_call(),
            Message::DismissRemoved(room) => self.dismiss_removed(&room),
            Message::Done => Task::none(),
            Message::Drag(message) => self.drag(message),
            Message::Edits(message) => self.edits(message),
            Message::EmojiPicker(message) => self.pick_emoji(At::Main, message),
            Message::EmojiSuggestion(message) => self.emoji_suggestion(message),
            Message::Encryption(message) => self.encryption(message),
            Message::Escape(id) => self.escape(id),
            Message::Explore(message) => self.explore(message),
            Message::Export(message) => self.export(message),
            Message::Files(message) => self.save_from_menu(message),
            Message::FindServer(message) => self.find_server(message),
            Message::FocusNext => iced::advanced::widget::operate(near_rows::focus_next()).discard(),
            Message::FocusPrevious => iced::advanced::widget::operate(near_rows::focus_previous()).discard(),
            Message::Forum(message) => self.forum(message),
            Message::Forward(message) => self.forward(message),
            Message::Friends(message) => self.friends(message),
            Message::Fullscreen(id) => self.fullscreen_key(id),
            Message::Gate(message) => self.gate_message(message),
            Message::Groups(message) => self.groups(message),
            Message::HideEmoji(picture) => self.hide_emoji(&picture),
            Message::IdentityReset(message) => self.identity_reset(message),
            Message::Ignore(message) => self.ignore(message),
            Message::ImagePacksRead(draft) => self.image_packs_read(&draft),
            Message::Input(id, at) => self.input(id, at),
            Message::InviteAnswered(result) => self.invite_answered(&result),
            Message::Join(message) => self.join(message),
            Message::Jump(message) => self.jump(message),
            Message::JumpDate(message) => self.jump_date(message),
            Message::KeptDrafts(message) => self.kept_drafts(message),
            Message::KeyCheck(message) => self.key_check(message),
            Message::Keys(message) => self.keys(message),
            Message::Leave(message) => self.leave(message),
            Message::LinkDevice(message) => self.link_device(message),
            Message::LinkWarning(message) => self.link_warning(message),
            Message::MainWindow(id, size) => self.main_found(id, size),
            Message::MarkedUnread(taken) => self.marked_unread(taken),
            Message::MembersPresenceRefreshed => self.members_presence_refreshed(),
            Message::MembersRead => self.members_changed(false),
            Message::Mention(message) => self.pick_mention(message),
            Message::Menu(message) => self.menu(message),
            Message::Moderation(message) => self.moderate(message),
            Message::MoveRail { down } => self.move_rail(down),
            Message::MutePerson { user, muted } => self.mute_person(user, muted),
            Message::OpenMembers => self.toggle_members(),
            Message::OpenProfile(user) => self.open_profile(user),
            Message::OpenRoom(room) => self.pick_room(room),
            Message::OwnPicture(message) => self.own_picture(message),
            Message::PackEditor(message) => self.pack_editor(message),
            Message::PackKept(at, draft, kept) => self.pack_kept(at, draft, kept),
            Message::Panels(message) => self.panels(message),
            Message::PastCalls(message) => self.past_calls(message),
            Message::PermalinkMade(made) => self.permalink_made(made),
            Message::PhoneSignIn(message) => self.phone_sign_in(message),
            Message::PictureMenu(message) => self.picture_menu(message),
            Message::Pins(message) => self.pins(message),
            Message::PlannedCall(message) => self.planned_call(message),
            Message::PlayInvite(draft, invitation) => {
                self.write_play_invite(draft, invitation.as_deref())
            }
            Message::Polls(message) => self.polls(message),
            Message::PresenceRefreshed => self.presence_refreshed(),
            Message::Pressed(pressed) => self.shortcut(pressed),
            Message::Profile(message) => self.edit_profile(message),
            Message::ProfileFetched => self.profile_changed(false),
            Message::Quit => self.quit(),
            Message::ReadAloud(message) => self.read_aloud(&message),
            Message::ReceiptDue => {
                Task::batch([self.mark_read(), self.mark_kept_room_read()])
            }
            Message::Remind(message) => self.remind(message),
            Message::Report(message) => self.report(message),
            Message::Restored(slot) => self.restored(&slot),
            Message::RingAsk(message) => self.ring_ask(message),
            Message::RingPerson(user) => self.ring_person(user),
            Message::RoomFiles(message) => self.room_files(message),
            Message::RoomFilter(message) => self.room_filter(message),
            Message::RoomInfo(message) => self.room_info(message),
            Message::RoomListStarted(result) => self.room_list_started(&result),
            Message::RoomMenu(message) => self.room_menu(message),
            Message::RoomOpened(result) => self.room_opened(&result),
            Message::RoomWindow(message) => self.own_window(OwnWindow::Room, message),
            Message::RoomWindowFocused(focused) => self.room_window_focused(focused),
            Message::SaveDiagnostics => self.save_diagnostics(),
            Message::Saved(message) => self.saved(message),
            Message::Search(message) => self.search(message),
            Message::Selection(message) => self.selection(message),
            Message::SendFiles(message) => self.send_files(At::Main, message),
            Message::SendLater(message) => self.send_later(message),
            Message::ServerPageFound(found) => self.server_page_found(found),
            Message::Sessions(message) => self.sessions(message),
            Message::SetPresence(choice) => self.set_presence(choice),
            Message::SetStage(on) => self.set_stage(on),
            Message::Settings(message) => self.settings(message),
            Message::Share(message) => self.share(message),
            Message::SharePart(message) => self.share_part(message),
            Message::SharePicker(message) => self.share_picker(message),
            Message::ShiftHeld(held) => self.shift_held(held),
            Message::Shortcuts(message) => self.shortcuts(message),
            Message::ShowRailEntry(entry) => self.show_rail_entry(entry),
            Message::SignIn(field, value) => self.sign_in_typed(field, value),
            Message::SignInFinished(result) => self.sign_in_finished(&result),
            Message::SignOut(message) => self.sign_out(message),
            Message::SignedOut(result) => self.signed_out(&result),
            Message::Source(message) => self.source(message),
            Message::SpaceFolders(message) => self.space_folders(message),
            Message::SpaceRooms(message) => self.space_rooms(message),
            Message::Spelling(message) => self.spelling(message),
            // Telling of what is told would never end.
            Message::Spoken(message) => return self.spoken(message),
            Message::Stage(message) => self.stage(message),
            Message::StepRoom(step) => self.step_room(step),
            Message::StickerSent(at, draft, sent) => self.sticker_sent(at, &draft, sent),
            Message::SubmitSignIn => self.submit_sign_in(),
            Message::SubmitSso => self.submit_sso(false),
            Message::Suggestion(key) => self.suggestion(key),
            Message::Switcher(message) => self.switcher(message),
            Message::SystemTheme(mode) => self.system_theme(mode),
            Message::TalkKey(message) => self.talk_key(message),
            Message::TellWhenOnline { user, on } => self.tell_when_online(user, on),
            Message::TextFile(message) => self.text_file(message),
            Message::ThreadList(message) => self.thread_list(message),
            Message::ThreadWindow(message) => self.own_window(OwnWindow::Thread, message),
            Message::ThreadWindowFocused(focused) => self.thread_window_focused(focused),
            Message::Tick(at) => self.tick(at),
            Message::Timeline(message) => self.timeline_message(message),
            Message::TimelineActed { failed, result } => self.timeline_acted(failed, &result),
            Message::Together(message) => self.together(message),
            Message::Translation(message) => self.translation(message),
            Message::Typed(message) => self.typed(message),
            Message::Uncover(event) => self.uncover(&event),
            Message::UnreadFrom(event) => self.mark_unread_from(&event),
            Message::Unreadable(message) => self.unreadable(message),
            Message::Video(message) => self.video_message(message),
            Message::VideoRecording(message) => self.video_recording(message),
            Message::Viewer(message) => self.viewer(message),
            Message::VisitButton(visit, window) => self.visit_button(visit, window),
            Message::VisitRoom(visit) => self.visit_room(visit),
            Message::VoiceMessage(message) => self.voice_message(message),
            Message::VoiceRecording(message) => self.voice_recording(message),
            Message::Watch(message) => self.watch(message),
            Message::WindowClosed(id) => self.window_closed(id),
            Message::WindowFocused(focused) => self.window_focused(focused),
            Message::Woken => self.woken(),
            Message::ZoomKey(step) => zoom_key_pressed(step),
            Message::ZoomWatched(step) => self.zoom_watched(step),
        };
        let done = self.check_spelling(done);
        let done = self.follow_reading(done);
        self.tell_reader(done)
    }

    fn presence_refreshed(&mut self) -> Task<Message> {
        let _ = self.profile_changed(false);
        self.presence_refresh()
    }

    /// Show the rail entry above or below the shown one.
    fn move_rail(&mut self, down: bool) -> Task<Message> {
        self.core.move_rail(down);
        self.refresh();
        Task::none()
    }

    fn show_rail_entry(&mut self, entry: RailEntry) -> Task<Message> {
        self.core.show_rail_entry(entry);
        self.refresh();
        Task::none()
    }

    fn cancel_sso(&self) -> Task<Message> {
        tracing::info!("cancelling the sign-in");
        self.core.cancel_sign_in();
        Task::none()
    }

    fn sign_in_typed(&mut self, field: Field, value: String) -> Task<Message> {
        self.gui.sign_in_area().edit(field, value);
        Task::none()
    }

    fn sign_in_finished(
        &mut self,
        result: &Handoff<Result<Session<SignedIn>, SignInFailed>>,
    ) -> Task<Message> {
        self.gui.sign_in_area().set_sso_waiting(false);
        match result.take() {
            Some(Ok(session)) => {
                tracing::info!("signed in");
                return self.signed_in(session);
            }
            Some(Err(SignInFailed { session, failure })) => {
                tracing::info!(%failure, "sign-in failed");
                self.session = Held::SignedOut(session);
            }
            None => tracing::warn!("a sign-in result was delivered twice"),
        }
        self.refresh();
        Task::none()
    }

    fn restored(&mut self, slot: &Handoff<SessionSlot>) -> Task<Message> {
        match slot.take() {
            Some(SessionSlot::SignedIn(session)) => {
                tracing::info!("restored the saved session");
                let entered = self.signed_in(session);
                let room = self.gui.accounts.take_room();
                let opened = room.map_or_else(Task::none, |room| self.open_room(room));
                return Task::batch([entered, opened]);
            }
            Some(SessionSlot::SignedOut(session)) => {
                tracing::info!("no session restored; showing the sign-in form");
                self.session = Held::SignedOut(session);
            }
            None => tracing::warn!("a restore result was delivered twice"),
        }
        self.refresh();
        Task::none()
    }

    fn room_list_started(&mut self, result: &Result<(), RoomsFailure>) -> Task<Message> {
        match result {
            Ok(()) => tracing::info!("room list opened"),
            Err(failure) => tracing::warn!(%failure, "room list not opened"),
        }
        photon_native::memory::log_breakdown("room list opened");
        self.drain();
        self.refresh();
        Task::none()
    }

    fn room_opened(&mut self, result: &Result<RoomId, RoomsFailure>) -> Task<Message> {
        match result {
            Ok(room) => tracing::info!(%room, "room opened"),
            Err(failure) => tracing::warn!(%failure, "room not opened"),
        }
        self.drain();
        self.refresh();
        let going = result
            .as_ref()
            .map_or_else(|_| Task::none(), |room| self.go_on(room));
        Task::batch([self.load_pictures(), going])
    }

    /// A room picked in the list: the drawer closes on a narrow window, and the room opens. On a
    /// phone a call may have folded the chat away, which the pick asks for again.
    fn pick_room(&mut self, room: RoomId) -> Task<Message> {
        self.gui.panels_update(PanelMsg::RoomPicked);
        self.gui.call_area().close_bar_menu();
        if self.one_at_a_time() {
            self.gui.watch.update(WatchMsg::ShowChat);
        }
        self.raise_room(&room).unwrap_or_else(|| self.open_room(room))
    }

    fn panels(&mut self, message: PanelMsg) -> Task<Message> {
        self.gui.panels_update(message);
        self.sync_watching();
        Task::none()
    }

    fn settings(&mut self, message: SettingsMsg) -> Task<Message> {
        self.notice = None;
        let was_open = self.gui.settings_area().is_open();
        self.edit_setting(message);
        let opened = !was_open && self.gui.settings_area().is_open();
        let read = if opened {
            Task::batch([
                self.search_index(C::read_search_index),
                self.read_invite_block(),
                self.read_show_media(true),
            ])
        } else {
            Task::none()
        };
        Task::batch([read, self.take_events()])
    }

    fn timeline_acted(
        &mut self,
        failed: &'static str,
        result: &Result<(), TimelineError>,
    ) -> Task<Message> {
        if let Err(error) = result {
            tracing::warn!(%error, failed, "timeline action failed");
            self.notice = Some(failed);
        }
        Task::none()
    }

    /// Something on the encryption panel: pass it on, and copy the core in once a call ends.
    fn encryption(&mut self, message: EncryptionMsg) -> Task<Message> {
        let ended = matches!(
            message,
            EncryptionMsg::Finished | EncryptionMsg::SetUpFinished(_)
        );
        if message == EncryptionMsg::Toggle {
            self.close_keys_form();
            self.close_key_check();
        }
        if message == EncryptionMsg::KeyWrittenDown {
            // Best checked at once, while a slip costs nothing.
            self.gui.key_check.ask();
        }
        let closes = message == EncryptionMsg::Toggle && self.gui.encryption_area().is_open();
        let request = self.gui.encryption_area().update(message);
        if ended {
            self.drain();
            self.refresh();
        }
        let reread = if closes {
            self.reread_sessions()
        } else {
            Task::none()
        };
        Task::batch([self.encryption_call(request), reread])
    }

    /// The core published something: copy it in, go to the messages of clicked notices, and act
    /// on the core's events.
    fn core_changed(&mut self) -> Task<Message> {
        // Everything published before this point is copied below; a later change must wake
        // the shell again.
        ui_wake::frame_started();
        self.copy_core()
    }

    /// [`Self::core_changed`], once the wake that asked for it has been taken.
    fn copy_core(&mut self) -> Task<Message> {
        let ended = self.follow_session_end();
        self.drain();
        let ringing = self.poll_ringing();
        let reactions = self.poll_call_reactions();
        let trust = self.poll_call_trust();
        let restart = self.poll_sync();
        self.refresh();
        let check_sessions = self.alerts.take_new_session_clicked();
        let other_account = self.alerts.take_other_clicked();
        let mut tasks: Vec<_> = self
            .alerts
            .take_clicked()
            .into_iter()
            .map(|clicked| self.notice_pressed(&clicked))
            .collect();
        if check_sessions {
            tasks.push(self.sessions(SessionsMsg::Open));
        }
        if let Some((account, room)) = other_account {
            tasks.push(self.open_with(account, room));
        }
        tasks.push(ringing);
        tasks.push(reactions);
        tasks.push(trust);
        tasks.push(restart);
        tasks.push(ended);
        tasks.push(self.poll_account_notify());
        tasks.push(self.poll_other_accounts());
        tasks.push(self.take_events());
        tasks.push(self.follow_app_lock());
        tasks.push(self.go_on_copying());
        tasks.push(self.follow_asks());
        tasks.push(self.follow_idle());
        tasks.push(self.follow_reader());
        self.say_new_messages();
        tasks.push(self.follow_call_end());
        tasks.push(self.follow_invite());
        tasks.push(self.follow_link());
        tasks.push(self.follow_phone_sign_in());
        tasks.push(self.gui.call_area().close_dead_windows());
        tasks.push(self.close_dead_own_windows());
        tasks.push(self.follow_sign_out());
        tasks.push(self.mark_read());
        tasks.push(self.mark_kept_room_read());
        tasks.push(self.mark_threads_read());
        tasks.push(self.load_link_previews());
        tasks.push(self.load_pictures());
        tasks.push(self.place_line());
        tasks.push(self.land());
        Task::batch(tasks)
    }

    /// Take back the idle call a leave ended with.
    fn call_left(&mut self, result: &Handoff<Call<Idle>>) -> Task<Message> {
        if let Some(call) = result.take() {
            tracing::info!("left the call");
            self.memory_in_call = None;
            photon_native::memory::log_breakdown("left the call");
            photon_native::allocator::release_soon("released the call's memory");
            self.gui.device_picker_area().set_open(false);
            self.idle = Some(call);
        } else {
            tracing::warn!("a leave result was delivered twice");
        }
        self.refresh();
        Task::batch([
            self.answer_waiting(),
            self.gui.call_area().close_dead_windows(),
            self.follow_sign_out(),
        ])
    }

    /// Hold the call a join ended with, joined or handed back idle, and redraw.
    fn call_joined(&mut self, result: &Handoff<Result<Call<Joined>, JoinFailed>>) -> Task<Message> {
        match result.take() {
            Some(Ok(call)) => {
                tracing::info!(room = %call.room(), "joined the call");
                photon_native::memory::log_breakdown("joined the call");
                self.memory_in_call = Some(MemoryInCall::start());
                self.joined = Some(call);
            }
            Some(Err(JoinFailed { call, failure })) => {
                tracing::warn!(%failure, "call not joined");
                self.idle = Some(call);
            }
            None => tracing::warn!("a join result was delivered twice"),
        }
        self.drain();
        self.refresh();
        self.answer_waiting()
    }

    /// Do what a press in the call bar asks of the core.
    fn call_bar(&mut self, message: CallBarMsg) -> Task<Message> {
        let sheet_open = self.gui.call_area().bar_menu() == Some(BarMenu::More);
        if sheet_open && !matches!(message, CallBarMsg::Menu(_)) {
            self.gui.call_area().close_bar_menu();
        }
        match message {
            CallBarMsg::Join => return self.join_call(None),
            CallBarMsg::Start(kind) => return self.join_call(Some(kind)),
            CallBarMsg::Leave => return self.leave_call(),
            CallBarMsg::Background(pick) => return self.pick_background(pick),
            CallBarMsg::CloseMenu => {
                self.gui.call_area().close_bar_menu();
                return Task::none();
            }
            CallBarMsg::Menu(menu) => {
                self.gui.call_area().toggle_bar_menu(menu);
                self.list_share_cameras(menu);
                self.list_share_sounds(menu);
                return Task::none();
            }
            CallBarMsg::Profile(profile) => {
                self.gui.call_area().close_bar_menu();
                return self.pick_profile(profile);
            }
            CallBarMsg::ShareAll => return self.share_part(SharePartMsg::Send(None)),
            CallBarMsg::SharePart => return self.share_part(SharePartMsg::Open),
            CallBarMsg::ToggleShare => self.gui.call_area().close_bar_menu(),
            CallBarMsg::RaiseHand(raised) => return self.raise_hand(raised),
            CallBarMsg::ShareCamera(place) => {
                self.gui.call_area().close_bar_menu();
                self.share_camera(place);
                return Task::none();
            }
            CallBarMsg::ShareSound(place) => {
                self.gui.call_area().close_bar_menu();
                self.share_sound(place);
                return Task::none();
            }
            CallBarMsg::React(emoji) => {
                self.gui.call_area().close_bar_menu();
                return self.react_in_call(emoji);
            }
            CallBarMsg::SaveClip => self.core.save_clip(),
            CallBarMsg::Captions(on) => {
                self.show_captions_of_call(on);
                return Task::none();
            }
            CallBarMsg::Record(on) => return self.record_call(on),
            CallBarMsg::ForgetRecording => {
                self.core.forget_recording();
                self.refresh();
                return Task::none();
            }
            CallBarMsg::PlaySound(sound) => {
                let Some(call) = &self.joined else {
                    tracing::debug!(?sound, "sound ignored: no call is up");
                    return Task::none();
                };
                self.core.play_to_call(call, sound);
            }
            CallBarMsg::PushToTalk(on) => {
                self.gui.call_area().close_bar_menu();
                return self.set_push_to_talk(on);
            }
            CallBarMsg::ToggleMicrophone
            | CallBarMsg::DismissMuteAsk
            | CallBarMsg::TakeBackControl
            | CallBarMsg::ToggleDeafen
            | CallBarMsg::ToggleCamera
            | CallBarMsg::NextShareAudio
            | CallBarMsg::TogglePauseShare
            | CallBarMsg::ToggleFollowTab
            | CallBarMsg::ToggleObsShare => {}
        }
        self.call_control(&message);
        Task::none()
    }

    /// Do what a press on a control of the running call asks of the core.
    fn call_control(&self, message: &CallBarMsg) {
        let Some(call) = &self.joined else {
            tracing::debug!(?message, "call control ignored: no call is up");
            return;
        };
        let vm = self.core.call().snapshot();
        match message {
            CallBarMsg::ToggleMicrophone => {
                self.core
                    .set_microphone_muted(call, !vm.mute.microphone_muted);
            }
            CallBarMsg::DismissMuteAsk => self.core.dismiss_mute_asks(call),
            CallBarMsg::TakeBackControl => self.core.take_back_control(call),
            CallBarMsg::ToggleDeafen => self.core.set_deafened(call, !vm.mute.deafened),
            CallBarMsg::ToggleCamera => self.core.set_camera_on(call, !vm.mute.camera_on),
            CallBarMsg::ToggleShare => {
                if vm.local_share.is_some() {
                    self.core.stop_share(call);
                } else {
                    self.core.start_screen_share(call);
                }
            }
            CallBarMsg::TogglePauseShare => {
                let paused = vm
                    .local_share
                    .as_ref()
                    .is_some_and(|share| share.flow == photon_api::share::ShareFlow::Paused);
                self.core.set_share_paused(call, !paused);
            }
            CallBarMsg::NextShareAudio => self.core.next_share_audio(call),
            CallBarMsg::ToggleFollowTab => {
                let on = vm
                    .local_share
                    .as_ref()
                    .is_some_and(|share| share.follow_active_tab);
                self.core.set_follow_active_tab(call, !on);
            }
            CallBarMsg::ToggleObsShare => {
                if crate::call_bar::sharing_stream(&vm) {
                    self.core.stop_share(call);
                } else {
                    self.core.start_stream_share(call);
                }
            }
            CallBarMsg::Background(_)
            | CallBarMsg::Join
            | CallBarMsg::Leave
            | CallBarMsg::ShareAll
            | CallBarMsg::SharePart
            | CallBarMsg::CloseMenu
            | CallBarMsg::Menu(_)
            | CallBarMsg::RaiseHand(_)
            | CallBarMsg::Captions(_)
            | CallBarMsg::Record(_)
            | CallBarMsg::SaveClip
            | CallBarMsg::ForgetRecording
            | CallBarMsg::ShareCamera(_)
            | CallBarMsg::ShareSound(_)
            | CallBarMsg::React(_)
            | CallBarMsg::PlaySound(_)
            | CallBarMsg::Profile(_)
            | CallBarMsg::PushToTalk(_)
            | CallBarMsg::Start(_) => {}
        }
    }

    /// Watch or stop watching a person's share, if this shell is in a call.
    fn share(&self, message: ShareMsg) -> Task<Message> {
        let Some(call) = &self.joined else {
            tracing::debug!(?message, "share press ignored: not in a call");
            return Task::none();
        };
        match message {
            ShareMsg::Preview(user, on) => self.core.preview_share(call, &user, on),
            ShareMsg::Watch(user, watched) => self.core.watch_share(call, &user, watched),
        }
        Task::none()
    }

    /// Do what a press on the device picker asks.
    fn device_picker(&mut self, message: DevicePickerMsg) -> Task<Message> {
        match message {
            DevicePickerMsg::Open => self.open_device_picker(),
            DevicePickerMsg::Close => self.gui.device_picker_area().set_open(false),
            DevicePickerMsg::Choose(kind, device) => {
                if let Some(call) = &self.joined {
                    self.core.choose_device(call, kind, device);
                } else {
                    tracing::debug!("device choice ignored: no call is up");
                }
            }
        }
        Task::none()
    }

    /// Show the picker and have the core list the devices; with no call up there is nothing
    /// to pick for.
    fn open_device_picker(&mut self) {
        let Some(call) = &self.joined else {
            tracing::debug!("device picker ignored: no call is up");
            return;
        };
        self.core.list_devices(call);
        self.gui.call_area().close_bar_menu();
        self.gui.device_picker_area().set_open(true);
    }

    /// Join the call of the room on screen, if nobody is signed out and no call is held: as
    /// `kind`, else as what the call going on there is for. The devices are checked first,
    /// unless the user skips that.
    fn join_call(&mut self, kind: Option<CallKind>) -> Task<Message> {
        let (Held::SignedIn(_), Some(room)) = (&self.session, self.gui.open_room_id()) else {
            tracing::debug!("join ignored: nobody is signed in or no room is open");
            return Task::none();
        };
        let room = room.clone();
        let kind = kind.unwrap_or_else(|| {
            self.gui
                .call_room()
                .map_or(CallKind::Video, RoomRow::joins_as)
        });
        if self.idle.is_some() && self.core.open_device_check(&room, kind) {
            tracing::info!(%room, "checking the devices before joining the call");
            self.gui.device_check.rings(self.who_rings(&room));
            self.refresh();
            return Task::none();
        }
        self.join_or_ask(room, kind)
    }

    /// Join the call of `room` with the devices as they are.
    fn join_call_in(&mut self, room: RoomId, kind: CallKind) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("join ignored: nobody is signed in");
            return Task::none();
        };
        let Some(call) = self.idle.take() else {
            tracing::debug!(%room, "join ignored: a call is held or busy");
            return Task::none();
        };
        tracing::info!(%room, ?kind, "joining the call");
        let joined = Task::perform(self.core.join(session, call, room, kind), |result| {
            Message::CallJoined(Handoff::new(result))
        });
        self.refresh();
        joined
    }

    /// Give the call back once it ended by itself, so the next one can start.
    fn follow_call_end(&mut self) -> Task<Message> {
        if self.joined.is_some() && self.core.call().snapshot().status == CallStatus::Idle {
            return self.leave_call();
        }
        Task::none()
    }

    fn leave_call(&mut self) -> Task<Message> {
        let Some(call) = self.joined.take() else {
            tracing::debug!("leave ignored: no call is up");
            return Task::none();
        };
        tracing::info!("leaving the call");
        Task::perform(self.core.leave(call), |idle| {
            Message::CallLeft(Handoff::new(idle))
        })
    }

    /// Act on each event the core pushed since the last take.
    fn take_events(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        for event in self.events.take() {
            match event {
                Event::Copy(text) => {
                    tracing::info!(bytes = text.expose().len(), "copying to the clipboard");
                    tasks.push(iced::clipboard::write(text.expose().to_owned()).discard());
                }
                Event::Open(Surface::Recovery) => {
                    tracing::info!("opening the encryption panel for the recovery key");
                    let request = self.gui.encryption_area().open();
                    tasks.push(self.encryption_call(request));
                }
                Event::Open(Surface::Accounts) => {
                    tracing::info!("opening the card of accounts");
                    tasks.push(self.accounts(AccountsMsg::Open));
                }
                Event::Open(Surface::IgnoredPeople) => {
                    tracing::info!("opening the card of ignored people");
                    tasks.push(self.ignore(IgnoreMsg::Open));
                }
                Event::Open(Surface::DevicePicker) => {
                    tracing::info!("opening the device picker");
                    self.open_device_picker();
                }
                Event::Open(Surface::LinkDevice) => {
                    tracing::info!("opening the card that links a device");
                    tasks.push(self.link_device(LinkMsg::Start));
                }
                Event::Open(Surface::Pin(change)) => {
                    tracing::info!(?change, "opening the card for the PIN");
                    tasks.push(self.app_lock(AppLockMsg::Ask(change)));
                }
                Event::Open(Surface::Sessions) => {
                    tracing::info!("opening the list of sessions");
                    tasks.push(self.sessions(SessionsMsg::Open));
                }
                Event::Open(Surface::SignOut) => {
                    tracing::info!("opening the sign-out card");
                    self.core.ask_sign_out();
                    self.refresh();
                }
                Event::BlockInvites(block) => tasks.push(self.block_invites(block)),
                Event::OpenServerPage(what) => tasks.push(self.find_server_page(what)),
                Event::ShowMedia(choice) => tasks.push(self.set_show_media(choice)),
                Event::ClearSearchIndex => {
                    tasks.push(self.search_index(C::clear_search_index));
                }
                Event::ReadOlderMessages => tasks.push(self.index_messages()),
                Event::ShowWindow => tasks.push(self.bring_back()),
                Event::Quit => tasks.push(self.quit()),
                Event::SaveDiagnostics => tasks.push(self.save_diagnostics()),
                Event::NewSession(words) => self.alerts.notify_new_session(words),
                Event::Notify(notice) => self.alerts.notify(&notice, !self.is_covered()),
                Event::NotifyOther { account, notice } => {
                    self.alerts.notify_other(account, notice);
                }
                Event::PlaySound { sound, volume } => self.alerts.play(sound, volume),
                Event::Toast(words) => self.notice = Some(C::text(words)),
                Event::SignInFailed(_) => {
                    tracing::trace!("core event iced does not act on yet");
                }
            }
        }
        Task::batch(tasks)
    }

    /// Close what is open of the profile card, or on it; `None` when nothing is.
    fn dismiss_profile(&mut self) -> Option<Task<Message>> {
        let profile = self.gui.profile_area();
        if profile.ignore.is_open() {
            Some(self.ignore(IgnoreMsg::Close))
        } else if profile.is_editing() {
            let _ = self.gui.profile_area_mut().update(ProfileMsg::Cancel);
            Some(Task::none())
        } else if profile.moderation.is_asking() {
            Some(self.moderate(ModerationMsg::Drop))
        } else if profile.is_open() {
            Some(self.profile_changed(true))
        } else {
            let friends = profile.friends.is_open();
            friends.then(|| self.friends(FriendsMsg::Close))
        }
    }

    /// Close the top card, if one is open.
    #[allow(clippy::too_many_lines, reason = "one branch for each card")]
    fn dismiss_card(&mut self) -> Task<Message> {
        if self.gui.keymap.is_open() {
            return self.shortcuts(ShortcutsMsg::Toggle);
        } else if self.gui.sign_out.is_open() {
            return self.sign_out(SignOutMsg::Keep);
        } else if self.gui.switcher.is_open() {
            return self.close_switcher();
        } else if self.gui.device_check.is_open() {
            return self.device_check(DeviceCheckMsg::Cancel);
        } else if self.gui.share_picker.asked().is_some() {
            return self.share_picker(SharePickerMsg::Cancel);
        } else if crate::share_part::is_open(self.gui.call.vm()) {
            return self.share_part(SharePartMsg::Cancel);
        } else if self.gui.device_picker_area().is_open() {
            self.gui.device_picker_area().set_open(false);
        } else if self.gui.picture_edit.is_open() {
            return self.edit_picture(PictureEditMsg::Cancel);
        } else if self.gui.send_files.is_open() {
            return self.send_files(At::Main, SendFilesMsg::Cancel);
        } else if self.gui.leave.is_open() {
            return self.leave(LeaveMsg::Keep);
        } else if self.gui.ring_ask.is_open() {
            return self.ring_ask(RingAskMsg::Cancel);
        } else if self.gui.link_warning.is_open() {
            self.gui.link_warning.close();
        } else if self.gui.report.is_open() {
            return self.report(ReportMsg::Close);
        } else if self.gui.pack_editor.is_open() {
            return self.escape_packs();
        } else if self.gui.polls.is_open() {
            self.gui.polls.close();
        } else if self.gui.remind.opened().is_some() {
            self.gui.remind.close();
        } else if self.gui.planned_calls.is_open() {
            self.gui.planned_calls.close();
        } else if self.gui.send_later.is_open() {
            self.gui.send_later.close();
        } else if self.gui.forward.is_open() {
            return self.forward(ForwardMsg::Close);
        } else if self.gui.edits.is_open() {
            return self.edits(EditsMsg::Close);
        } else if self.gui.source.is_open() {
            return self.source(SourceMsg::Close);
        } else if self.gui.text_file.is_open() {
            return self.text_file(TextFileMsg::Close);
        } else if self.gui.space_folders.is_open() {
            self.gui.space_folders.set_open(false);
        } else if self.gui.join.is_open() {
            return self.join(JoinMsg::Cancel);
        } else if self.gui.export.is_open() {
            return self.export(ExportMsg::Close);
        } else if self.gui.jump_date.is_open() {
            return self.jump_date(JumpDateMsg::Close);
        } else if self.gui.past_calls.is_open() {
            self.gui.past_calls.close();
        } else if self.gui.explore.is_open() {
            return self.explore(ExploreMsg::Close);
        } else if self.gui.timeline_area().saved.is_open() {
            return self.saved(SavedMsg::Close);
        } else if self.gui.dialogs().is_open() {
            self.gui.dialogs_area().close();
        } else if self.gui.timeline.videos.enlarged().is_some() {
            self.gui.timeline_area().videos.close();
        } else if self.gui.viewer_open() {
            return self.viewer(ViewerMsg::Close);
        } else if self.gui.app_lock.is_open() {
            return self.app_lock(AppLockMsg::Close);
        } else if self.gui.identity_reset.is_open() {
            return self.identity_reset(IdentityResetMsg::Cancel);
        } else if self.gui.encryption_area().is_open() {
            return self.dismiss_encryption();
        } else if self.gui.room_info.is_space() {
            return self.room_info(RoomInfoMsg::Close);
        } else if self.gui.link_device.is_open() {
            return self.link_device(LinkMsg::Close);
        } else if self.gui.sessions.is_open() {
            return self.dismiss_sessions();
        } else if self.gui.accounts.is_open() {
            return self.accounts(AccountsMsg::Close);
        } else if let Some(task) = self.dismiss_profile() {
            return task;
        } else if self.gui.settings_area().is_open() {
            self.edit_setting(SettingsMsg::Toggle);
        } else if self.gui.emoji.is_open() {
            self.gui.emoji.close();
        } else if self.dismiss_menu() {
            // That closed it.
        } else if self.gui.call_area().bar_menu().is_some() {
            self.gui.call_area().close_bar_menu();
        } else if self.gui.room_list.is_picking_filter() {
            return self.dismiss_room_filter();
        } else if self.gui.room_list.menu().is_some() {
            return self.dismiss_room_menu();
        } else if self.gui.panels().drawer_open() {
            if self.list_is_the_page() {
                return self.back_out();
            }
            self.gui.panels_update(PanelMsg::CloseDrawer);
        } else if self.gui.timeline_area().delete_card().is_some() {
            let _ = self.gui.timeline_area().update(TimelineMsg::CancelDelete);
        } else if self.gui.timeline_area().selection.is_asking() {
            return self.selection(SelectionMsg::Keep);
        } else if self.gui.timeline_area().selection.is_on() {
            return self.selection(SelectionMsg::Stop);
        } else {
            return self.close_side().unwrap_or_else(|| self.back_out());
        }
        Task::none()
    }

    /// Close what the encryption panel asks, or the panel.
    fn dismiss_encryption(&mut self) -> Task<Message> {
        if self.gui.keys.asks() {
            self.keys(KeysMsg::Cancel)
        } else if self.gui.key_check.asks() {
            self.key_check(KeyCheckMsg::Cancel)
        } else {
            self.encryption(EncryptionMsg::Toggle)
        }
    }

    /// Hand a composer message to the composer, and what it changes to the core.
    fn compose(&mut self, message: ComposerMsg) -> Task<Message> {
        match message {
            ComposerMsg::Edit(action) => self.edit_composer(action),
            ComposerMsg::Send => self.send_composer(),
            ComposerMsg::CancelReply => {
                if let Some(draft) = self.gui.composer_area().draft().cloned() {
                    tracing::info!("cancelling the reply");
                    self.core.cancel_reply(&draft);
                    self.gui.composer_area().show_reply(None);
                    self.drafts_changed = true;
                }
                Task::none()
            }
            ComposerMsg::EditLast => self.edit_last(At::Main),
            ComposerMsg::CancelEdit => self.cancel_edit(At::Main),
            ComposerMsg::Edited {
                draft,
                text,
                event,
                result,
            } => self.edited(At::Main, &draft, &text, &event, result),
            ComposerMsg::Sent {
                draft,
                text,
                reply,
                attached,
                result,
            } => {
                match result {
                    Ok(()) => {
                        tracing::info!("message sent");
                        // Cleared only when nothing was written since it went.
                        if *self.core.draft(&draft).text == *text {
                            self.core.clear_draft(&draft);
                        }
                        if attached {
                            self.core.discard_attachment(&draft);
                        }
                        if let Some(answered) = &reply {
                            self.core.reply_sent(&draft, answered);
                            self.show_reply_of(&draft);
                        }
                    }
                    Err(ref error) => tracing::warn!(%error, "message not sent"),
                }
                let composer = self.gui.composer_area();
                composer.sent(result);
                composer.show_draft(&draft, &self.core.draft(&draft));
                self.typing()
            }
            ComposerMsg::Attach => self.choose_file(At::Main),
            ComposerMsg::Emoji => self.open_emoji_card(At::Main),
            ComposerMsg::Paste => self.paste(At::Main),
            ComposerMsg::PasteAny => self.paste_any(),
            ComposerMsg::Pasted(pasted) => self.pasted(At::Main, pasted),
            ComposerMsg::PastedNoText(why) => self.pasted_no_text(&why),
            ComposerMsg::EditPicture(message) => self.edit_picture(message),
            ComposerMsg::Screenshot => self.take_screenshot(),
            ComposerMsg::ScreenshotTaken { draft, taken } => self.screenshot_taken(&draft, taken),
            ComposerMsg::Quote { event, selected } => self.quote(&event, &selected),
            ComposerMsg::PasteAsText => self.paste_as_text(At::Main),
            ComposerMsg::RemoveAttachment => {
                self.remove_attachment(At::Main);
                Task::none()
            }
        }
    }

    /// Shift went down or up: Delete does not ask while it is held.
    fn shift_held(&mut self, held: bool) -> Task<Message> {
        self.gui.timeline_area().shift_held(held);
        self.gui.room_window.timeline.shift_held(held);
        self.gui.thread_window.timeline.shift_held(held);
        Task::none()
    }

    /// Apply an editor action, pass the change to the core's draft, and tell the core where
    /// the caret is, for the mention list.
    fn edit_composer(&mut self, action: iced::widget::text_editor::Action) -> Task<Message> {
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        if self.long_paste(At::Main, &draft, &action) {
            return Task::none();
        }
        let typed_colon = emoji_suggestions::types_colon(&action);
        let word_ends = text_shortcuts::ends_a_word(&action);
        self.gui.spelling.close();
        let edits = self.gui.composer_area().perform(action);
        self.apply_draft_edits(edits);
        if typed_colon {
            self.finish_emoji();
        }
        if word_ends {
            self.write_in_full();
        }
        self.suggest_commands();
        let suggested = self.suggest_emoji();
        let caret = self.gui.composer_area().caret();
        Task::batch([suggested, self.typing(), self.mention_caret(draft, caret)])
    }

    /// Hand `edits` of the shown draft to the core. A refused one shows the core's draft again.
    fn apply_draft_edits(&mut self, edits: Vec<photon_api::drafts::DraftEdit>) {
        let composer = self.gui.composer_area();
        let Some(draft) = composer.draft().cloned() else {
            return;
        };
        for edit in edits {
            if let Err(error) = self.core.edit_draft(&draft, edit) {
                // The editor and the draft disagree: the draft wins.
                tracing::warn!(%error, "composer edit refused; showing the draft again");
                composer.show_draft(&draft, &self.core.draft(&draft));
                break;
            }
        }
        for which in [OwnWindow::Room, OwnWindow::Thread] {
            let field = &mut self.gui.own_window(which).composer;
            field.follow(&draft, || self.core.draft(&draft));
        }
    }

    /// Send the open draft, if it holds anything and someone is signed in.
    fn send_composer(&mut self) -> Task<Message> {
        if let Some(editing) = self.gui.composer_area().editing().cloned() {
            return self.send_edit(At::Main, editing);
        }
        self.do_command().unwrap_or_else(|| self.send_written())
    }

    /// Send what the shown draft holds.
    fn send_written(&mut self) -> Task<Message> {
        self.gui.commands.close();
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        let text = self.core.draft(&draft).text;
        // The core lays out the draft: its picture first, then its text, which names the
        // message it answers.
        let Some(outgoing) = self.core.outgoing(&draft) else {
            return Task::none();
        };
        let thread_root = self.gui.timeline_area().thread_root().cloned();
        let attached = outgoing.file.is_some();
        let reply = match (&outgoing.message, &outgoing.file) {
            (Some(message), _) => message.in_reply_to.clone(),
            (None, Some(file)) => file.in_reply_to.clone(),
            (None, None) => None,
        };
        let file = outgoing.file.map(|mut file| {
            tracing::info!(bytes = file.bytes.len(), "sending the draft's attachment");
            file.thread_root.clone_from(&thread_root);
            self.core.send_file(session, file)
        });
        let message = outgoing.message.map(|mut message| {
            message.thread_root = thread_root;
            tracing::info!(mentions = message.mentions.len(), "sending a message");
            self.core.send(session, message)
        });
        self.gui.composer_area().sending();
        // What was sent shows among the newest messages, unless it is in the open thread.
        let latest = if self.gui.timeline_area().thread_root().is_none() {
            // A post just written shows, whatever its tag.
            self.gui.forum.show_tag(None);
            self.show_latest()
        } else {
            Task::none()
        };
        let sending = async move {
            if let Some(file) = file {
                file.await.map_err(|failed| failed.to_string())?;
            }
            if let Some(message) = message {
                message.await.map_err(|error| error.to_string())?;
            }
            Ok(())
        };
        let sent = Task::perform(sending, move |result| {
            Message::Composer(ComposerMsg::Sent {
                draft: draft.clone(),
                text: Arc::clone(&text),
                reply: reply.clone(),
                attached,
                result,
            })
        });
        Task::batch([sent, latest])
    }

    /// Tell the open room whether this account is typing, when the core says that is due.
    fn typing(&mut self) -> Task<Message> {
        if !matches!(self.session, Held::SignedIn(_)) {
            return Task::none();
        }
        self.drafts_changed = true;
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        self.notice_typing(&draft)
    }

    /// Tell the room of `draft` whether this account is typing, when that is due.
    fn notice_typing(&self, draft: &DraftId) -> Task<Message> {
        self.core
            .notice_typing(draft, now())
            .map_or_else(Task::none, |notice| Task::future(notice).discard())
    }

    /// Hand a timeline message to the timeline, and a reaction it hands back to the core.
    fn timeline_message(&mut self, message: TimelineMsg) -> Task<Message> {
        let played = self.gui.timeline_area().playing();
        match self.gui.timeline_area().update(message) {
            Some(request) => self.timeline_request(request),
            // The pointer came to an animated picture, or left it: nothing else asks for its
            // frames or drops them.
            None if self.gui.timeline_area().playing() != played => self.load_pictures(),
            None => Task::none(),
        }
    }

    /// Do what a message or its actions ask for.
    fn timeline_request(&mut self, request: TimelineRequest) -> Task<Message> {
        let (event, key) = match request {
            TimelineRequest::Emoji(keys) => {
                self.gui.near_emoji.came(&keys);
                return self.load_pictures();
            }
            TimelineRequest::Pictures => return self.picture_covered(),
            TimelineRequest::Reply { event, .. } => {
                let Some(draft) = self.gui.composer_area().draft().cloned() else {
                    return Task::none();
                };
                tracing::info!("replying to a message");
                let reply = self.core.reply_to(&draft, &event);
                self.gui.composer_area().show_reply(reply);
                self.drafts_changed = true;
                return Task::batch([
                    iced::widget::operation::focus(composer::FIELD_ID),
                    quote::selected(event),
                ]);
            }
            TimelineRequest::Edit { event, body, cap } => {
                return self.start_edit(At::Main, event, &body, cap);
            }
            TimelineRequest::Delete { event, cap, reason } => {
                let Held::SignedIn(session) = &self.session else {
                    tracing::debug!("delete ignored: nobody is signed in");
                    return Task::none();
                };
                self.notice = None;
                tracing::info!("deleting a message");
                let deleted = self.core.redact(session, &event, &cap, &reason);
                return Task::perform(deleted, |result| Message::TimelineActed {
                    failed: if result == Err(TimelineError::EditsLeft) {
                        tr(EDITS_LEFT)
                    } else {
                        tr!("Deleting the message failed. The log has details.")
                    },
                    result,
                });
            }
            TimelineRequest::OpenThread { root } => {
                let Held::SignedIn(session) = &self.session else {
                    tracing::debug!("thread ignored: nobody is signed in");
                    return Task::none();
                };
                if let Some(raised) = self.raise_thread(&root) {
                    return raised;
                }
                tracing::info!("opening a thread");
                // How it went shows in the core's thread view-model.
                return Task::future(self.core.open_thread(session, &root)).discard();
            }
            TimelineRequest::ShowPicture { key } => {
                self.core.show_picture(key);
                return self.picture_covered();
            }
            TimelineRequest::OpenLink { href } => return self.open_link(&href),
            TimelineRequest::CopyPermalink { room, event } => {
                return self.copy_permalink(&room, &event);
            }
            TimelineRequest::CopyText { text } => {
                return iced::clipboard::write(text.to_string()).discard();
            }
            TimelineRequest::PickEmoji { event } => return self.open_emoji_picker(At::Main, event),
            TimelineRequest::RetrySend { message } => return self.retry_send(&message),
            TimelineRequest::CancelSend { message } => return self.cancel_send(&message),
            TimelineRequest::DeleteUnsent { message } => {
                return self.delete_unsent(&message);
            }
            TimelineRequest::LoadOlder => return self.load_older(),
            TimelineRequest::Land => return self.land(),
            TimelineRequest::PlaceLine => return self.place_line(),
            TimelineRequest::JumpToLine => {
                return receipts::jump_to_line(self.gui.timeline_area().scroll_id());
            }
            TimelineRequest::CloseThread => {
                tracing::info!("closing the thread");
                self.core.close_thread();
                self.refresh();
                return Task::none();
            }
            TimelineRequest::React { event, key } => (event, key),
        };
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("reaction ignored: nobody is signed in");
            return Task::none();
        };
        self.notice = None;
        tracing::info!(%event, "toggling a reaction");
        let reacted = Task::perform(self.core.react(session, &event, &key), |result| {
            Message::TimelineActed {
                failed: tr!("Reacting to the message failed. The log has details."),
                result,
            }
        });
        self.core.emoji_used(&key);
        self.offer_quick_reactions();
        reacted
    }

    /// Hand a stage message to the call area, and play any volume it chose.
    fn stage(&mut self, message: StageMsg) -> Task<Message> {
        match message {
            StageMsg::Verify(user) => {
                // Closes the person's menu; it sets no volume.
                self.gui
                    .call_area()
                    .stage_update(StageMsg::Verify(user.clone()));
                return self.update(Message::Encryption(EncryptionMsg::VerifyChanged(user)));
            }
            StageMsg::PopOut(target) => return self.gui.call_area().pop_out(&target),
            StageMsg::PutBack(target) => return self.gui.call_area().put_back(&target),
            StageMsg::Fullscreen(target) => return self.gui.call_area().fullscreen(&target),
            StageMsg::Mark(target, line) => {
                if let Some(call) = &self.joined {
                    self.core.mark_share(call, &target, &line);
                }
                return Task::none();
            }
            StageMsg::Control(_)
            | StageMsg::LetControl(..)
            | StageMsg::Act(_)
            | StageMsg::LetGo => {
                self.control_screen(message);
                return Task::none();
            }
            StageMsg::RetryPaused(user, track) => {
                if let Some(call) = &self.joined {
                    self.core.retry_paused(call, &user, track);
                } else {
                    tracing::debug!(%user, "retry ignored: not in a call");
                }
                return Task::none();
            }
            StageMsg::LetSpeak(user, on) => return self.let_speak(&user, on),
            StageMsg::MoveTo(user, group) => return self.move_to_group(&user, group),
            StageMsg::HideReactions(user, hidden) => {
                self.core.hide_call_reactions(&user, hidden);
                return Task::none();
            }
            StageMsg::HearFirst(user, first) => {
                self.core.hear_first(&user, first);
                return Task::none();
            }
            StageMsg::CallWindow => return self.gui.call_area().toggle_call_window(),
            StageMsg::Focused(id) => return self.gui.call_area().free_call_window(id),
            StageMsg::AskToMute(ref user) => {
                if let Some(call) = &self.joined {
                    self.core.ask_to_mute(call, user);
                }
            }
            StageMsg::TakeOut(ref user) => {
                if self.gui.call_area().press_take_out()
                    && let Some(call) = &self.joined
                {
                    self.core.take_out(call, user);
                }
            }
            _ => {}
        }
        if let Some(change) = self.gui.call_area().stage_update(message) {
            self.apply_volume(&change);
        }
        self.sync_watching();
        Task::none()
    }

    /// Play a person at the volume the stage chose, if this shell is in a call.
    fn apply_volume(&self, change: &VolumeChange) {
        let Some(call) = &self.joined else {
            tracing::debug!(user = %change.user, "volume ignored: not in a call");
            return;
        };
        self.core
            .set_participant_volume(call, &change.user, change.volume);
    }

    /// Hand a settings-screen message to the screen, and any edit it makes to the core.
    fn edit_setting(&mut self, message: SettingsMsg) {
        let was_open = self.gui.settings_area().is_open();
        let edit = self.gui.settings_area().update(message);
        if !was_open && self.gui.settings_area().is_open() {
            self.core.settings_opened();
            self.gui.composer_area().spelling_changed();
        }
        let Some((page, row, edit)) = edit else {
            return;
        };
        if let Err(error) = self.core.edit_setting(page, row, edit) {
            tracing::warn!(page, row, %error, "settings edit refused");
            self.gui.settings_area().refused(error.to_string());
        }
        self.gui.composer_area().spelling_changed();
    }

    /// The composer's caret is at byte `caret` of draft `id`, whose text the core already
    /// holds. The picker follows that draft; the core works out the `@` being typed and, when a
    /// list opens, reads the room's members in the task returned.
    pub fn mention_caret(&mut self, id: DraftId, caret: usize) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let read = self.core.mention_caret(session, &id, caret);
        self.gui.mentions_area().bind(Some(id));
        self.shown.reshow_mentions();
        self.refresh();
        read.map_or_else(Task::none, |read| {
            Task::perform(read, |()| Message::CoreChanged)
        })
    }

    /// Hand a picker message to the picker, and any pick it makes to the core.
    fn pick_mention(&mut self, message: MentionMsg) -> Task<Message> {
        let Some((draft, target)) = self.gui.mentions_area().update(message) else {
            return Task::none();
        };
        if let Some(pick) = self.core.pick_mention(&draft, &target) {
            tracing::info!("mention picked");
            self.drafts_changed = true;
            self.gui.mentions_area().picked(pick);
            if let Some(pick) = self.gui.mentions_area().take_pick() {
                self.gui.composer_area().apply_pick(&pick);
            }
        } else {
            tracing::warn!("mention pick refused: the list changed under it");
        }
        self.refresh();
        // A click on a row, or Tab to it, took the focus; writing goes on in the field.
        iced::widget::operation::focus(composer::FIELD_ID)
    }

    /// Hold `session`, open the room list and read the encryption status.
    fn signed_in(&mut self, session: Session<SignedIn>) -> Task<Message> {
        let start = self.core.start_room_list(&session);
        self.session = Held::SignedIn(session);
        self.refresh();
        Task::batch([
            Task::perform(start, Message::RoomListStarted),
            self.read_account(),
            self.index_messages(),
            self.read_kept_drafts(),
            self.read_scheduled(),
            self.wait_status_end(),
        ])
    }

    /// Make the core call the encryption panel asked for, if someone is signed in.
    fn encryption_call(&self, request: Option<EncryptionRequest>) -> Task<Message> {
        let Some(request) = request else {
            return Task::none();
        };
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!(?request, "encryption call ignored: nobody is signed in");
            return Task::none();
        };
        let finished = |()| Message::Encryption(EncryptionMsg::Finished);
        let core = &self.core;
        match request {
            EncryptionRequest::Refresh => Task::perform(core.refresh_encryption(session), finished),
            EncryptionRequest::SetUp(passphrase) => {
                Task::perform(core.setup_recovery(session, passphrase), |result| {
                    let key = result
                        .inspect_err(|failure| tracing::info!(%failure, "set-up failed"))
                        .ok();
                    Message::Encryption(EncryptionMsg::SetUpFinished(Handoff::new(key)))
                })
            }
            EncryptionRequest::Copy(key) => {
                Task::perform(photon_native::clipboard::write_secret(key), |result| {
                    if let Err(error) = &result {
                        tracing::warn!(%error, "the new key was not copied");
                    }
                    Message::Encryption(EncryptionMsg::KeyCopied(result.is_ok()))
                })
            }
            EncryptionRequest::Restore(key) => {
                Task::perform(core.restore_recovery(session, key), |result| {
                    if let Err(failure) = result {
                        tracing::info!(%failure, "restore failed");
                    }
                    Message::Encryption(EncryptionMsg::Finished)
                })
            }
            EncryptionRequest::VerifyUser(person) => {
                Task::perform(core.verify_user(session, &person), finished)
            }
            EncryptionRequest::Verify(with) => {
                Task::perform(core.start_verification(session, with), finished)
            }
            EncryptionRequest::AcceptIdentity(user) => {
                Task::perform(core.accept_identity(session, &user), finished)
            }
            EncryptionRequest::Step(command) => {
                Task::perform(core.verification_step(session, command), finished)
            }
        }
    }

    /// Show `room`'s timeline now and ask the core to open it, which fills the timeline.
    fn open_room(&mut self, room: RoomId) -> Task<Message> {
        self.leave_place();
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!(%room, "room ignored: nobody is signed in");
            return Task::none();
        };
        self.going_to = None;
        self.thread_to_open = None;
        // The card a public room was picked from is done.
        self.core.close_explore();
        // An invite answer's failure belongs to the invite it was about.
        self.core.forget_invite_failure();
        // A picker open for the last room's message has nothing to react to here.
        self.gui.emoji.close();
        self.core.show_room(Some(room.as_str()));
        self.gui.show_open_room(room.clone());
        self.gui.forum.show_as_chat(None);
        tracing::info!(%room, "opening room");
        let opened = Task::perform(self.core.open_room(session, room), Message::RoomOpened);
        // Asked for at sign-in, when the homeserver may have been out of reach.
        let pictures = if self.core.show_media().snapshot().choice.is_none() {
            self.read_show_media(false)
        } else {
            Task::none()
        };
        Task::batch([
            opened,
            self.follow_side(),
            self.follow_pins(),
            self.follow_forum(),
            pictures,
        ])
    }

    /// Show the profile card as the core now has it, closing it first when `close` is set.
    fn profile_changed(&mut self, close: bool) -> Task<Message> {
        if close {
            self.core.close_profile();
            self.core.close_moderation();
            self.core.close_groups();
        }
        self.refresh();
        Task::none()
    }

    /// Open `user`'s card, from the open room if there is one, and run the fetch that fills it.
    fn open_profile(&mut self, user: UserId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!(%user, "profile ignored: nobody is signed in");
            return Task::none();
        };
        let room = self.core.timeline().snapshot().room.clone();
        tracing::info!(%user, "opening profile card");
        let fetch = self.core.open_profile(session, user.clone(), room.clone());
        self.core.close_moderation();
        self.core.close_groups();
        let groups = room.clone().map_or_else(Task::none, |room| {
            Task::perform(self.core.open_groups(session, room, user.clone()), |()| {
                Message::Groups(GroupsMsg::Done)
            })
        });
        let place = room.map_or_else(Task::none, |room| self.open_moderation(room, user));
        self.refresh();
        let fetch = fetch.map_or_else(Task::none, |fetch| {
            Task::perform(fetch, |()| Message::ProfileFetched)
        });
        Task::batch([
            fetch,
            place,
            groups,
            self.read_ignored(),
            self.read_friends(),
            self.presence_refresh(),
        ])
    }

    /// Fetch the open card's presence again after a while, so it stays fresh while the card
    /// is open. The core hands out one refresh at a time and none once the card closes, so
    /// at most one chain runs and it ends with the card.
    fn presence_refresh(&self) -> Task<Message> {
        self.core
            .presence_refresh()
            .map_or_else(Task::none, |refresh| {
                Task::perform(refresh, |()| Message::PresenceRefreshed)
            })
    }

    /// Hand `message` to the dialogs, open the one it asks for with its first field focused,
    /// and send the request it submits.
    fn dialog(&mut self, message: DialogMsg) -> Task<Message> {
        if !matches!(self.session, Held::SignedIn(_)) {
            tracing::debug!("dialog ignored: nobody is signed in");
            return Task::none();
        }
        let first_field = match message {
            DialogMsg::OpenCreateRoom | DialogMsg::OpenCreateSpace => {
                Some((NAME_FIELD, self.core.rooms().snapshot().create.busy))
            }
            DialogMsg::OpenStartDm => {
                Some((USER_FIELD, self.core.rooms().snapshot().start_dm.busy))
            }
            _ => None,
        };
        if let DialogMsg::SpaceMade(result) = message {
            return self.space_made(result.is_ok());
        }
        if let DialogMsg::User(typed) = &message {
            let typed = typed.clone();
            let _ = self.gui.dialogs_area().update(message);
            return self.find_people(&typed);
        }
        let adding = matches!(
            message,
            DialogMsg::AddPerson(_) | DialogMsg::PickPerson(_) | DialogMsg::Submit
        );
        let request = self.gui.dialogs_area().update(message);
        // The field is empty again once someone was added, ready for the next one.
        if adding && request.is_none() && self.gui.dialogs().user_id() == Some("") {
            return Task::batch([
                self.find_people(""),
                iced::widget::operation::focus(USER_FIELD),
            ]);
        }
        if let Some((field, busy)) = first_field {
            self.core.forget_people();
            // One search runs at a time, and the card's takes it over.
            self.gui.room_info.stop_inviting();
            self.refresh();
            // A request still running keeps its result, so the card shows how it ends.
            if !busy {
                self.core.forget_dialog_results();
            }
            return iced::widget::operation::focus(field);
        }
        let (Some(request), Held::SignedIn(session)) = (request, &self.session) else {
            return Task::none();
        };
        match request {
            Request::CreateRoom(room) => {
                tracing::info!("creating a room");
                Task::perform(self.core.create_room(session, room), Message::DialogDone)
            }
            Request::CreateSpace(space) => {
                tracing::info!("creating a space");
                Task::perform(self.core.create_space(session, space), |result| {
                    Message::Dialog(DialogMsg::SpaceMade(result))
                })
            }
            Request::StartDm(user_id) => {
                tracing::info!("starting a direct message");
                Task::perform(self.core.start_dm(session, user_id), Message::DialogDone)
            }
            Request::StartGroup(user_ids) => {
                tracing::info!(people = user_ids.len(), "starting a chat with several people");
                Task::perform(self.core.start_group_dm(session, user_ids), Message::DialogDone)
            }
        }
    }

    /// Show how making a space ended. The core turns the rail to one that was made.
    fn space_made(&mut self, made: bool) -> Task<Message> {
        if made {
            self.gui.dialogs_area().close();
        }
        self.drain();
        self.refresh();
        Task::none()
    }

    /// Show how the dialog's request ended; a made room or chat closes the card and opens.
    fn dialog_done(&mut self, result: Result<RoomId, RoomsFailure>) -> Task<Message> {
        self.drain();
        self.refresh();
        match result {
            Ok(room) => {
                tracing::info!(%room, "dialog done; opening its room");
                self.gui.dialogs_area().close();
                let keys = if self.gui.switcher.is_open() {
                    self.close_switcher()
                } else {
                    Task::none()
                };
                Task::batch([self.open_room(room), keys])
            }
            Err(failure) => {
                tracing::info!(%failure, "dialog request refused");
                Task::none()
            }
        }
    }

    /// Join or turn down the invite to `room`. The core ignores a second answer while one runs.
    fn answer_invite(&self, room: RoomId, accept: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!(%room, "invite answer ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(%room, accept, "answering invite");
        Task::perform(
            self.core.answer_invite(session, room, accept),
            Message::InviteAnswered,
        )
    }

    /// Show how an invite answer ended, and open the room it joined.
    fn invite_answered(&mut self, result: &Result<(), RoomsFailure>) -> Task<Message> {
        if let Err(failure) = result {
            tracing::warn!(%failure, "invite not answered");
        }
        self.drain();
        self.refresh();
        self.follow_invite()
    }

    /// Open the invited room in the card's place once the list shows it joined, whether the
    /// answer came from here or from another device.
    fn follow_invite(&mut self) -> Task<Message> {
        let area = self.gui.room_list_area();
        let joined = crate::invite::joined(area.rows(), area.state());
        joined.map_or_else(Task::none, |room| self.open_room(room))
    }

    /// Hand the form to the core, if nobody is signed in and no sign-in is running.
    fn submit_sign_in(&mut self) -> Task<Message> {
        let Held::SignedOut(session) = std::mem::replace(&mut self.session, Held::Lent) else {
            tracing::debug!("sign-in ignored: a session is signed in or busy");
            return Task::none();
        };
        let request = self.gui.sign_in_area().take_request();
        tracing::info!("signing in");
        Task::perform(self.core.sign_in_password(session, request), |result| {
            Message::SignInFinished(Handoff::new(result))
        })
    }

    /// Hand the homeserver to the core's single sign-on, to sign in or for a new account, under the same guard as a password
    /// sign-in. The core opens the browser and waits; the result is a `SignInFinished`.
    fn submit_sso(&mut self, create_account: bool) -> Task<Message> {
        let Held::SignedOut(session) = std::mem::replace(&mut self.session, Held::Lent) else {
            tracing::debug!("single sign-on ignored: a session is signed in or busy");
            return Task::none();
        };
        let request = self.gui.sign_in_area().sso_request(create_account);
        self.gui.sign_in_area().set_sso_waiting(true);
        tracing::info!(create_account, "signing in through single sign-on");
        Task::perform(self.core.sign_in_sso(session, request), |result| {
            Message::SignInFinished(Handoff::new(result))
        })
    }

    /// How large everything is drawn, on top of the display's own scale.
    #[must_use]
    pub fn scale_factor(&self) -> f32 {
        self.core.appearance().snapshot().scale()
    }

    /// The look and the accent the user chose.
    #[must_use]
    pub fn theme(&self) -> iced::Theme {
        self.theme.clone()
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        if self.is_covered() {
            // Not over the user's own picture, which may be nobody else's business.
            let behind = crate::backdrop::behind(None, look::has_sky(&self.theme));
            return iced::widget::stack![behind, self.cover()].boxed();
        }
        let mut lines: Vec<Element<'_, Message>> = Vec::new();
        // Signed in, the islands need no heading: the window's title names the app.
        if !matches!(self.session, Held::SignedIn(_)) {
            lines.push(crate::logo::view(self.gui.panels().is_low()));
        }
        if let Some(notice) = self.notice {
            lines.push(text(notice).boxed());
        }
        for file in self.core.downloads().snapshot().iter() {
            lines.push(transfers::download(file));
        }
        if let Some(notice) = &self.file_notice {
            // Another line may have taken its place, which is not about the file.
            let saved = self.saved.as_ref().filter(|(line, _)| line == notice);
            lines.push(saved_line::view(notice, saved.is_some()));
        }
        // Until the gate opens, the prompt is the whole window.
        if self.guarded.is_some() {
            lines.push(self.gate.view());
            let lines = iced::widget::Column::with_children(lines);
            return self.over_background(lines.spacing(GAP).padding(GAP).boxed());
        }
        // The lines come and go in one place of the widget tree, so none of them loses where the
        // lists below were scrolled to.
        let gap = if lines.is_empty() { 0.0 } else { GAP };
        let mut lines = iced::widget::Column::<Element<'_, Message>>::new()
            .push(
                iced::widget::container(iced::widget::Column::with_children(lines).spacing(GAP))
                    .padding(iced::Padding::default().bottom(gap))
                    .boxed(),
            )
            .push(self.gui.view())
            .padding(GAP);
        for area in self.gui.unbuilt() {
            lines = lines.push(text(format!("{area}: {}", tr(NotYetBuilt::WHY))).boxed());
        }
        self.over_background(lines.boxed())
    }

    /// `content` over the night sky, or the user's own picture.
    fn over_background<'a>(&self, content: Element<'a, Message>) -> Element<'a, Message> {
        let behind = crate::backdrop::behind(self.background.as_ref(), look::has_sky(&self.theme));
        iced::widget::stack![behind, content].boxed()
    }

    /// A message each time the core asks the UI to wake, and one for each Tab press. The room list and timeline need no
    /// timer: draining them leaves a waker that wakes the UI when the next batch arrives.
    pub fn subscription(&self) -> Subscription<Message> {
        if self.is_covered() {
            return self.covered_subscription();
        }
        // A focused text field keeps the keys it uses; Tab reaches the shell only when
        // no widget took it, which is when focus should move.
        let drag = if self.gui.panels().dragging() {
            iced::event::listen_with(panels::drag_event)
        } else {
            Subscription::none()
        };
        // The picture viewer owns the zoom keys while it is open, so a watched share
        // behind it keeps its zoom.
        let zoom = if self.gui.viewer_open() {
            iced::keyboard::listen().filter_map(viewer_key)
        } else {
            iced::keyboard::listen().filter_map(zoom_key)
        };
        let watch = self.watch_subscription();
        Subscription::batch([
            Subscription::run(core_wakes),
            iced::system::theme_changes().map(Message::SystemTheme),
            iced::keyboard::listen().filter_map(tab_key),
            iced::event::listen_with(window_key),
            self.back_subscription(),
            iced::event::listen_with(visits::mouse_button),
            iced::keyboard::listen().filter_map(crate::shortcuts::key_press),
            iced::keyboard::listen().filter_map(crate::shortcuts::shift_change),
            crate::sign_out::deadline(self.sign_out.wait),
            self.gui.timeline.videos.subscription(),
            if self.gui.switcher.is_open() {
                iced::event::listen_with(crate::switcher::key)
            } else {
                Subscription::none()
            },
            window::resize_events()
                .with(self.gui.call.windows().main())
                .filter_map(panels::resized),
            drag,
            if self.gui.is_dragging() {
                iced::event::listen_with(crate::drag::ended)
            } else {
                Subscription::none()
            },
            zoom,
            watch,
            window::close_requests().map(Message::CloseRequested),
            window::close_events().map(Message::WindowClosed),
            self.calm_subscription(),
            self.held_call_window(),
            self.focus_changes(),
            self.reader_subscription(),
            self.dropped_files(),
            iced::event::listen_with(crate::typed::key),
            self.receipt_retry(),
            self.drafts_due(),
            self.reminders_due(),
            self.timeouts_due(),
            self.scheduled_due(),
            self.talk_subscription(),
        ])
    }

    /// Take what the client has queued for the room list and the open room. Each feed found
    /// empty wakes the UI when its next batch arrives, so a freshly opened feed must be
    /// drained once to start that.
    fn drain(&self) {
        if let Held::SignedIn(session) = &self.session {
            self.core.poll_room_list(session);
            self.core.poll_encryption(session);
            self.core.pump();
        }
    }
}


/// A gate step's result as a message.
fn stepped(slot: VaultSlot) -> Message {
    Message::Gate(GateMsg::Stepped(Handoff::new(slot)))
}

impl<C: PhotonCore> Shell<C> {
    /// Point the composer at the draft of `room`, the open room, or of its open thread.
    fn point_composer(&mut self, room: Option<&RoomId>) {
        let Some(room) = room else {
            return;
        };
        let thread_root = self
            .gui
            .timeline_area()
            .thread_root()
            .map(ToString::to_string);
        let id = self
            .core
            .composer_draft_id(room.as_str(), thread_root.as_deref());
        let composer = self.gui.composer_area();
        if composer.draft() != Some(&id) {
            composer.point_at(&id, &self.core.draft(&id));
            self.show_reply_of(&id);
        }
    }

    /// Show the message draft `id` answers, as the core keeps it, when `id` is shown.
    fn show_reply_of(&mut self, id: &DraftId) {
        let reply = self.core.reply(id);
        for at in [At::Main, At::Window(OwnWindow::Room)] {
            let composer = self.composer_at(at);
            if composer.draft() == Some(id) {
                composer.show_reply(reply.clone());
            }
        }
    }
}

/// A monotonic clock for the core, in milliseconds since the first look.
fn now() -> Millis {
    Millis(u64::try_from(elapsed().as_millis()).unwrap_or(u64::MAX))
}

/// A monotonic clock for the core: the time since the first look.
fn elapsed() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

/// The core's wake requests as messages. The hook is global, so one shell owns it at a time.
fn core_wakes() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(1, async |sender| {
        let sender = Mutex::new(sender);
        ui_wake::install(move || {
            if ui_wake::only_pictures() && picture_wakes::wake() {
                return;
            }
            // A full channel already holds a wake that will copy this change too.
            let _ = sender
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .try_send(Message::Woken);
        });
        std::future::pending::<()>().await;
    })
}

#[cfg(test)]
mod tests {
    use super::Duration;
    use super::elapsed;

    #[test]
    fn the_clock_moves_on() {
        let before = elapsed();
        std::thread::sleep(Duration::from_millis(5));
        assert!(elapsed() > before);
    }

    /// `update` keeps one arm per message in the enum's alphabetical order (clippy checks the
    /// enum), so lanes that add messages insert at different lines.
    #[test]
    fn update_arms_stay_in_alphabetical_order() {
        let update = include_str!("shell.rs")
            .split("pub fn update(")
            .nth(1)
            .and_then(|rest| rest.split("\n    }\n").next())
            .unwrap_or_default();
        let arms: Vec<&str> = update
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("Message::"))
            .filter_map(|arm| arm.split(|c: char| !c.is_alphanumeric()).next())
            .collect();
        let mut sorted = arms.clone();
        sorted.sort_unstable();
        assert!(arms.len() > 10, "{arms:?}");
        assert_eq!(arms, sorted);
    }
}
