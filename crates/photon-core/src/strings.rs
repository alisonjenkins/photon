//! The one table of on-screen text (spec 016, FR-025).

use photon_api::strings::MessageId;

/// The English text for `id`.
#[must_use]
pub const fn text(id: MessageId) -> &'static str {
    match id {
        MessageId::SignInTitle => "Sign in to Matrix",
        MessageId::SignInServer => "Server",
        MessageId::SignInUserName => "User name",
        MessageId::SignInPassword => "Password",
        MessageId::SignInButton => "Sign in",
        MessageId::SignInWithSso => "Sign in with SSO",
        MessageId::RailPeople => "People",
        MessageId::RailHome => "Home",
        MessageId::NoDirectMessages => "No direct messages yet.",
        MessageId::NoRooms => "No rooms yet.",
        MessageId::EveryRoomInASpace => "Every room is in a space.",
        MessageId::NoRoomsInSpace => "No rooms you have joined in this space.",
        MessageId::LoadingRooms => "Loading rooms...",
        MessageId::ThreadHeading => "Thread",
        MessageId::InviteNotice => "You are invited to join this room.",
        MessageId::ChooseARoom => "Choose a room to read it.",
        MessageId::NoMessages => "No messages yet.",
        MessageId::LoadingMessages => "Loading messages...",
        MessageId::ThreadOpenFailed => "Opening the thread failed. The log has details.",
        MessageId::LoadingThread => "Loading the thread...",
        MessageId::Attach => "Attach",
        MessageId::Back => "Back",
        MessageId::AcceptInvite => "Accept",
        MessageId::DeclineInvite => "Decline",
        MessageId::JoiningInvite => "Joining\u{2026}",
        MessageId::DecliningInvite => "Declining\u{2026}",
        MessageId::ImageUnavailable => "Image not available",
        MessageId::Reply => "Reply",
        MessageId::Copy => "Copy",
        MessageId::CopyLink => "Copy link",
        MessageId::SaveFile => "Save",
        MessageId::OpenFile => "Open",
        MessageId::Edit => "Edit",
        MessageId::Delete => "Delete",
        MessageId::JoinCallPill => "Join",
        MessageId::HideNotices => "Hide",
        MessageId::ShowNotices => "Show",
        MessageId::NewMessages => "New messages",
        MessageId::Sending => "Sending...",
        MessageId::ReplyInThread => "Reply in thread",
        MessageId::SetUpBackup => "Set up key backup",
        MessageId::RestoreFromKey => "Restore from recovery key",
        MessageId::KeyWrittenDown => "I have written the key down",
        MessageId::Close => "Close",
        MessageId::SaveNewKeyHeadline => "Save your new recovery key",
        MessageId::SettingUpHeadline => "Setting up key backup",
        MessageId::RestoringHeadline => "Restoring your keys",
        MessageId::CheckingHeadline => "Checking your encryption",
        MessageId::RecoveryKeyHeadline => "Recovery key",
        MessageId::ProtectHistoryHeadline => "Protect your message history",
        MessageId::UnlockHistoryHeadline => "Unlock your message history",
        MessageId::BackedUpHeadline => "Your keys are backed up",
        MessageId::RecoveryChecking => "Recovery key: checking.",
        MessageId::RecoveryNotSetUp => "Recovery key: not set up.",
        MessageId::RecoveryIncomplete => {
            "Recovery key: set up, but this device lacks the keys. Type your recovery key or passphrase to restore them."
        }
        MessageId::RecoveryEnabled => "Recovery key: set up, and this device has the keys.",
        MessageId::BackupOff => "Key backup: off.",
        MessageId::BackupOn => "Key backup: on.",
        MessageId::BackupDownloading => "Key backup: downloading keys...",
        MessageId::OlderChecking => "Older messages: checking.",
        MessageId::OlderReadable => "Older messages can be read.",
        MessageId::OlderNeedKey => "Older messages need your recovery key.",
        MessageId::OlderUnavailable => {
            "Older messages are unavailable: there is no recovery key or backup for them. New messages are not affected."
        }
        MessageId::CheckingStatus => "Checking your encryption status...",
        MessageId::SettingUpBackup => "Setting up the key backup...",
        MessageId::RestoringKeys => "Restoring keys...",
        MessageId::KeysRestored => "Keys restored.",
        MessageId::NewKeyBelow => {
            "Your new recovery key is below. Write it down now: it is shown only once."
        }
        MessageId::EncryptionEyebrow => "ENCRYPTION",
        MessageId::RecoveryHint => {
            "Up and Down choose, Enter picks, Tab moves on, Ctrl+Alt+Shift+R closes."
        }
        MessageId::KeyOrPassphrase => "Recovery key or passphrase",
        MessageId::PassphraseOptional => "Passphrase (optional)",
        MessageId::MicOn => "Mic on",
        MessageId::MicOff => "Mic off",
        MessageId::CameraOn => "Camera on",
        MessageId::CameraOff => "Camera off",
        MessageId::Sharing => "Sharing",
        MessageId::ShareScreen => "Share screen",
        MessageId::WaitingForObs => "Waiting for OBS",
        MessageId::ObsReencoding => "OBS, re-encoding",
        MessageId::SharingObs => "Sharing OBS",
        MessageId::ShareObs => "Share OBS",
        MessageId::ShareAudioOn => "Audio on",
        MessageId::ShareAudioOff => "Audio off",
        MessageId::FollowingTab => "Following tab",
        MessageId::FollowTab => "Follow tab",
        MessageId::Leave => "Leave",
        MessageId::BackToCall => "Back to call",
        MessageId::StartCall => "Start call",
        MessageId::JoinCall => "Join call",
    }
}

