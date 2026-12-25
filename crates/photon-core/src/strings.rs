//! The one table of on-screen text (spec 016, FR-025).

use photon_api::strings::MessageId;

/// What to check when no graphics adapter is usable: short lines, one idea each.
const NO_GPU_ADAPTER_HELP: &str = "Photon draws everything on the graphics card, and this device offers none it can use.\n\
     Check that your graphics driver is installed and up to date.\n\
     On Linux, check that a Vulkan driver is present: run `vulkaninfo`.\n\
     The log file lists what was probed.";

/// The text for `id`, in the user's language.
#[must_use]
pub fn text(id: MessageId) -> &'static str {
    photon_text::tr(english(id))
}

/// The English for `id`, which its translations are looked up by.
#[must_use]
pub const fn english(id: MessageId) -> &'static str {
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
        MessageId::NoRoomsInFilter => "No rooms here match the filter.",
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
        MessageId::CopyKey => "Copy key",
        MessageId::VerifyBeforeSetUp => {
            "Verify this session with another of yours first. Without that, a recovery key made here could not verify your later sessions."
        }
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
        // The call bar and start-up.
        _ => later_text(id),
    }
}

/// The text of the call bar and of start-up, so that `text` stays short enough to read.
const fn later_text(id: MessageId) -> &'static str {
    match id {
        MessageId::MicOn => "Mic on",
        MessageId::MicOff => "Mic off",
        MessageId::CameraOn => "Camera on",
        MessageId::CameraOff => "Camera off",
        MessageId::CameraNotAllowed => "Photon is not allowed to use your camera.",
        MessageId::CameraNotFound => "Your camera was not found. Check that it is plugged in.",
        MessageId::CameraInUse => "Your camera is in use by another app.",
        MessageId::CameraUnsupported => "Photon cannot use cameras on this system.",
        MessageId::CameraDidNotStart => {
            "Your camera did not start. Check that it is plugged in and switched on."
        }
        MessageId::CameraNotSent => "Your camera could not be sent to the call.",
        MessageId::MicrophoneNotAllowed => "Photon is not allowed to use your microphone.",
        MessageId::MicrophoneNotFound => "Your microphone was not found. Check that it is plugged in.",
        MessageId::MicrophoneInUse => "Your microphone is in use by another app.",
        MessageId::MicrophoneUnsupported => "Photon cannot use microphones on this system.",
        MessageId::MicrophoneDidNotStart => {
            "Your microphone did not start. Check that it is plugged in and switched on."
        }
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
        MessageId::NoGpuAdapter => "No usable graphics adapter was found",
        MessageId::NoGpuAdapterHelp => NO_GPU_ADAPTER_HELP,
        MessageId::TakenOutOfCall => "A moderator took you out of the call.",
        MessageId::MaySpeakNow => "You can speak on the stage now. Your microphone is still off.",
        MessageId::StageNotChanged => "Who may speak in the call could not be changed.",
        MessageId::InAGroupNow => "You are in a breakout room now. Those who use another app than Photon can still hear you.",
        MessageId::GroupChanged => "You left the breakout room.",
        MessageId::GroupsNotChanged => "The breakout rooms could not be changed.",
        MessageId::OnlySpeakersOnStage => {
            "This call has a stage and you are listening. Raise your hand to ask to speak."
        }
        // `text` answers every other id itself; the pins test that none is blank.
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::{MessageId, text};

    /// What each id said in the views before the table moved here.
    const PINNED: [(MessageId, &str); 110] = [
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
        (
            MessageId::NoRoomsInFilter,
            "No rooms here match the filter.",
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
        (MessageId::CopyKey, "Copy key"),
        (
            MessageId::VerifyBeforeSetUp,
            "Verify this session with another of yours first. Without that, a recovery key made here could not verify your later sessions.",
        ),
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
        (
            MessageId::CameraNotAllowed,
            "Photon is not allowed to use your camera.",
        ),
        (
            MessageId::CameraNotFound,
            "Your camera was not found. Check that it is plugged in.",
        ),
        (
            MessageId::CameraInUse,
            "Your camera is in use by another app.",
        ),
        (
            MessageId::CameraUnsupported,
            "Photon cannot use cameras on this system.",
        ),
        (
            MessageId::CameraDidNotStart,
            "Your camera did not start. Check that it is plugged in and switched on.",
        ),
        (
            MessageId::CameraNotSent,
            "Your camera could not be sent to the call.",
        ),
        (
            MessageId::MicrophoneNotAllowed,
            "Photon is not allowed to use your microphone.",
        ),
        (
            MessageId::MicrophoneNotFound,
            "Your microphone was not found. Check that it is plugged in.",
        ),
        (
            MessageId::MicrophoneInUse,
            "Your microphone is in use by another app.",
        ),
        (
            MessageId::MicrophoneUnsupported,
            "Photon cannot use microphones on this system.",
        ),
        (
            MessageId::MicrophoneDidNotStart,
            "Your microphone did not start. Check that it is plugged in and switched on.",
        ),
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
        (
            MessageId::NoGpuAdapter,
            "No usable graphics adapter was found",
        ),
        (
            MessageId::NoGpuAdapterHelp,
            "Photon draws everything on the graphics card, and this device offers none it can use.\n\
             Check that your graphics driver is installed and up to date.\n\
             On Linux, check that a Vulkan driver is present: run `vulkaninfo`.\n\
             The log file lists what was probed.",
        ),
        (
            MessageId::TakenOutOfCall,
            "A moderator took you out of the call.",
        ),
        (
            MessageId::MaySpeakNow,
            "You can speak on the stage now. Your microphone is still off.",
        ),
        (
            MessageId::OnlySpeakersOnStage,
            "This call has a stage and you are listening. Raise your hand to ask to speak.",
        ),
        (
            MessageId::StageNotChanged,
            "Who may speak in the call could not be changed.",
        ),
        (
            MessageId::InAGroupNow,
            "You are in a breakout room now. Those who use another app than Photon can still hear you.",
        ),
        (
            MessageId::GroupChanged,
            "You left the breakout room.",
        ),
        (
            MessageId::GroupsNotChanged,
            "The breakout rooms could not be changed.",
        ),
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
    fn the_no_adapter_help_says_what_to_check_one_idea_per_line() {
        let help = text(MessageId::NoGpuAdapterHelp);
        for word in ["graphics", "driver", "Vulkan"] {
            assert!(help.contains(word), "{help}");
        }
        assert_eq!(help.lines().count(), 4, "{help}");
        assert!(help.lines().all(|line| line == line.trim()), "{help}");
    }

    #[test]
    fn no_id_is_blank() {
        for id in MessageId::ALL {
            assert!(!text(id).trim().is_empty(), "{id:?} has no text");
        }
    }
}
