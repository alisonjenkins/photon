//! The action-coverage suite over iced, headless (spec 017 FR-005): each `UserAction` the GUI
//! maps is driven through the control `IcedFrontend::way_in` names, against the core on the
//! fake port, and the port must have logged the matching request. No window, no GPU.
//!
//! Buttons are clicked through `iced_test`'s simulator, which draws the shell's `view()` on
//! the CPU. A room is opened by sending the message its row sends, because the rows come from
//! sync and the harness does not run the executor that polls it.
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use photon_client::fake::FakeClient;
use photon_client::{
    AccountDevice, CallAlert, CallIntent, CallMember, CallNotification, DeviceTrust, Membership,
    RoomSummary, UnreadCounts,
};
use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use photon_api::actions::{UserAction, WayIn};
use photon_api::contract::actions::{Drive, GuiHarness, actions_contract};
use photon_api::scheduled::SendAt;
use photon_api::session::SessionApi;
use photon_api::session::{Password, PasswordSignIn, Session, SignedOut};
use photon_api::{Frontend, RoomId};
use photon_api::timeline::TimelineApi;
use photon_core::client_port::RoomsPort;
use photon_core::{Core, FakePort};
use photon_iced::IcedFrontend;
use photon_iced::composer::ComposerMsg;
use photon_iced::dialogs::DialogMsg;
use photon_iced::explore::ExploreMsg;
use photon_iced::export::ExportMsg;
use photon_iced::forward::ForwardMsg;
use photon_iced::encryption::EncryptionMsg;
use photon_iced::identity_reset::IdentityResetMsg;
use photon_iced::join::JoinMsg;
use photon_iced::remind::RemindMsg;
use photon_iced::report::ReportMsg;
use photon_iced::space_folders::SpaceFoldersMsg;
use photon_iced::planned_calls::GOING;
use photon_iced::planned_calls::PlannedCallMsg;
use photon_iced::planned_calls::SEND_PLAN;
use photon_iced::polls::END_NOW;
use photon_iced::polls::END_POLL;
use photon_iced::polls::PollsMsg;
use photon_iced::polls::START;
use photon_iced::keys::KeysMsg;
use photon_iced::pins::PinsMsg;
use photon_iced::room_info::RoomInfoMsg;
use photon_iced::room_filter::FilterMsg;
use photon_iced::room_menu::RoomMenuMsg;
use photon_iced::edits::EditsMsg;
use photon_iced::saved::SavedMsg;
use photon_iced::source::SourceMsg;
use photon_iced::search::SearchMsg;
use photon_iced::send_later::SendLaterMsg;
use photon_iced::accounts::AccountsMsg;
use photon_iced::link_device::LinkMsg;
use photon_iced::phone_sign_in::PhoneSignInMsg;
use photon_iced::sessions::SessionsMsg;
use photon_iced::shell::{Handoff, Message, Shell};
use photon_iced::sign_in::Field;
use photon_iced::video_messages::VideoMsg;
use photon_iced::stage::RETRY_PAUSED;
use photon_platform::call_media::ParticipantId;
use photon_platform::call_media::PausedMedia;
use photon_platform::call_media::TrackKind;
use photon_iced::voice_messages::VoiceMessageMsg;
use photon_iced::video_recording::VideoRecordingMsg;
use photon_iced::voice_recording::VoiceRecordingMsg;

const USER: &str = "@alice:example.org";
const PASSWORD: &str = "test password";
const ROOM: &str = "!room:example.org";
/// Where no room is found, which can still be asked for.
const ELSEWHERE: &str = "#elsewhere:example.org";
/// A room elsewhere that takes requests to join.
const ASKING: &str = "#asking:other.org";
const SPACE: &str = "!space:example.org";
const HOMESERVER: &str = "https://example.org";
/// A message to pin; the fake takes any.
const PINNABLE: &str = "$pin";
/// What a reply shows of a message that is not loaded.
const OLD_QUOTE: &str = "A message that is not loaded";

type FakeCore = Core<FakePort>;

struct Iced {
    port: FakePort,
    core: Arc<FakeCore>,
    signed_out: Option<Session<SignedOut>>,
    shell: Option<Shell<FakeCore>>,
    /// Where exported files go, removed at the end.
    downloads: tempfile::TempDir,
}

impl Iced {
    fn new() -> Self {
        let client = FakeClient::new().with_account(USER, PASSWORD).with_room(
            RoomSummary {
                powers: photon_client::RoomPowers {
                    edit_room: true,
                    moderate: true,
                    ..photon_client::RoomPowers::default()
                },
                marks: photon_client::RoomMarks::default(),
                topic: None,
                versions: photon_client::RoomVersions::default(),
                public: false,
                call: Vec::new(),
                call_intent: photon_client::CallIntent::Unspecified,
                avatar: None,
                room_id: ROOM.to_owned(),
                display_name: "General".to_owned(),
                encrypted: false,
                unread: UnreadCounts::default(),
                membership: Membership::Joined,
                kind: photon_client::RoomKind::Room,
            },
            vec![],
        );
        let client = client.with_room(
            RoomSummary {
                kind: photon_client::RoomKind::Space {
                    children: Vec::new(),
                },
                ..support::room(SPACE, "Club")
            },
            vec![],
        );
        let client = client.with_devices(vec![AccountDevice {
            device_id: "PHONE".to_owned(),
            name: Some("Phone".to_owned()),
            last_seen_ms: None,
            last_seen_ip: None,
            trust: DeviceTrust::Unverified,
            current: false,
        }]);
        let port = FakePort::new(client);
        let (core, signed_out) = Core::new(port.clone());
        core.set_presence_refresh(std::time::Duration::ZERO);
        core.calls()
            .wire(Arc::new(port.call_builder()), support::call_spawn());
        Self {
            port,
            core: Arc::new(core),
            signed_out: Some(signed_out),
            shell: None,
            downloads: tempfile::tempdir().expect("temp dir"),
        }
    }