#[cfg(test)]
mod tests {
    use super::{MessageId, text};

    /// What each id said in the views before the table moved here.
    const PINNED: [(MessageId, &str); 90] = [
        (MessageId::SignInTitle, "Sign in to Matrix"),
        (MessageId::SignInServer, "Server"),
        (MessageId::SignInUserName, "User name"),
        (MessageId::SignInPassword, "Password"),
        (MessageId::SignInButton, "Sign in"),
        (MessageId::SignInWithSso, "Sign in with SSO"),
        (MessageId::RailPeople, "People"),
        (MessageId::RailHome, "Home"),
        (MessageId::NoDirectMessages, "No direct messages yet."),
        (MessageId::NoRooms, "No rooms yet."),
        (MessageId::EveryRoomInASpace, "Every room is in a space."),
        (
            MessageId::NoRoomsInSpace,
            "No rooms you have joined in this space.",
        ),
        (MessageId::LoadingRooms, "Loading rooms..."),
        (MessageId::ThreadHeading, "Thread"),
        (
            MessageId::InviteNotice,
            "You are invited to join this room.",
        ),
        (MessageId::ChooseARoom, "Choose a room to read it."),
        (MessageId::NoMessages, "No messages yet."),
        (MessageId::LoadingMessages, "Loading messages..."),
        (
            MessageId::ThreadOpenFailed,
            "Opening the thread failed. The log has details.",
        ),
        (MessageId::LoadingThread, "Loading the thread..."),
        (MessageId::Attach, "Attach"),
        (MessageId::Back, "Back"),
        (MessageId::AcceptInvite, "Accept"),
        (MessageId::DeclineInvite, "Decline"),
        (MessageId::JoiningInvite, "Joining\u{2026}"),
        (MessageId::DecliningInvite, "Declining\u{2026}"),
        (MessageId::ImageUnavailable, "Image not available"),
        (MessageId::Reply, "Reply"),
        (MessageId::Copy, "Copy"),
        (MessageId::CopyLink, "Copy link"),
        (MessageId::SaveFile, "Save"),
        (MessageId::OpenFile, "Open"),
        (MessageId::Edit, "Edit"),
        (MessageId::Delete, "Delete"),
        (MessageId::JoinCallPill, "Join"),
        (MessageId::HideNotices, "Hide"),
        (MessageId::ShowNotices, "Show"),
        (MessageId::NewMessages, "New messages"),
        (MessageId::Sending, "Sending..."),
        (MessageId::ReplyInThread, "Reply in thread"),
        (MessageId::SetUpBackup, "Set up key backup"),
        (MessageId::RestoreFromKey, "Restore from recovery key"),
        (MessageId::KeyWrittenDown, "I have written the key down"),
        (MessageId::Close, "Close"),
        (MessageId::SaveNewKeyHeadline, "Save your new recovery key"),
        (MessageId::SettingUpHeadline, "Setting up key backup"),
        (MessageId::RestoringHeadline, "Restoring your keys"),
        (MessageId::CheckingHeadline, "Checking your encryption"),
        (MessageId::RecoveryKeyHeadline, "Recovery key"),
        (
            MessageId::ProtectHistoryHeadline,
            "Protect your message history",
        ),
        (
            MessageId::UnlockHistoryHeadline,
            "Unlock your message history",
        ),
        (MessageId::BackedUpHeadline, "Your keys are backed up"),
        (MessageId::RecoveryChecking, "Recovery key: checking."),
        (MessageId::RecoveryNotSetUp, "Recovery key: not set up."),
        (
            MessageId::RecoveryIncomplete,
            "Recovery key: set up, but this device lacks the keys. Type your recovery key or passphrase to restore them.",
        ),
        (
            MessageId::RecoveryEnabled,
            "Recovery key: set up, and this device has the keys.",
        ),
        (MessageId::BackupOff, "Key backup: off."),
        (MessageId::BackupOn, "Key backup: on."),
        (
            MessageId::BackupDownloading,
            "Key backup: downloading keys...",
        ),
        (MessageId::OlderChecking, "Older messages: checking."),
        (MessageId::OlderReadable, "Older messages can be read."),
        (
            MessageId::OlderNeedKey,
            "Older messages need your recovery key.",
        ),
        (
            MessageId::OlderUnavailable,
            "Older messages are unavailable: there is no recovery key or backup for them. New messages are not affected.",
        ),
        (
            MessageId::CheckingStatus,
            "Checking your encryption status...",
        ),
        (MessageId::SettingUpBackup, "Setting up the key backup..."),
        (MessageId::RestoringKeys, "Restoring keys..."),
        (MessageId::KeysRestored, "Keys restored."),
        (
            MessageId::NewKeyBelow,
            "Your new recovery key is below. Write it down now: it is shown only once.",
        ),
        (MessageId::EncryptionEyebrow, "ENCRYPTION"),
        (
            MessageId::RecoveryHint,
            "Up and Down choose, Enter picks, Tab moves on, Ctrl+Alt+Shift+R closes.",
        ),
        (MessageId::KeyOrPassphrase, "Recovery key or passphrase"),
        (MessageId::PassphraseOptional, "Passphrase (optional)"),
        (MessageId::MicOn, "Mic on"),
        (MessageId::MicOff, "Mic off"),
        (MessageId::CameraOn, "Camera on"),
        (MessageId::CameraOff, "Camera off"),
        (MessageId::Sharing, "Sharing"),
        (MessageId::ShareScreen, "Share screen"),
        (MessageId::WaitingForObs, "Waiting for OBS"),
        (MessageId::ObsReencoding, "OBS, re-encoding"),
        (MessageId::SharingObs, "Sharing OBS"),
        (MessageId::ShareObs, "Share OBS"),
        (MessageId::ShareAudioOn, "Audio on"),
        (MessageId::ShareAudioOff, "Audio off"),
        (MessageId::FollowingTab, "Following tab"),
        (MessageId::FollowTab, "Follow tab"),
        (MessageId::Leave, "Leave"),
        (MessageId::BackToCall, "Back to call"),
        (MessageId::StartCall, "Start call"),
        (MessageId::JoinCall, "Join call"),
    ];

    #[test]
    fn every_id_reads_as_the_views_wrote_it() {
        for (id, want) in PINNED {
            assert_eq!(text(id), want, "{id:?}");
        }
    }

    #[test]
    fn every_id_is_pinned() {
        for id in MessageId::ALL {
            assert!(
                PINNED.iter().any(|(pinned, _)| *pinned == id),
                "{id:?} has no pin"
            );
        }
    }

    #[test]
    fn the_api_reads_the_same_table() {
        use photon_api::strings::StringsApi;
        for id in MessageId::ALL {
            assert_eq!(
                <crate::Core<()> as StringsApi>::text(id),
                text(id),
                "{id:?}"
            );
        }
    }

    #[test]
    fn no_id_is_blank() {
        for id in MessageId::ALL {
            assert!(!text(id).trim().is_empty(), "{id:?} has no text");
        }
    }
}
