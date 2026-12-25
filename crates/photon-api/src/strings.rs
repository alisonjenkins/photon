//! The words the GUIs put on screen (spec 016, FR-025).
//!
//! Every static label, caption and status line a moved area shows has a [`MessageId`]. The
//! core owns the one table that turns an id into text, so a GUI never keeps its own copy and a
//! translation later replaces one table, not every view. Text built from values (counts,
//! names, sizes) is not here yet.

/// One piece of on-screen text. Grouped by the area that shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageId {
    // Sign-in form
    /// "Sign in to Matrix"
    SignInTitle,
    /// "Server"
    SignInServer,
    /// "User name"
    SignInUserName,
    /// "Password"
    SignInPassword,
    /// "Sign in"
    SignInButton,
    /// "Sign in with SSO"
    SignInWithSso,

    // Room list
    /// "People"
    RailPeople,
    /// "Home"
    RailHome,
    /// "No direct messages yet."
    NoDirectMessages,
    /// "No rooms yet."
    NoRooms,
    /// "Every room is in a space."
    EveryRoomInASpace,
    /// "No rooms you have joined in this space."
    NoRoomsInSpace,
    /// "No rooms here match the filter."
    NoRoomsInFilter,
    /// "Loading rooms..."
    LoadingRooms,

    // Timeline
    /// "Thread"
    ThreadHeading,
    /// "You are invited to join this room."
    InviteNotice,
    /// "Choose a room to read it."
    ChooseARoom,
    /// "No messages yet."
    NoMessages,
    /// "Loading messages..."
    LoadingMessages,
    /// "Opening the thread failed. The log has details."
    ThreadOpenFailed,
    /// "Loading the thread..."
    LoadingThread,
    /// "Attach"
    Attach,
    /// "Back"
    Back,
    /// "Accept"
    AcceptInvite,
    /// "Decline"
    DeclineInvite,
    /// "Joining…"
    JoiningInvite,
    /// "Declining…"
    DecliningInvite,
    /// "Image not available"
    ImageUnavailable,
    /// "Reply"
    Reply,
    /// "Copy"
    Copy,
    /// "Copy link"
    CopyLink,
    /// "Save"
    SaveFile,
    /// "Open"
    OpenFile,
    /// "Edit"
    Edit,
    /// "Delete"
    Delete,
    /// "Join"
    JoinCallPill,
    /// "Hide"
    HideNotices,
    /// "Show"
    ShowNotices,
    /// "New messages"
    NewMessages,

    // Composer
    /// "Sending..."
    Sending,
    /// "Reply in thread"
    ReplyInThread,

    // Encryption (recovery)
    /// "Set up key backup"
    SetUpBackup,
    /// "Restore from recovery key"
    RestoreFromKey,
    /// "Copy key"
    CopyKey,
    /// Why a session that is not verified is not given a recovery key.
    VerifyBeforeSetUp,
    /// "I have written the key down"
    KeyWrittenDown,
    /// "Close"
    Close,
    /// "Save your new recovery key"
    SaveNewKeyHeadline,
    /// "Setting up key backup"
    SettingUpHeadline,
    /// "Restoring your keys"
    RestoringHeadline,
    /// "Checking your encryption"
    CheckingHeadline,
    /// "Recovery key"
    RecoveryKeyHeadline,
    /// "Protect your message history"
    ProtectHistoryHeadline,
    /// "Unlock your message history"
    UnlockHistoryHeadline,
    /// "Your keys are backed up"
    BackedUpHeadline,
    /// "Recovery key: checking."
    RecoveryChecking,
    /// "Recovery key: not set up."
    RecoveryNotSetUp,
    /// "Recovery key: set up, but this device lacks the keys. Type your recovery key or passphrase to restore them."
    RecoveryIncomplete,
    /// "Recovery key: set up, and this device has the keys."
    RecoveryEnabled,
    /// "Older messages: checking."
    OlderChecking,
    /// "Older messages can be read."
    OlderReadable,
    /// "Older messages need your recovery key."
    OlderNeedKey,
    /// "Older messages are unavailable: there is no recovery key or backup for them. New messages are not affected."
    OlderUnavailable,
    /// "Checking your encryption status..."
    CheckingStatus,
    /// "Setting up the key backup..."
    SettingUpBackup,
    /// "Restoring keys..."
    RestoringKeys,
    /// "Keys restored."
    KeysRestored,
    /// "Your new recovery key is below. Write it down now: it is shown only once."
    NewKeyBelow,
    /// "ENCRYPTION"
    EncryptionEyebrow,
    /// "Up and Down choose, Enter picks, Tab moves on, Ctrl+Alt+Shift+R closes."
    RecoveryHint,
    /// "Recovery key or passphrase"
    KeyOrPassphrase,
    /// "Passphrase (optional)"
    PassphraseOptional,

    // Call bar
    /// "Mic on"
    MicOn,
    /// "Mic off"
    MicOff,
    /// "Camera on"
    CameraOn,
    /// "Camera off"
    CameraOff,
    /// "Photon is not allowed to use your camera."
    CameraNotAllowed,
    /// "Your camera was not found. Check that it is plugged in."
    CameraNotFound,
    /// "Your camera is in use by another app."
    CameraInUse,
    /// "Photon cannot use cameras on this system."
    CameraUnsupported,
    /// "Your camera did not start. Check that it is plugged in and switched on."
    CameraDidNotStart,
    /// "Your camera could not be sent to the call."
    CameraNotSent,
    /// "Photon is not allowed to use your microphone."
    MicrophoneNotAllowed,
    /// "Your microphone was not found. Check that it is plugged in."
    MicrophoneNotFound,
    /// "Your microphone is in use by another app."
    MicrophoneInUse,
    /// "Photon cannot use microphones on this system."
    MicrophoneUnsupported,
    /// "Your microphone did not start. Check that it is plugged in and switched on."
    MicrophoneDidNotStart,
    /// "Sharing"
    Sharing,
    /// "Share screen"
    ShareScreen,
    /// "Waiting for OBS"
    WaitingForObs,
    /// "OBS, re-encoding"
    ObsReencoding,
    /// "Sharing OBS"
    SharingObs,
    /// "Share OBS"
    ShareObs,
    /// "Audio on"
    ShareAudioOn,
    /// "Audio off"
    ShareAudioOff,
    /// "Following tab"
    FollowingTab,
    /// "Follow tab"
    FollowTab,
    /// "Leave"
    Leave,
    /// "Back to call"
    BackToCall,
    /// "Start call"
    StartCall,
    /// "Join call"
    JoinCall,

    // Start-up
    /// "No usable graphics adapter was found"
    NoGpuAdapter,
    /// What to check when no graphics adapter is usable, one idea per line.
    NoGpuAdapterHelp,
    /// Why the call ended: somebody who may do so took this user out.
    TakenOutOfCall,
    /// A host let this user speak on the stage of the call.
    MaySpeakNow,
    /// Why the microphone, the camera or a share does not start in a call with a stage.
    OnlySpeakersOnStage,
    /// The room did not take a change of the stage.
    StageNotChanged,
    /// A host put this user in a breakout room.
    InAGroupNow,
    /// This user is no longer in the breakout room they were in.
    GroupChanged,
    /// The room did not take a change of the breakout rooms.
    GroupsNotChanged,
}