    fn shell(&mut self) -> Result<&mut Shell<FakeCore>, String> {
        self.shell.as_mut().ok_or_else(|| "no shell yet".to_owned())
    }

    /// Feed `message` to the shell. The task it returns is dropped: the core was already asked.
    fn send(&mut self, message: Message) -> Result<(), String> {
        drop(self.shell()?.update(message));
        Ok(())
    }

    /// Click the control labelled `label` on the screen the shell draws now.
    fn click(&mut self, label: &str) -> Result<(), String> {
        let icon = support::named_button(self.shell()?.view(), label);
        let messages: Vec<Message> = {
            let mut ui = iced_test::simulator(self.shell()?.view());
            if let Err(error) = ui.click(label) {
                let middle = icon.ok_or_else(|| format!("no control `{label}` to click: {error:?}"))?;
                ui.point_at(middle);
                ui.simulate(iced_test::simulator::click());
            }
            ui.into_messages().collect()
        };
        if messages.is_empty() {
            return Err(format!("clicking `{label}` sent nothing"));
        }
        for message in messages {
            self.send(message)?;
        }
        Ok(())
    }

    fn signed_in_shell(&mut self) -> Result<(), String> {
        let signed_out = self.signed_out.take().ok_or("already signed in")?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(|error| error.to_string())?;
        let request = PasswordSignIn {
            homeserver: HOMESERVER.to_owned(),
            username: USER.to_owned(),
            password: Password::new(PASSWORD.to_owned()),
        };
        let session = runtime
            .block_on(self.core.sign_in_password(signed_out, request))
            .map_err(|failed| failed.failure.to_string())?;
        self.shell = Some(Shell::without_session(Arc::clone(&self.core)));
        // What signing in starts is run too, so the room list is there to act on.
        support::send(
            self.shell()?,
            Message::SignInFinished(Handoff::new(Ok(session))),
        );
        Ok(())
    }

    /// Open the menu of [`ROOM`] and click its line `label`.
    fn pick_in_room_menu(&mut self, label: &str) -> Result<(), String> {
        let shell = self.shell()?;
        support::send(shell, Message::CoreChanged);
        let open = RoomMenuMsg::Open(RoomId::new(ROOM));
        support::send(shell, Message::RoomMenu(open));
        support::click(shell, label);
        Ok(())
    }

    /// Sign in and have someone call in [`ROOM`].
    fn called(&mut self) -> Result<(), String> {
        self.signed_in_shell()?;
        self.port
            .deliver_call_alert(CallAlert::Started(CallNotification {
                room_id: ROOM.to_owned(),
                room_name: "General".to_owned(),
                notification_id: "$ring".to_owned(),
                caller: CallMember {
                    user_id: "@bob:example.org".to_owned(),
                    display_name: None,
                    avatar: None,
                },
                ring: true,
                direct: true,
                by_name: false,
                intent: CallIntent::Audio,
                rings_for: Duration::from_mins(10),
            }));
        self.send(Message::CoreChanged)
    }

    /// Sign in with the room open and one message in it that the homeserver refused.
    fn show_an_unsent_message(&mut self) -> Result<(), String> {
        self.signed_in_shell()?;
        let client = self.port.client();
        client.leave_next_unsent(photon_client::SendFailure::TooLarge);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(|error| error.to_string())?;
        runtime.block_on(async {
            client
                .send_message(ROOM, "too long")
                .await
                .map_err(|error| error.to_string())?;
            self.port
                .open_room(ROOM.to_owned())
                .await
                .map_err(|error| error.to_string())
        })?;
        self.core.show_room(Some(ROOM));
        self.send(Message::CoreChanged)
    }

    /// Sign in with the room open and, in it, an answer to a message from long before.
    fn show_a_reply_to_an_old_message(&mut self) -> Result<(), String> {
        let mut answer = support::message_from_bob("answer", "that one");
        if let photon_client::ItemBody::Event(event) = &mut answer.body {
            event.in_reply_to = Some(photon_client::ReplyQuote {
                event_id: "$m0".to_owned(),
                quoted: None,
            });
        }
        drop(self.port.client().clone().with_history(
            ROOM,
            (0..8)
                .map(|at| support::message_from_bob(&format!("m{at}"), "long ago"))
                .chain([answer])
                .collect(),
        ));
        self.signed_in_shell()?;
        let shell = self.shell()?;
        support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
        // The room starts empty, so its history shows a page at a time.
        support::draw(shell);
        Ok(())
    }

    /// A window with nobody signed in.
    fn signed_out_shell(&mut self) -> Result<(), String> {
        let signed_out = self.signed_out.take().ok_or("already prepared")?;
        self.shell = Some(Shell::new(Arc::clone(&self.core), signed_out));
        Ok(())
    }

    fn type_server(&mut self) -> Result<(), String> {
        self.send(Message::SignIn(Field::Homeserver, HOMESERVER.to_owned()))
    }

    fn fill_form(&mut self) -> Result<(), String> {
        self.send(Message::SignIn(Field::Username, USER.to_owned()))?;
        self.send(Message::SignIn(Field::Password, PASSWORD.to_owned()))
    }
}

impl GuiHarness for Iced {
    fn way_in(action: UserAction) -> WayIn {
        IcedFrontend::way_in(action)
    }

