//! The action-coverage suite (spec 017 FR-005): every GUI proves it can trigger each
//! [`UserAction`] the contract lists, or names why it does not.
//!
//! A GUI implements [`GuiHarness`] for its tests: it drives its own controls headlessly over
//! a core on the in-memory fake, and reports the requests the fake's port logged.
//! [`actions_contract`] runs every action on a fresh harness and checks that the request
//! [`expected_request`] names reached the port.
//!
//! An action is not checked, and is listed in the [`Coverage`], when
//!
//! - the GUI declines its [`WayIn`] (the GUI's own allowlist, with its [`Reason`](crate::frontend::Reason)),
//! - [`expected_request`] has no port request to look for yet, or
//! - the harness cannot drive it yet and says why ([`Drive::NotDriven`]).
//!
//! Each Phase 2 task that gives an action a port request replaces its `Err` in
//! [`expected_request`]; the list only shrinks, so a new action names its request from the
//! start (a test here holds the count).

use super::{Failure, Failures};
use crate::actions::{UserAction, WayIn};

const AREA: &str = "actions";

/// What a harness did with an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drive {
    /// The harness used the action's way in.
    Done,
    /// The harness cannot drive this action yet; the string says why.
    NotDriven(&'static str),
}

/// One GUI, driven headlessly over a core on the fake port.
pub trait GuiHarness {
    /// Where this GUI's user asks for `action`: the GUI's `Frontend::way_in`.
    fn way_in(action: UserAction) -> WayIn;

    /// Bring the GUI to where `action` can be asked for (for example signed in, with a
    /// room list), by whatever means. Requests made here are not counted.
    ///
    /// # Errors
    ///
    /// Why the GUI could not get there.
    fn prepare(&mut self, action: UserAction) -> Result<(), String>;

    /// Use `way`, the GUI's way in for `action`, as its user would.
    ///
    /// # Errors
    ///
    /// Why the control could not be used.
    fn perform(&mut self, action: UserAction, way: WayIn) -> Result<Drive, String>;

    /// The names of the requests the fake port logged since the last call, oldest first.
    fn take_requests(&mut self) -> Vec<&'static str>;
}

const NO_PORT_REQUEST: &str = "the core answers without a port request";
const NOT_CHECKED_YET: &str = "no port request is named for it yet";