impl MessageId {
    /// Every id, in declaration order.
    pub const ALL: [Self; 110] = [
        Self::SignInTitle,
        Self::SignInServer,
        Self::SignInUserName,
        Self::SignInPassword,
        Self::SignInButton,
        Self::SignInWithSso,
        Self::RailPeople,
        Self::RailHome,
        Self::NoDirectMessages,
        Self::NoRooms,
        Self::EveryRoomInASpace,
        Self::NoRoomsInSpace,
        Self::NoRoomsInFilter,
        Self::LoadingRooms,
        Self::ThreadHeading,
        Self::InviteNotice,
        Self::ChooseARoom,
        Self::NoMessages,
        Self::LoadingMessages,
        Self::ThreadOpenFailed,
        Self::LoadingThread,
        Self::Attach,
        Self::Back,
        Self::AcceptInvite,
        Self::DeclineInvite,
        Self::JoiningInvite,
        Self::DecliningInvite,
        Self::ImageUnavailable,
        Self::Reply,
        Self::Copy,
        Self::CopyLink,
        Self::SaveFile,
        Self::OpenFile,
        Self::Edit,
        Self::Delete,
        Self::JoinCallPill,
        Self::HideNotices,
        Self::ShowNotices,
        Self::NewMessages,
        Self::Sending,
        Self::ReplyInThread,
        Self::SetUpBackup,
        Self::RestoreFromKey,
        Self::CopyKey,
        Self::VerifyBeforeSetUp,
        Self::KeyWrittenDown,
        Self::Close,
        Self::SaveNewKeyHeadline,
        Self::SettingUpHeadline,
        Self::RestoringHeadline,
        Self::CheckingHeadline,
        Self::RecoveryKeyHeadline,
        Self::ProtectHistoryHeadline,
        Self::UnlockHistoryHeadline,
        Self::BackedUpHeadline,
        Self::RecoveryChecking,
        Self::RecoveryNotSetUp,
        Self::RecoveryIncomplete,
        Self::RecoveryEnabled,
        Self::OlderChecking,
        Self::OlderReadable,
        Self::OlderNeedKey,
        Self::OlderUnavailable,
        Self::CheckingStatus,
        Self::SettingUpBackup,
        Self::RestoringKeys,
        Self::KeysRestored,
        Self::NewKeyBelow,
        Self::EncryptionEyebrow,
        Self::RecoveryHint,
        Self::KeyOrPassphrase,
        Self::PassphraseOptional,
        Self::MicOn,
        Self::MicOff,
        Self::CameraOn,
        Self::CameraOff,
        Self::CameraNotAllowed,
        Self::CameraNotFound,
        Self::CameraInUse,
        Self::CameraUnsupported,
        Self::CameraDidNotStart,
        Self::CameraNotSent,
        Self::MicrophoneNotAllowed,
        Self::MicrophoneNotFound,
        Self::MicrophoneInUse,
        Self::MicrophoneUnsupported,
        Self::MicrophoneDidNotStart,
        Self::Sharing,
        Self::ShareScreen,
        Self::WaitingForObs,
        Self::ObsReencoding,
        Self::SharingObs,
        Self::ShareObs,
        Self::ShareAudioOn,
        Self::ShareAudioOff,
        Self::FollowingTab,
        Self::FollowTab,
        Self::Leave,
        Self::BackToCall,
        Self::StartCall,
        Self::JoinCall,
        Self::NoGpuAdapter,
        Self::NoGpuAdapterHelp,
        Self::TakenOutOfCall,
        Self::MaySpeakNow,
        Self::OnlySpeakersOnStage,
        Self::StageNotChanged,
        Self::InAGroupNow,
        Self::GroupChanged,
        Self::GroupsNotChanged,
    ];
}

/// Text for a [`MessageId`], from the core's one table.
///
/// A GUI is generic over the core, so it reads text as `C::text(id)` and never names the
/// crate that owns the table.
pub trait StringsApi: Sized {
    /// The text for `id`.
    fn text(id: MessageId) -> &'static str;
}

#[cfg(test)]
mod tests {
    use super::MessageId;

    #[test]
    fn every_id_is_listed_once() {
        for id in MessageId::ALL {
            let times = MessageId::ALL
                .iter()
                .filter(|&&listed| listed == id)
                .count();
            assert_eq!(times, 1, "{id:?} is listed {times} times in MessageId::ALL");
        }
    }
}