    #[allow(clippy::too_many_lines, reason = "one arm for each action")]
    fn prepare(&mut self, action: UserAction) -> Result<(), String> {
        match action {
            UserAction::OpenRoom
            | UserAction::BrowseRooms
            | UserAction::ListSaved
            | UserAction::ExploreSpace
            | UserAction::FindPeople
            | UserAction::LinkDevice
            | UserAction::ManageSessions
            | UserAction::OpenServerPage
            | UserAction::MarkRoomUnread
            | UserAction::CopyRoomLink
            | UserAction::ShowRoomCode
            | UserAction::TagRoom
            | UserAction::OpenFriends
            | UserAction::ArchiveRoom
            | UserAction::SetOwnSection
            | UserAction::SearchMessages
            | UserAction::ShowMentions
            | UserAction::ShowPastCalls => {
                self.signed_in_shell()?;
            }
            UserAction::ReportMessage => {
                let said = support::message_from_bob("said", "buy now");
                drop(self.port.client().clone().with_history(ROOM, vec![said]));
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::draw(shell);
                let open = ReportMsg::Open(photon_api::EventId::new("$said"));
                support::send(shell, Message::Report(open));
            }
            UserAction::LeaveRoom => {
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::CoreChanged);
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::click(shell, "Room info");
            }
            UserAction::Forward => {
                let said = support::message_from_bob("said", "worth passing on");
                drop(self.port.client().clone().with_history(ROOM, vec![said]));
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::draw(shell);
                let open = ForwardMsg::Open(photon_api::EventId::new("$said"));
                support::send(shell, Message::Forward(open));
            }
            UserAction::MarkAllRead | UserAction::MarkRoomRead => {
                self.signed_in_shell()?;
                self.pick_in_room_menu(photon_iced::room_menu::MARK_UNREAD)?;
            }
            UserAction::VotePoll | UserAction::EndPoll => {
                let poll = support::own_poll("poll", "Lunch?", &["Noodles", "Soup"]);
                drop(self.port.client().clone().with_history(ROOM, vec![poll]));
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::draw(shell);
                if action == UserAction::EndPoll {
                    support::click(shell, END_POLL);
                }
            }
            UserAction::AnswerPlannedCall => {
                let plan = support::planned_call("plan", "Standup");
                drop(self.port.client().clone().with_history(ROOM, vec![plan]));
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::draw(shell);
            }
            UserAction::PlanCall => {
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                for message in [PlannedCallMsg::Open, PlannedCallMsg::Pick(0)] {
                    support::send(shell, Message::PlannedCall(message));
                }
            }
            UserAction::CreatePoll => {
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                for message in [
                    PollsMsg::Open,
                    PollsMsg::Question("Lunch?".to_owned()),
                    PollsMsg::Answer(0, "Noodles".to_owned()),
                    PollsMsg::Answer(1, "Soup".to_owned()),
                ] {
                    support::send(shell, Message::Polls(message));
                }
            }
            UserAction::SendLater => {
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                let typed = Action::Edit(Edit::Insert('a'));
                support::send(shell, Message::Composer(ComposerMsg::Edit(typed)));
                support::send(shell, Message::SendLater(SendLaterMsg::Open));
                let at = SendLaterMsg::Pick(SendAt::Typed("23:59".to_owned()));
                support::send(shell, Message::SendLater(at));
                support::send(shell, Message::SendLater(SendLaterMsg::Open));
            }
            UserAction::OrderRoom => {
                // Another favourite, to move past.
                let mut other = support::room("!other:example.org", "Other");
                other.marks.tag = photon_client::RoomTag::Favourite;
                drop(self.port.client().clone().with_room(other, vec![]));
                self.signed_in_shell()?;
            }
            UserAction::AskToJoin => {
                let room = photon_client::FoundRoom {
                    room_id: "!asking:other.org".to_owned(),
                    name: Some("Asking".to_owned()),
                    topic: None,
                    avatar: None,
                    people: 2,
                    space: false,
                    entry: photon_client::RoomEntry::InviteOnly,
                    requests: photon_client::JoinRequests::Open,
                    joined: false,
                };
                drop(self.port.client().clone().with_room_elsewhere(ASKING, room));
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::add_room(shell, "Join room");
                let address = JoinMsg::Address(ASKING.to_owned());
                support::send(shell, Message::Join(address));
                support::click(shell, "Look up");
            }
            UserAction::JoinRoom => {
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::add_room(shell, "Join room");
                let address = JoinMsg::Address(ELSEWHERE.to_owned());
                support::send(shell, Message::Join(address));
                support::click(shell, "Look up");
            }
            UserAction::AskForKey => {
                self.signed_in_shell()?;
                self.send(Message::OpenRoom(RoomId::new(ROOM)))?;
            }
            UserAction::JoinListedRooms => {
                let listed = |name: &str| photon_client::ListedRoom {
                    room_id: format!("!{name}:example.org"),
                    alias: Some(format!("#{name}:example.org")),
                    name: Some(name.to_owned()),
                    topic: None,
                    avatar: None,
                    people: 3,
                    via: Vec::new(),
                };
                let rooms = vec![listed("one"), listed("two")];
                drop(self.port.client().clone().with_space_rooms(SPACE, rooms));
                self.signed_in_shell()?;
                let open = Message::Explore(ExploreMsg::Space(RoomId::new(SPACE)));
                support::send(self.shell()?, open);
            }
            UserAction::ExportChat => {
                self.signed_in_shell()?;
                let shell = self.shell()?;
                let folder = std::env::temp_dir().join("photon-export-coverage");
                shell.core().use_downloads(Some(folder), std::sync::Arc::new(|_| Ok(())));
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::click(shell, "Room info");
                // The panel is longer than this window, so its button may be out of view.
                support::send(shell, Message::Export(ExportMsg::Open(RoomId::new(ROOM))));
            }
            UserAction::MarkUnreadFrom
            | UserAction::SaveMessage
            | UserAction::RemindMe
            | UserAction::SeeEdits
            | UserAction::ViewSource => {
                let said = support::message_from_bob("said", "hello");
                drop(self.port.client().clone().with_history(ROOM, vec![said]));
                self.signed_in_shell()?;
                support::send(self.shell()?, Message::OpenRoom(RoomId::new(ROOM)));
            }
            UserAction::ReadFile => {
                let notes = photon_client::ItemContent::File {
                    name: "notes.txt".to_owned(),
                    caption: None,
                    size: Some(3),
                    media: photon_client::Media::plain("mxc://example.org/notes"),
                };
                let mut sent = support::message_from_bob("notes", "");
                if let photon_client::ItemBody::Event(event) = &mut sent.body {
                    event.content = notes;
                }
                drop(self.port.client().clone().with_history(ROOM, vec![sent]));
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::draw(shell);
            }
            UserAction::ListThreads
            | UserAction::PinMessage
            | UserAction::PlayVideo
            | UserAction::WriteOutVoice
            | UserAction::PlayVoice
            | UserAction::RecordVideo
            | UserAction::RecordVoice
            | UserAction::ToggleRoomFiles
            | UserAction::ToggleRoomInfo => {
                self.signed_in_shell()?;
                support::send(self.shell()?, Message::OpenRoom(RoomId::new(ROOM)));
            }
            UserAction::SwitchAccount | UserAction::AddAccount => {
                let client = self.port.client().clone();
                drop(client.with_other_account("@work:example.org"));
                self.signed_in_shell()?;
                support::send(self.shell()?, Message::Accounts(AccountsMsg::Open));
            }
            UserAction::SetForum | UserAction::SetRoomNotify => {
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::click(shell, "Room info");
            }
            UserAction::ChangeAddresses => {
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::click(shell, "Room info");
                support::click(shell, "Addresses");
            }
            UserAction::EditRoom => {
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::click(shell, "Room info");
                support::click(shell, "Edit");
                let name = RoomInfoMsg::Name("Games".to_owned());
                support::send(shell, Message::RoomInfo(name));
            }
            UserAction::ArrangeSpace => {
                let child = photon_client::SpaceChild {
                    room_id: ROOM.to_owned(),
                    name: None,
                    avatar: None,
                    order: None,
                    joined: true,
                };
                self.port.client().set_space_children(
                    SPACE,
                    photon_client::SpaceChildren {
                        children: vec![child],
                        may_change: true,
                    },
                );
                self.signed_in_shell()?;
                let space = RoomInfoMsg::Space(RoomId::new(SPACE));
                support::send(self.shell()?, Message::RoomInfo(space));
            }
            UserAction::CreateSpace => {
                self.signed_in_shell()?;
                self.send(Message::Dialog(DialogMsg::OpenCreateSpace))?;
                self.send(Message::Dialog(DialogMsg::Name("Work".to_owned())))?;
            }
            UserAction::AnswerJoinRequest => {
                let carol = photon_client::JoinRequest {
                    user_id: "@carol:example.org".to_owned(),
                    display_name: None,
                    avatar: None,
                    reason: None,
                };
                self.port.client().set_asking(ROOM, vec![carol]);
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::click(shell, "Room info");
            }
            UserAction::InvitePerson => {
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                support::click(shell, "Room info");
                support::click(shell, "Invite");
            }
            UserAction::SetFriend => {
                self.signed_in_shell()?;
                let bob = photon_api::UserId::new("@bob:example.org");
                support::send(self.shell()?, Message::OpenProfile(bob));
            }
            UserAction::IgnorePerson | UserAction::MutePerson => {
                self.signed_in_shell()?;
                let bob = photon_api::UserId::new("@bob:example.org");
                self.send(Message::OpenProfile(bob))?;
            }
            UserAction::ModeratePerson => {
                let member = |user_id: &str, power_level| photon_client::RoomMember {
                    user_id: user_id.to_owned(),
                    display_name: None,
                    avatar: None,
                    power_level,
                };
                let members = vec![member(USER, 100), member("@bob:example.org", 0)];
                drop(self.port.client().clone().with_members(ROOM, members));
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                let bob = photon_api::UserId::new("@bob:example.org");
                support::send(shell, Message::OpenProfile(bob));
                support::click(shell, "Remove from room");
            }
            UserAction::ChangeGroup => {
                let raiders = photon_client::Group {
                    name: "Raiders".to_owned(),
                    members: vec!["@bob:example.org".to_owned()],
                };
                drop(self.port.client().clone().with_groups(ROOM, vec![raiders]));
                self.signed_in_shell()?;
                let shell = self.shell()?;
                support::send(shell, Message::OpenRoom(RoomId::new(ROOM)));
                let bob = photon_api::UserId::new("@bob:example.org");
                support::send(shell, Message::OpenProfile(bob));
            }
            UserAction::AcceptSession => {
                self.port.client().sign_in_elsewhere("NEW", Some("Phone"));
                self.signed_in_shell()?;
                support::send(self.shell()?, Message::CoreChanged);
            }
            UserAction::RenameSession | UserAction::EndSession | UserAction::VerifySession => {
                self.signed_in_shell()?;
                support::send(self.shell()?, Message::Sessions(SessionsMsg::Open));
            }
            UserAction::ChangeRecoveryKey
            | UserAction::CheckRecoveryKey
            | UserAction::ExportRoomKeys
            | UserAction::ImportRoomKeys => {
                let status = photon_client::EncryptionStatus {
                    recovery: photon_client::RecoveryStatus::Enabled,
                    backup: photon_client::BackupStatus::Disabled,
                    older_history: photon_client::OlderHistory::Available,
                };
                self.port.client().set_encryption_status(status);
                self.signed_in_shell()?;
                let folder = self.downloads.path().to_owned();
                let shell = self.shell()?;
                shell
                    .core()
                    .use_downloads(Some(folder), std::sync::Arc::new(|_| Ok(())));
                support::send(shell, Message::Encryption(EncryptionMsg::Toggle));
            }
            UserAction::ResetIdentity => {
                self.signed_in_shell()?;
                self.send(Message::IdentityReset(IdentityResetMsg::Ask))?;
            }
            UserAction::AnswerCall | UserAction::DeclineCall => self.called()?,
            UserAction::RaiseHand
            | UserAction::ReactInCall
            | UserAction::RecordCall
            | UserAction::ShowCaptions => {
                self.called()?;
                self.core
                    .use_speech_model(Arc::new(photon_platform::fake::FakeCaptioner::default()), None);
                self.core
                    .use_recorder(Arc::new(photon_platform::fake::FakeRecorder::default()));
                support::click(self.shell()?, "Join");
                support::settle_shows(self.shell()?, "In the call.");
                self.take_requests();
            }
            UserAction::RetryPausedMedia => {
                self.called()?;
                support::click(self.shell()?, "Join");
                support::settle_shows(self.shell()?, "In the call.");
                self.port.pause_call_media(PausedMedia {
                    participant: ParticipantId {
                        user_id: "@bob:example.org".to_owned(),
                        device_id: "BOB".to_owned(),
                    },
                    track: TrackKind::Camera,
                    can_retry: true,
                });
                support::settle_shows(self.shell()?, RETRY_PAUSED);
                self.take_requests();
            }
            UserAction::RetrySend | UserAction::DeleteUnsent => self.show_an_unsent_message()?,
            UserAction::AcceptIdentity => {
                self.signed_in_shell()?;
                support::send(self.shell()?, Message::OpenRoom(RoomId::new(ROOM)));
                let changed = photon_client::ChangedIdentity {
                    user_id: "@bob:example.org".to_owned(),
                    name: "Bob".to_owned(),
                    was_verified: false,
                };
                self.port.client().set_changed_identities(ROOM, vec![changed]);
                self.send(Message::CoreChanged)?;
            }
            UserAction::ShowMessage
            | UserAction::BackToReply
            | UserAction::LoadNewer
            | UserAction::ShowLatest
            | UserAction::JumpToDate => {
                self.show_a_reply_to_an_old_message()?;
                if action != UserAction::ShowMessage {
                    support::click(self.shell()?, OLD_QUOTE);
                }
            }
            UserAction::SignInPassword | UserAction::SignInSso | UserAction::SignInWithPhone => {
                self.signed_out_shell()?;
                self.type_server()?;
                support::click(self.shell()?, "Continue");
            }
            _ => self.signed_out_shell()?,
        }
        Ok(())
    }

    #[deny(clippy::wildcard_enum_match_arm)]
    #[allow(clippy::too_many_lines, reason = "one arm for each action")]
    fn perform(&mut self, action: UserAction, _: WayIn) -> Result<Drive, String> {
        match action {
            UserAction::FindServer => {
                self.type_server()?;
                self.click("Continue")?;
            }
            UserAction::SignInPassword => {
                self.fill_form()?;
                self.click("Sign in")?;
            }
            UserAction::SignInSso => {
                self.click("Sign in with SSO")?;
            }
            UserAction::SignInWithPhone => {
                // Asked, but not run on: it would wait for a phone.
                let _ = self.shell()?.update(Message::PhoneSignIn(PhoneSignInMsg::Start));
            }
            UserAction::OpenRoom => self.send(Message::OpenRoom(RoomId::new(ROOM)))?,
            UserAction::ReportMessage => self.click(photon_iced::report::SEND)?,
            // The card's Leave waits on a check, so what each click starts is run.
            UserAction::LeaveRoom => {
                let shell = self.shell()?;
                support::click(shell, "Leave room");
                support::click(shell, "Leave");
            }
            UserAction::MarkAllRead => {
                let shell = self.shell()?;
                support::send(shell, Message::RoomFilter(FilterMsg::Open));
                support::click(shell, photon_iced::room_filter::MARK_ALL_READ);
            }
            UserAction::MarkRoomRead => {
                self.pick_in_room_menu(photon_iced::room_menu::MARK_READ)?;
            }
            UserAction::MarkRoomUnread => {
                self.pick_in_room_menu(photon_iced::room_menu::MARK_UNREAD)?;
            }
            UserAction::ArchiveRoom => self.pick_in_room_menu(photon_iced::room_menu::ARCHIVE)?,
            UserAction::CopyRoomLink => self.pick_in_room_menu(photon_iced::room_menu::COPY_LINK)?,
            UserAction::ShowRoomCode => self.pick_in_room_menu(photon_iced::room_menu::SHOW_CODE)?,
            UserAction::SetOwnSection => {
                self.pick_in_room_menu(photon_iced::room_menu::OWN_SECTION)?;
                let shell = self.shell()?;
                let typed = RoomMenuMsg::NewSection("Work".to_owned());
                support::send(shell, Message::RoomMenu(typed));
                support::click(shell, photon_iced::room_menu::ADD_SECTION);
            }
            UserAction::TagRoom => self.pick_in_room_menu(photon_iced::room_menu::FAVOURITE)?,
            UserAction::OrderRoom => {
                self.pick_in_room_menu(photon_iced::room_menu::FAVOURITE)?;
                self.pick_in_room_menu(photon_iced::room_menu::MOVE_DOWN)?;
            }
            // The join is asked of the port by the task the click starts, so that runs too.
            UserAction::AnswerCall => support::click(self.shell()?, "Join"),
            UserAction::DeclineCall => self.click("Decline")?,
            UserAction::RaiseHand => support::click(self.shell()?, "Raise hand"),
            UserAction::RecordCall => {
                support::click(self.shell()?, "Record");
                support::click(self.shell()?, "Start recording");
            }
            UserAction::ShowCaptions => support::click(self.shell()?, "Captions"),
            UserAction::ReactInCall => {
                support::click(self.shell()?, "React");
                support::click(self.shell()?, "\u{1f44d}");
            }
            UserAction::AcceptIdentity => self.click(photon_iced::identity::ACCEPT)?,
            UserAction::RetryPausedMedia => support::click(self.shell()?, RETRY_PAUSED),
            UserAction::RetrySend => self.click(photon_iced::unsent::RETRY)?,
            UserAction::DeleteUnsent => self.click(photon_iced::unsent::DELETE)?,
            UserAction::SearchMessages => {
                let shell = self.shell()?;
                support::send(shell, Message::Search(SearchMsg::Open));
                let typed = SearchMsg::Typed("that".to_owned());
                support::send(self.shell()?, Message::Search(typed));
            }
            UserAction::ShowMentions => {
                support::click(self.shell()?, photon_iced::search::MENTIONS);
            }
            UserAction::ShowPastCalls => {
                support::click(self.shell()?, photon_iced::past_calls::CALLS);
            }
            // The search waits for a pause in the typing, so what the typing starts is run.
            UserAction::FindPeople => {
                self.click("Add or find a room")?;
                self.click("Start chat")?;
                let typed = Message::Dialog(DialogMsg::User("bob".to_owned()));
                support::send(self.shell()?, typed);
            }
            UserAction::BrowseRooms => {
                self.click("Add or find a room")?;
                self.click("Public rooms")?;
            }
            UserAction::ArrangeSpaces => {
                self.send(Message::SpaceFolders(SpaceFoldersMsg::Open))?;
                self.click(photon_iced::space_folders::NEW)?;
            }
            UserAction::ExploreSpace => {
                let space = RoomId::new(SPACE);
                self.send(Message::Explore(ExploreMsg::Space(space)))?;
            }
            UserAction::JoinListedRooms => {
                support::click(self.shell()?, "Join these 2 rooms");
            }
            UserAction::VotePoll => self.click("Noodles")?,
            UserAction::EndPoll => self.click(END_NOW)?,
            UserAction::PlanCall => self.click(SEND_PLAN)?,
            UserAction::AnswerPlannedCall => self.click(&format!("{GOING} 0"))?,
            UserAction::CreatePoll => self.click(START)?,
            // It is written down before it goes, so what the click starts is run.
            UserAction::SendLater => {
                support::click(self.shell()?, photon_iced::send_later::SEND_NOW);
            }
            UserAction::Forward => self.click("Send")?,
            UserAction::JoinRoom => self.click("Join anyway")?,
            UserAction::AskToJoin => self.click("Ask to join")?,
            UserAction::JumpToDate => {
                self.send(Message::JumpDate(photon_iced::jump_date::JumpDateMsg::Open))?;
                self.click("The beginning")?;
            }
            UserAction::ShowMessage => {
                support::click(self.shell()?, OLD_QUOTE);
            }
            UserAction::BackToReply => {
                support::click(self.shell()?, photon_iced::jump::BACK_TO_REPLY);
            }
            UserAction::LoadNewer => support::click(self.shell()?, photon_iced::jump::LOAD_NEWER),
            UserAction::ShowLatest => support::click(self.shell()?, photon_iced::jump::SHOW_LATEST),
            UserAction::ListThreads => self.click("Threads")?,
            UserAction::PinMessage => {
                let event = photon_api::EventId::new(PINNABLE);
                self.send(Message::Pins(PinsMsg::Set { event, pinned: true }))?;
            }
            UserAction::MarkUnreadFrom => {
                let event = photon_api::EventId::new("$said");
                let shell = self.shell()?;
                // The room starts empty, so its history shows a page at a time.
                support::draw(shell);
                support::send(shell, Message::UnreadFrom(event));
            }
            UserAction::ToggleRoomInfo => self.click("Room info")?,
            UserAction::PlayVideo => {
                let key = photon_api::media::MediaKey::new("mxc://example.org/video");
                self.send(Message::Video(VideoMsg::Play(key)))?;
            }
            UserAction::WriteOutVoice => {
                let key = photon_api::media::MediaKey::new("mxc://example.org/voice");
                self.send(Message::VoiceMessage(VoiceMessageMsg::WriteOut { key, fetch: false }))?;
            }
            UserAction::PlayVoice => {
                let key = photon_api::media::MediaKey::new("mxc://example.org/voice");
                self.send(Message::VoiceMessage(VoiceMessageMsg::Play { key, from: None }))?;
            }
            UserAction::RecordVideo => {
                self.send(Message::VideoRecording(VideoRecordingMsg::Record(photon_api::video_recording::FilmSource::Camera)))?;
            }
            UserAction::RecordVoice => {
                self.send(Message::VoiceRecording(VoiceRecordingMsg::Record))?;
            }
            UserAction::AskForKey => {
                let ask = photon_iced::unreadable::UnreadableMsg::Ask(photon_api::EventId::new("$locked"));
                self.send(Message::Unreadable(ask))?;
            }
            UserAction::SaveMessage => {
                let event = photon_api::EventId::new("$said");
                // The change waits its turn, so what this starts is run.
                let save = SavedMsg::Set { event, saved: true };
                support::send(self.shell()?, Message::Saved(save));
            }
            UserAction::RemindMe => {
                let event = photon_api::EventId::new("$said");
                let open = RemindMsg::Open { room: None, event };
                self.send(Message::Remind(open))?;
                let at = RemindMsg::Pick(SendAt::Typed("23:59".to_owned()));
                support::send(self.shell()?, Message::Remind(at));
            }
            UserAction::ListSaved => self.click("Saved messages")?,
            UserAction::ExportChat => support::click(self.shell()?, "Export"),
            UserAction::SeeEdits => {
                let open = EditsMsg::Open(photon_api::EventId::new("$said"));
                self.send(Message::Edits(open))?;
            }
            UserAction::ToggleRoomFiles => self.click("Files")?,
            UserAction::ViewSource => {
                let open = SourceMsg::Open(photon_api::EventId::new("$said"));
                self.send(Message::Source(open))?;
            }
            UserAction::ReadFile => support::click(self.shell()?, photon_iced::text_file::READ),
            // Sent, as the choice may be out of view in this window.
            UserAction::SetRoomNotify => {
                let mute = RoomInfoMsg::Notify(Some(photon_api::room_notify::NotifyMode::Mute));
                support::send(self.shell()?, Message::RoomInfo(mute));
            }
            UserAction::ArrangeSpace => support::click(self.shell()?, "Remove"),
            UserAction::CreateSpace => self.click("Create space")?,
            UserAction::AnswerJoinRequest => support::click(self.shell()?, "Let in"),
            UserAction::InvitePerson => {
                let pick = RoomInfoMsg::PickPerson(photon_api::UserId::new("@bob:example.org"));
                self.send(Message::RoomInfo(pick))?;
            }
            UserAction::ModeratePerson => self.click("Remove")?,
            UserAction::ChangeGroup => self.click("@Raiders ×")?,
            UserAction::IgnorePerson => self.click("Ignore")?,
            UserAction::SetFriend => self.click("Add friend")?,
            UserAction::OpenFriends => self.click("Friends")?,
            // Saved by the task it starts, so that has to run.
            UserAction::MutePerson => {
                support::click(self.shell()?, "Mute notifications from them");
            }
            UserAction::ManageSessions => self.send(Message::Sessions(SessionsMsg::Open))?,
            UserAction::AcceptSession => self.click(photon_iced::new_sessions::MINE)?,
            UserAction::LinkDevice => {
                // Asked, but not run on: it would wait for a phone.
                let _ = self.shell()?.update(Message::LinkDevice(LinkMsg::Start));
            }
            UserAction::RenameSession => {
                let shell = self.shell()?;
                support::click(shell, "Rename");
                let typed = SessionsMsg::Name("Laptop".to_owned());
                support::send(shell, Message::Sessions(typed));
                support::click(shell, "Save");
            }
            UserAction::EndSession => {
                let shell = self.shell()?;
                support::click(shell, "Sign out…");
                support::click(shell, "Sign it out");
            }
            UserAction::OpenServerPage => {
                let press = photon_iced::settings::SettingsMsg::Edit {
                    page: "account",
                    row: "server-page",
                    edit: photon_api::settings::Edit::Action("open-server-page"),
                };
                self.send(Message::Settings(press))?;
                self.send(Message::CoreChanged)?;
            }
            UserAction::VerifySession => support::click(self.shell()?, "Verify"),
            UserAction::ChangeRecoveryKey => {
                let shell = self.shell()?;
                support::click(shell, photon_iced::keys::ASK_CHANGE);
                support::click(shell, photon_iced::keys::CHANGE);
            }
            UserAction::ImportRoomKeys => {
                let file = self.downloads.path().join("keys.txt");
                std::fs::write(&file, "-----BEGIN MEGOLM SESSION DATA-----\n")
                    .map_err(|error| error.to_string())?;
                let shell = self.shell()?;
                support::send(shell, Message::Keys(KeysMsg::ImportChosen(Ok(vec![file]))));
                let typed = photon_api::encryption::RecoveryKey::new("pass".to_owned());
                let typed = photon_iced::shell::Handoff::new(typed);
                support::send(shell, Message::Keys(KeysMsg::Passphrase(typed)));
                support::click(shell, photon_iced::keys::IMPORT);
            }
            UserAction::CheckRecoveryKey => {
                let shell = self.shell()?;
                support::click(shell, photon_iced::key_check::ASK);
                let typed = photon_api::encryption::RecoveryKey::new("key".to_owned());
                let typed = photon_iced::key_check::KeyCheckMsg::Typed(Handoff::new(typed));
                support::send(shell, Message::KeyCheck(typed));
                support::click(shell, photon_iced::key_check::CHECK);
            }
            UserAction::ExportRoomKeys => {
                let shell = self.shell()?;
                support::click(shell, photon_iced::keys::ASK_EXPORT);
                for field in [KeysMsg::Passphrase, KeysMsg::Again] {
                    let typed = photon_api::encryption::RecoveryKey::new("pass".to_owned());
                    let typed = photon_iced::shell::Handoff::new(typed);
                    support::send(shell, Message::Keys(field(typed)));
                }
                support::click(shell, photon_iced::keys::EXPORT);
            }
            UserAction::SwitchAccount => support::click(self.shell()?, "Use @work:example.org"),
            UserAction::AddAccount => support::click(self.shell()?, photon_iced::accounts::ADD),
            UserAction::ResetIdentity => {
                support::click(self.shell()?, photon_iced::identity_reset::RESET);
            }
            // The homeserver is asked once the save runs.
            UserAction::EditRoom => support::click(self.shell()?, "Save"),
            UserAction::SetForum => {
                support::click(self.shell()?, "Edit");
                support::click(self.shell()?, photon_iced::forum::MAKE_FORUM);
            }
            UserAction::ChangeAddresses => support::click(self.shell()?, "Put it in the list"),
            // Named one by one: a new action does not build here until the harness drives it.
            UserAction::CancelSignIn
            | UserAction::SignOut
            | UserAction::UnlockStore
            | UserAction::ForgetSavedSignIn
            | UserAction::NextRoom
            | UserAction::PreviousRoom
            | UserAction::NextUnreadRoom
            | UserAction::PreviousUnreadRoom
            | UserAction::NextMention
            | UserAction::NextSpace
            | UserAction::PreviousSpace
            | UserAction::RoomBack
            | UserAction::RoomForward
            | UserAction::OpenSwitcher
            | UserAction::PickSpace
            | UserAction::FilterRooms
            | UserAction::SortRooms
            | UserAction::FoldSection
            | UserAction::HideSpaces
            | UserAction::PushToTalk
            | UserAction::SetCallTopic
            | UserAction::CopyCallLink
            | UserAction::ToggleRoomList
            | UserAction::CreateRoom
            | UserAction::StartDm
            | UserAction::AcceptInvite
            | UserAction::DeclineInvite
            | UserAction::EditDraft
            | UserAction::PickCommand
            | UserAction::FixSpelling
            | UserAction::LearnWord
            | UserAction::OpenEmojiCard
            | UserAction::PickEmoji
            | UserAction::SendSticker
            | UserAction::UsePack
            | UserAction::HidePack
            | UserAction::OpenRoomPacks
            | UserAction::ChangePack
            | UserAction::EditPicture
            | UserAction::PickMention
            | UserAction::Send
            | UserAction::Reply
            | UserAction::Edit
            | UserAction::Delete
            | UserAction::CopyCode
            | UserAction::ReadAloud
            | UserAction::TranslateMessage
            | UserAction::RevealSpoiler
            | UserAction::HideEmoji
            | UserAction::UncoverMessage
            | UserAction::React
            | UserAction::OpenThread
            | UserAction::AttachFile
            | UserAction::PastePicture
            | UserAction::TakeScreenshot
            | UserAction::SaveFile
            | UserAction::ShowSavedFile
            | UserAction::ViewPicture
            | UserAction::CopyMessages
            | UserAction::CopyPermalink
            | UserAction::OpenLink
            | UserAction::LoadOlder
            | UserAction::JoinOrLeaveCall
            | UserAction::PlayCallSound
            | UserAction::SetStage
            | UserAction::LetSpeak
            | UserAction::SplitCall
            | UserAction::MoveToGroup
            | UserAction::EndGroups
            | UserAction::ToggleMicrophone
            | UserAction::ToggleDeafen
            | UserAction::AskToMute
            | UserAction::LockCall
            | UserAction::LetIntoCall
            | UserAction::TakeOutOfCall
            // tests/direct_files.rs drives this: it goes on until the file is there.
            | UserAction::HandOverFile
            // tests/watch_together.rs drives these: they are said between the call's devices.
            | UserAction::ShowVideoToCall
            | UserAction::WatchTogether
            | UserAction::DismissMuteAsk
            | UserAction::ToggleCamera
            | UserAction::CheckDevices
            | UserAction::PickDevice
            | UserAction::ToggleScreenShare
            | UserAction::ShareCamera
            | UserAction::SharePart
            | UserAction::ToggleObsShare
            | UserAction::NextShareAudio
            | UserAction::ShareSound
            | UserAction::PauseShare
            | UserAction::SaveClip
            | UserAction::FollowActiveTab
            | UserAction::ToggleWatchChat
            | UserAction::PreviewShare
            | UserAction::WatchShare
            | UserAction::DrawOnShare
            | UserAction::ControlScreen
            | UserAction::LetControlScreen
            | UserAction::SetParticipantVolume
            | UserAction::HideCallReactions
            | UserAction::HearFirst
            | UserAction::CloseRoom
            | UserAction::OpenProfile
            | UserAction::EditProfile
            | UserAction::ToggleMemberList
            | UserAction::SetPresence
            | UserAction::PutOffKeyCheck
            | UserAction::TellWhenOnline
            // It runs for as long as they ring.
            | UserAction::RingPerson
            | UserAction::StartVerification
            | UserAction::AnswerVerification
            | UserAction::SetUpRecovery
            | UserAction::RestoreRecovery
            | UserAction::OpenSettings
            | UserAction::EditSetting
            // tests/app_lock.rs drives these: they ask nothing of the client.
            | UserAction::LockApp
            | UserAction::UnlockApp
            | UserAction::ChangePin
            | UserAction::PickMessage
            | UserAction::SaveDiagnostics
            | UserAction::ShowShortcuts => {
                return Ok(Drive::NotDriven("the iced harness does not drive it yet"));
            }
        }
        Ok(Drive::Done)
    }

    fn take_requests(&mut self) -> Vec<&'static str> {
        self.port.take_requests()
    }
}