/// The request `action` makes of the port, by the name the fake logs it under; or why none is
/// checked. The match names every action, so a new one fails to build until it is placed.
///
/// # Errors
///
/// The reason there is no request to look for.
#[deny(clippy::wildcard_enum_match_arm)]
#[allow(clippy::too_many_lines, reason = "one line for each action")]
pub const fn expected_request(action: UserAction) -> Result<&'static str, &'static str> {
    match action {
        UserAction::FindServer => Ok("find_server"),
        UserAction::SignInPassword => Ok("sign_in_password"),
        UserAction::SignInSso => Ok("sign_in_sso"),
        UserAction::SignInWithPhone => Ok("sign_in_with_phone"),
        UserAction::SignOut => Ok("sign_out"),
        UserAction::SwitchAccount | UserAction::AddAccount => Ok("set_account_aside"),
        UserAction::LeaveRoom => Ok("leave_room"),
        UserAction::ReportMessage => Ok("report_message"),
        UserAction::MarkAllRead | UserAction::MarkRoomRead => Ok("mark_room_read"),
        UserAction::MarkRoomUnread => Ok("mark_room_unread"),
        UserAction::CopyRoomLink | UserAction::ShowRoomCode => Ok("room_permalink"),
        UserAction::TagRoom => Ok("set_room_tag"),
        UserAction::ArchiveRoom => Ok("set_room_archived"),
        UserAction::SetOwnSection => Ok("set_own_section"),
        UserAction::OrderRoom => Ok("place_room"),
        UserAction::FindPeople => Ok("find_people"),
        UserAction::OpenRoom | UserAction::ShowLatest => Ok("open_room"),
        UserAction::BackToReply | UserAction::ShowMessage => Ok("open_room_at"),
        UserAction::JumpToDate => Ok("event_near"),
        UserAction::LoadNewer => Ok("paginate_forward"),
        UserAction::SearchMessages | UserAction::ShowMentions => Ok("search_messages"),
        UserAction::AnswerCall => Ok("join_call"),
        UserAction::DeclineCall => Ok("decline_call"),
        UserAction::RaiseHand => Ok("raise_hand"),
        UserAction::RingPerson => Ok("ring_person"),
        UserAction::RecordCall => Ok("tell_call"),
        UserAction::ReactInCall => Ok("send_call_reaction"),
        UserAction::RetryPausedMedia => Ok("retry_paused"),
        UserAction::RetrySend => Ok("retry_send"),
        UserAction::SendLater => Ok("send_to_room"),
        UserAction::SendSticker => Ok("send_sticker"),
        UserAction::UsePack => Ok("use_pack"),
        UserAction::DeleteUnsent => Ok("delete_unsent"),
        UserAction::BrowseRooms => Ok("public_rooms"),
        UserAction::VotePoll => Ok("vote_poll"),
        UserAction::EndPoll => Ok("end_poll"),
        UserAction::CreatePoll => Ok("create_poll"),
        UserAction::PlanCall => Ok("plan_call"),
        UserAction::AnswerPlannedCall => Ok("toggle_reaction"),
        UserAction::ExploreSpace => Ok("space_rooms"),
        UserAction::Forward => Ok("forward_message"),
        UserAction::JoinRoom | UserAction::JoinListedRooms => Ok("join_room"),
        UserAction::ListThreads => Ok("threads"),
        UserAction::AskToJoin => Ok("ask_to_join"),
        UserAction::PinMessage => Ok("set_pinned"),
        UserAction::MarkUnreadFrom => Ok("mark_unread_from"),
        UserAction::ToggleRoomInfo => Ok("room_details"),
        UserAction::SaveMessage => Ok("set_saved"),
        UserAction::RemindMe => Ok("set_reminder"),
        UserAction::ListSaved => Ok("saved_messages"),
        UserAction::ExportChat => Ok("chat_history"),
        UserAction::SeeEdits => Ok("message_edits"),
        UserAction::ToggleRoomFiles => Ok("room_files"),
        UserAction::ViewSource => Ok("message_source"),
        UserAction::PlayVideo | UserAction::PlayVoice | UserAction::ReadFile => Ok("fetch_media"),
        UserAction::AskForKey => Ok("ask_for_key"),
        UserAction::EditRoom => Ok("edit_room"),
        UserAction::ChangeAddresses => Ok("change_addresses"),
        UserAction::SetForum => Ok("set_forum"),
        UserAction::SetRoomNotify => Ok("set_room_notify"),
        UserAction::ArrangeSpace => Ok("edit_space_child"),
        UserAction::CreateSpace => Ok("create_space"),
        UserAction::InvitePerson | UserAction::AnswerJoinRequest => Ok("invite_user"),
        UserAction::ModeratePerson => Ok("moderate"),
        UserAction::ChangeGroup => Ok("set_in_group"),
        UserAction::OpenRoomPacks => Ok("room_packs"),
        UserAction::ChangePack => Ok("set_pack"),
        UserAction::IgnorePerson => Ok("set_ignored"),
        UserAction::SetFriend => Ok("set_friend"),
        UserAction::OpenFriends => Ok("friends"),
        UserAction::MutePerson => Ok("change_account_notify"),
        UserAction::ManageSessions => Ok("account_devices"),
        UserAction::AcceptSession => Ok("accept_new_devices"),
        UserAction::RenameSession => Ok("rename_device"),
        UserAction::LinkDevice => Ok("link_device"),
        UserAction::EndSession => Ok("sign_out_devices"),
        UserAction::OpenServerPage => Ok("server_page"),
        UserAction::VerifySession => Ok("start_device_verification"),
        UserAction::AcceptIdentity => Ok("accept_identity"),
        UserAction::ChangeRecoveryKey => Ok("change_recovery_key"),
        UserAction::CheckRecoveryKey => Ok("check_recovery_key"),
        UserAction::ExportRoomKeys => Ok("export_room_keys"),
        UserAction::ImportRoomKeys => Ok("import_room_keys"),
        UserAction::ResetIdentity => Ok("start_identity_reset"),
        UserAction::CancelSignIn
        | UserAction::CloseRoom
        | UserAction::CheckDevices
        | UserAction::SharePart
        | UserAction::ToggleDeafen
        | UserAction::SetCallTopic
        | UserAction::CopyCallLink
        | UserAction::OpenSettings
        | UserAction::EditSetting
        | UserAction::ToggleRoomList
        | UserAction::PlayCallSound
        | UserAction::OpenSwitcher
        | UserAction::PickCommand
        | UserAction::PauseShare
        | UserAction::SaveClip
        | UserAction::OpenEmojiCard
        | UserAction::HidePack
        | UserAction::PickEmoji
        | UserAction::PickMessage
        | UserAction::DrawOnShare
        | UserAction::ControlScreen
        | UserAction::LetControlScreen
        | UserAction::FixSpelling
        | UserAction::LearnWord
        | UserAction::PickSpace
        | UserAction::EditPicture
        | UserAction::ArrangeSpaces
        | UserAction::FilterRooms
        | UserAction::SortRooms
        | UserAction::FoldSection
        | UserAction::HideSpaces
        | UserAction::PreviewShare
        | UserAction::SetStage
        | UserAction::LetSpeak
        | UserAction::SplitCall
        | UserAction::MoveToGroup
        | UserAction::EndGroups
        | UserAction::PushToTalk
        | UserAction::AskToMute
        | UserAction::LockCall
        | UserAction::LetIntoCall
        | UserAction::TakeOutOfCall
        | UserAction::ShowVideoToCall
        | UserAction::WatchTogether
        | UserAction::DismissMuteAsk
        | UserAction::CopyCode
        | UserAction::CopyMessages
        | UserAction::ReadAloud
        | UserAction::RecordVideo
        | UserAction::RecordVoice
        | UserAction::RevealSpoiler
        | UserAction::PutOffKeyCheck
        | UserAction::TellWhenOnline
        | UserAction::HideCallReactions
        | UserAction::HearFirst
        | UserAction::LockApp
        | UserAction::UnlockApp
        | UserAction::ChangePin
        | UserAction::RoomBack
        | UserAction::RoomForward
        | UserAction::NextMention
        | UserAction::NextSpace
        | UserAction::PreviousSpace
        | UserAction::ShareCamera
        | UserAction::ShowCaptions
        | UserAction::ShowPastCalls
        | UserAction::ShowShortcuts
        | UserAction::TakeScreenshot
        | UserAction::TranslateMessage
        | UserAction::ShareSound
        | UserAction::WriteOutVoice
        | UserAction::HandOverFile
        | UserAction::HideEmoji
        | UserAction::ShowSavedFile
        | UserAction::UncoverMessage => Err(NO_PORT_REQUEST),
        UserAction::NextRoom
        | UserAction::PreviousRoom
        | UserAction::NextUnreadRoom
        | UserAction::PreviousUnreadRoom
        | UserAction::CreateRoom
        | UserAction::StartDm
        | UserAction::AcceptInvite
        | UserAction::DeclineInvite
        | UserAction::EditDraft
        | UserAction::PickMention
        | UserAction::Send
        | UserAction::Reply
        | UserAction::Edit
        | UserAction::Delete
        | UserAction::React
        | UserAction::OpenThread
        | UserAction::AttachFile
        | UserAction::PastePicture
        | UserAction::SaveFile
        | UserAction::ViewPicture
        | UserAction::CopyPermalink
        | UserAction::OpenLink
        | UserAction::LoadOlder
        | UserAction::JoinOrLeaveCall
        | UserAction::ToggleMicrophone
        | UserAction::ToggleCamera
        | UserAction::PickDevice
        | UserAction::ToggleScreenShare
        | UserAction::ToggleObsShare
        | UserAction::NextShareAudio
        | UserAction::FollowActiveTab
        | UserAction::ToggleWatchChat
        | UserAction::SetParticipantVolume
        | UserAction::OpenProfile
        | UserAction::ToggleMemberList
        | UserAction::SetPresence
        | UserAction::StartVerification
        | UserAction::AnswerVerification
        | UserAction::SetUpRecovery
        | UserAction::RestoreRecovery
        | UserAction::SaveDiagnostics
        | UserAction::UnlockStore
        | UserAction::ForgetSavedSignIn
        | UserAction::WatchShare
        | UserAction::EditProfile => Err(NOT_CHECKED_YET),
    }
}