#[test]
fn iced_drives_every_action_it_maps_and_declines_the_rest_with_a_reason() {
    let coverage = actions_contract(Iced::new).unwrap_or_else(|failures| panic!("{failures}"));
    let covered: Vec<_> = coverage.covered().map(UserAction::name).collect();
    let expected = [
        "FindServer",
        "SignInPassword",
        "SignInSso",
        "SignInWithPhone",
        "SwitchAccount",
        "AddAccount",
        "OpenRoom",
        "LeaveRoom",
        "ReportMessage",
        "MarkAllRead",
        "MarkRoomRead",
        "MarkRoomUnread",
        "CopyRoomLink",
        "ShowRoomCode",
        "TagRoom",
        "ArchiveRoom",
        "SetOwnSection",
        "OrderRoom",
        "FindPeople",
        "BrowseRooms",
        "ExploreSpace",
        "JoinListedRooms",
        "Forward",
        "JoinRoom",
        "AskToJoin",
        "SendLater",
        "RetrySend",
        "DeleteUnsent",
        "VotePoll",
        "EndPoll",
        "CreatePoll",
        "PlanCall",
        "AnswerPlannedCall",
        "PlayVideo",
        "PlayVoice",
        "ReadFile",
        "ShowMessage",
        "BackToReply",
        "LoadNewer",
        "ShowLatest",
        "JumpToDate",
        "SearchMessages",
        "ShowMentions",
        "AnswerCall",
        "DeclineCall",
        "RetryPausedMedia",
        "RaiseHand",
        "ReactInCall",
        "RecordCall",
        "ListThreads",
        "PinMessage",
        "MarkUnreadFrom",
        "ToggleRoomInfo",
        "SaveMessage",
        "RemindMe",
        "ListSaved",
        "ExportChat",
        "SeeEdits",
        "ToggleRoomFiles",
        "ViewSource",
        "AskForKey",
        "EditRoom",
        "ChangeAddresses",
        "SetForum",
        "SetRoomNotify",
        "ArrangeSpace",
        "CreateSpace",
        "InvitePerson",
        "AnswerJoinRequest",
        "ModeratePerson",
        "ChangeGroup",
        "IgnorePerson",
        "SetFriend",
        "OpenFriends",
        "MutePerson",
        "ManageSessions",
        "AcceptSession",
        "RenameSession",
        "LinkDevice",
        "EndSession",
        "OpenServerPage",
        "VerifySession",
        "AcceptIdentity",
        "ChangeRecoveryKey",
        "CheckRecoveryKey",
        "ExportRoomKeys",
        "ImportRoomKeys",
        "ResetIdentity",
    ];
    assert_eq!(covered, expected);
    for (action, why) in coverage.declined() {
        assert!(
            !why.is_empty(),
            "{} is declined without a reason",
            action.name()
        );
    }
}