/// What the suite found for one action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Driven through its way in; the expected request reached the port.
    Covered,
    /// Not checked, and why.
    Declined(&'static str),
}

/// Every action's outcome, in [`UserAction::ALL`] order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coverage(pub Vec<(UserAction, Outcome)>);

impl Coverage {
    /// The actions that were driven and checked.
    pub fn covered(&self) -> impl Iterator<Item = UserAction> + '_ {
        self.0
            .iter()
            .filter(|(_, outcome)| *outcome == Outcome::Covered)
            .map(|(action, _)| *action)
    }

    /// The actions that were not checked, with the reason.
    pub fn declined(&self) -> impl Iterator<Item = (UserAction, &'static str)> + '_ {
        self.0.iter().filter_map(|(action, outcome)| match outcome {
            Outcome::Declined(why) => Some((*action, *why)),
            Outcome::Covered => None,
        })
    }
}

/// Drive every action of `H` on a fresh harness and check the request reached the port.
///
/// # Errors
///
/// [`Failures`] naming each action whose way in could not be used or whose request did not
/// reach the port.
pub fn actions_contract<H: GuiHarness>(make: impl Fn() -> H) -> Result<Coverage, Failures> {
    let mut outcomes = Vec::new();
    let mut failures = Vec::new();
    for &action in UserAction::ALL {
        match check_one(&mut make(), action) {
            Ok(outcome) => outcomes.push((action, outcome)),
            Err(reason) => failures.push(Failure {
                area: AREA,
                check: action.name(),
                reason,
            }),
        }
    }
    if failures.is_empty() {
        Ok(Coverage(outcomes))
    } else {
        Err(Failures(failures))
    }
}

fn check_one<H: GuiHarness>(harness: &mut H, action: UserAction) -> Result<Outcome, String> {
    let way = H::way_in(action);
    if let WayIn::Declined(why) = way {
        return Ok(Outcome::Declined(why));
    }
    let expected = match expected_request(action) {
        Ok(request) => request,
        Err(why) => return Ok(Outcome::Declined(why)),
    };
    harness.prepare(action)?;
    // Whatever getting ready asked of the port must not satisfy the check.
    drop(harness.take_requests());
    match harness.perform(action, way)? {
        Drive::NotDriven(why) => Ok(Outcome::Declined(why)),
        Drive::Done => {
            let logged = harness.take_requests();
            if logged.contains(&expected) {
                Ok(Outcome::Covered)
            } else {
                Err(format!(
                    "expected the port to be asked for `{expected}` through {way:?}, it logged {logged:?}"
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::panic)]

    use super::*;
    use crate::frontend::{NotYetBuilt, Reason};

    /// A harness whose "GUI" logs what it is told to, for each action.
    struct Stub {
        log: Vec<&'static str>,
        declines: &'static [UserAction],
        skips: &'static [UserAction],
        /// Logs this instead of the expected request.
        wrong: &'static [UserAction],
        /// Logs a request while getting ready, never while performing.
        noisy_prepare: bool,
    }

    impl Stub {
        const fn new() -> Self {
            Self {
                log: Vec::new(),
                declines: &[],
                skips: &[],
                wrong: &[],
                noisy_prepare: false,
            }
        }
    }

    thread_local! {
        static SETUP: std::cell::RefCell<fn() -> Stub> = const { std::cell::RefCell::new(Stub::new) };
    }

    impl GuiHarness for Stub {
        fn way_in(action: UserAction) -> WayIn {
            let stub = SETUP.with(|s| (s.borrow())());
            if stub.declines.contains(&action) {
                WayIn::declined::<NotYetBuilt>()
            } else {
                WayIn::Control(crate::actions::ControlId::new("stub"))
            }
        }

        fn prepare(&mut self, action: UserAction) -> Result<(), String> {
            if self.noisy_prepare
                && let Ok(request) = expected_request(action)
            {
                self.log.push(request);
            }
            Ok(())
        }

        fn perform(&mut self, action: UserAction, _: WayIn) -> Result<Drive, String> {
            if self.skips.contains(&action) {
                return Ok(Drive::NotDriven("stub cannot"));
            }
            if self.wrong.contains(&action) {
                self.log.push("something_else");
            } else if let Ok(request) = expected_request(action) {
                self.log.push(request);
            }
            Ok(Drive::Done)
        }

        fn take_requests(&mut self) -> Vec<&'static str> {
            std::mem::take(&mut self.log)
        }
    }

    fn run(setup: fn() -> Stub) -> Result<Coverage, Failures> {
        SETUP.with(|s| *s.borrow_mut() = setup);
        actions_contract(setup)
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one line for each action")]
    fn every_action_is_reported_once_in_order() {
        let Ok(coverage) = run(Stub::new) else {
            panic!("a harness that logs each expected request passes");
        };
        let listed: Vec<_> = coverage.0.iter().map(|(a, _)| *a).collect();
        assert_eq!(listed, UserAction::ALL);
        assert_eq!(
            coverage.covered().collect::<Vec<_>>(),
            [
                UserAction::FindServer,
                UserAction::SignInPassword,
                UserAction::SignInSso,
                UserAction::SignInWithPhone,
                UserAction::SignOut,
                UserAction::SwitchAccount,
                UserAction::AddAccount,
                UserAction::OpenRoom,
                UserAction::LeaveRoom,
                UserAction::ReportMessage,
                UserAction::MarkAllRead,
                UserAction::MarkRoomRead,
                UserAction::MarkRoomUnread,
                UserAction::CopyRoomLink,
                UserAction::ShowRoomCode,
                UserAction::TagRoom,
                UserAction::ArchiveRoom,
                UserAction::SetOwnSection,
                UserAction::OrderRoom,
                UserAction::FindPeople,
                UserAction::BrowseRooms,
                UserAction::ExploreSpace,
                UserAction::JoinListedRooms,
                UserAction::Forward,
                UserAction::JoinRoom,
                UserAction::AskToJoin,
                UserAction::SendSticker,
                UserAction::UsePack,
                UserAction::SendLater,
                UserAction::RetrySend,
                UserAction::DeleteUnsent,
                UserAction::VotePoll,
                UserAction::EndPoll,
                UserAction::CreatePoll,
                UserAction::PlanCall,
                UserAction::AnswerPlannedCall,
                UserAction::PlayVideo,
                UserAction::PlayVoice,
                UserAction::ReadFile,
                UserAction::ShowMessage,
                UserAction::BackToReply,
                UserAction::LoadNewer,
                UserAction::ShowLatest,
                UserAction::JumpToDate,
                UserAction::SearchMessages,
                UserAction::ShowMentions,
                UserAction::AnswerCall,
                UserAction::DeclineCall,
                UserAction::RetryPausedMedia,
                UserAction::RingPerson,
                UserAction::RaiseHand,
                UserAction::ReactInCall,
                UserAction::RecordCall,
                UserAction::ListThreads,
                UserAction::PinMessage,
                UserAction::MarkUnreadFrom,
                UserAction::ToggleRoomInfo,
                UserAction::SaveMessage,
                UserAction::RemindMe,
                UserAction::ListSaved,
                UserAction::ExportChat,
                UserAction::SeeEdits,
                UserAction::ToggleRoomFiles,
                UserAction::ViewSource,
                UserAction::AskForKey,
                UserAction::EditRoom,
                UserAction::ChangeAddresses,
                UserAction::SetForum,
                UserAction::SetRoomNotify,
                UserAction::ArrangeSpace,
                UserAction::CreateSpace,
                UserAction::InvitePerson,
                UserAction::AnswerJoinRequest,
                UserAction::ModeratePerson,
                UserAction::ChangeGroup,
                UserAction::OpenRoomPacks,
                UserAction::ChangePack,
                UserAction::IgnorePerson,
                UserAction::SetFriend,
                UserAction::OpenFriends,
                UserAction::MutePerson,
                UserAction::ManageSessions,
                UserAction::AcceptSession,
                UserAction::RenameSession,
                UserAction::LinkDevice,
                UserAction::EndSession,
                UserAction::OpenServerPage,
                UserAction::VerifySession,
                UserAction::AcceptIdentity,
                UserAction::ChangeRecoveryKey,
                UserAction::CheckRecoveryKey,
                UserAction::ExportRoomKeys,
                UserAction::ImportRoomKeys,
                UserAction::ResetIdentity
            ]
        );
    }

    #[test]
    fn an_action_that_asks_the_port_for_nothing_says_so() {
        let Ok(coverage) = run(Stub::new) else {
            panic!("a harness that logs each expected request passes");
        };
        assert!(
            coverage
                .declined()
                .any(|(a, why)| a == UserAction::OpenSettings && why == NO_PORT_REQUEST)
        );
    }

    #[test]
    fn a_declined_way_in_is_reported_with_its_reason_and_not_driven() {
        let Ok(coverage) = run(|| Stub {
            declines: &[UserAction::OpenRoom],
            ..Stub::new()
        }) else {
            panic!("a declined action is not a failure");
        };
        assert!(
            coverage
                .declined()
                .any(|d| d == (UserAction::OpenRoom, NotYetBuilt::WHY))
        );
        assert!(!coverage.covered().any(|a| a == UserAction::OpenRoom));
    }

    #[test]
    fn a_harness_that_cannot_drive_an_action_declines_it_with_its_reason() {
        let Ok(coverage) = run(|| Stub {
            skips: &[UserAction::SignOut],
            ..Stub::new()
        }) else {
            panic!("a skip is not a failure");
        };
        assert!(
            coverage
                .declined()
                .any(|d| d == (UserAction::SignOut, "stub cannot"))
        );
    }

    #[test]
    fn a_missing_request_fails_and_names_the_action_and_what_was_logged() {
        let Err(failures) = run(|| Stub {
            wrong: &[UserAction::SignInSso],
            ..Stub::new()
        }) else {
            panic!("a request that never reached the port must fail");
        };
        assert_eq!(failures.0.len(), 1);
        let text = failures.to_string();
        assert!(text.contains("`SignInSso`"), "{text}");
        assert!(text.contains("sign_in_sso"), "{text}");
        assert!(text.contains("something_else"), "{text}");
    }

    #[test]
    fn a_request_made_while_getting_ready_does_not_count() {
        let Err(failures) = run(|| Stub {
            noisy_prepare: true,
            wrong: &[UserAction::OpenRoom],
            ..Stub::new()
        }) else {
            panic!("only the request made by the action counts");
        };
        assert_eq!(failures.0.len(), 1, "{failures}");
    }

    /// Actions from before each had to name its request. Lower this as they gain one; a new
    /// action must not raise it.
    const OLD_ACTIONS_WITHOUT_A_REQUEST: usize = 45;

    #[test]
    fn a_new_action_names_the_request_it_makes() {
        let unnamed = UserAction::ALL
            .iter()
            .filter(|action| expected_request(**action) == Err(NOT_CHECKED_YET))
            .count();
        assert_eq!(
            unnamed, OLD_ACTIONS_WITHOUT_A_REQUEST,
            "give the new action its port request in `expected_request`, or lower the count"
        );
    }

    #[test]
    fn the_declined_list_has_a_reason_for_every_action_that_has_no_request() {
        for &action in UserAction::ALL {
            if let Err(why) = expected_request(action) {
                assert!(!why.is_empty(), "{}", action.name());
            }
        }
    }
}
