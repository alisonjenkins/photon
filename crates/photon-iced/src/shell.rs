//! The iced application over any `PhotonCore`.
//!
//! The core publishes each area's view-model in an `Observable` and calls the UI wake hook
//! when one changes. The shell turns that hook into a [`Message::CoreChanged`], copies every
//! view-model that moved into the [`IcedFrontend`], and `view()` draws what the frontend holds.

use iced::Widget as _;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use elementium_platform::ui_wake;
use iced::widget::{column, text};
use iced::{Element, Subscription, Task};
use photon_api::calls::{Call, Idle, JoinFailed, Joined};
use photon_api::capabilities::CanEdit;
use photon_api::encryption::direct_person;
use photon_api::events::{Event, EventSink, Surface};
use photon_api::frontend::{
    CallView, ComposerView, EncryptionView, KeymapView, MembersView, NotYetBuilt, ProfileView,
    Reason, RoomListView, SettingsView, SignInView, TimelineView,
};
use photon_api::keymap::Action;
use photon_api::rooms::{RoomOpenState, RoomsFailure};
use photon_api::session::{
    Session, SessionSlot, SignInFailed, SignOutStage, SignOutStep, SignedIn, SignedOut,
    SignedOutAgain,
};
use photon_api::timeline::TimelineError;
use photon_api::vault::VaultSlot;
use photon_api::{DraftId, EventId, Frontend, Millis, PhotonCore, RoomId, UserId};

use crate::IcedFrontend;
use crate::alerts::Alerts;
use crate::call_bar::CallBarMsg;
use crate::cards::{self, CardsMsg};
use crate::composer::{self, ComposerMsg, Editing, Reply};
use crate::device_picker::DevicePickerMsg;
use crate::dialogs::{DialogMsg, NAME_FIELD, Request, USER_FIELD};
use crate::encryption::{EncryptionMsg, EncryptionRequest};
use crate::events::{Inbox, SAVE_DIAGNOSTICS_NOT_BUILT};
use crate::mentions::MentionMsg;
use crate::panels::{self, PanelMsg};
use crate::profile::ProfileMsg;
use crate::settings::SettingsMsg;
use crate::share::ShareMsg;
use crate::shortcuts::{Pressed, ShortcutsMsg};
use crate::sign_in::Field;
use crate::sign_out::SignOutMsg;
use crate::stage::{StageMsg, VolumeChange};
use crate::timeline::{TimelineMsg, TimelineRequest};
use crate::vault_gate::{GateArea, GateMsg};

/// What the shell reacts to.
// Not `Eq`: the composer's editor actions carry pointer positions.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// The core published something new.
    CoreChanged,
    /// Close the window and end the app.
    Quit,
    /// Text typed into a sign-in field.
    SignIn(Field, String),
    /// Send the sign-in form to the core.
    SubmitSignIn,
    /// Sign in through the homeserver's single sign-on, in the user's browser.
    SubmitSso,
    /// Stop a single sign-on that waits on the browser.
    CancelSso,
    /// A sign-in ended, with the session it hands back.
    SignInFinished(Handoff<Result<Session<SignedIn>, SignInFailed>>),
    /// The restore of the saved session ended, signed in or not.
    Restored(Handoff<SessionSlot>),
    /// The room list stream opened, or could not.
    RoomListStarted(Result<(), RoomsFailure>),
    /// The user picked a room.
    OpenRoom(RoomId),
    /// A room finished opening, or could not.
    RoomOpened(Result<RoomId, RoomsFailure>),
    /// Join (`true`) or turn down the invite to a room.
    AnswerInvite(RoomId, bool),
    /// An invite answer ended, or could not.
    InviteAnswered(Result<(), RoomsFailure>),
    /// Tab: move keyboard focus to the next text field.
    FocusNext,
    /// Shift+Tab: move keyboard focus to the previous text field.
    FocusPrevious,
    /// Something on the settings screen.
    Settings(SettingsMsg),
    /// Something on the cards layer.
    Cards(CardsMsg),
    /// Something in the create-room or start-chat dialog.
    Dialog(DialogMsg),
    /// The dialog's room or chat was made, or could not be.
    DialogDone(Result<RoomId, RoomsFailure>),
    /// Something on the @mention picker.
    Mention(MentionMsg),
    /// Something on the encryption panel, or a core call it made that ended.
    Encryption(EncryptionMsg),
    /// Something in the composer.
    Composer(ComposerMsg),
    /// A task ended with nothing to report.
    Done,
    /// Something in the timeline.
    Timeline(TimelineMsg),
    /// A reaction or delete asked for ended, done or not; `failed` is the line to show if
    /// it failed.
    TimelineActed {
        failed: &'static str,
        result: Result<(), TimelineError>,
    },
    /// Open a person's profile card: their name was clicked.
    OpenProfile(UserId),
    /// The open profile card's fetch ended; the core has published what it found.
    ProfileFetched,
    /// Close the profile card.
    CloseProfile,
    /// Open the open room's member list.
    OpenMembers,
    /// The member list's read ended; the core has published what it found.
    MembersRead,
    /// Close the member list.
    CloseMembers,
    /// Something on the profile editor, or a save it started that ended.
    Profile(ProfileMsg),
    /// Something on the passphrase prompt, or a gate step that ended.
    Gate(GateMsg),
    /// Something on the call stage: a tile or a person's volume menu.
    Stage(StageMsg),
    /// The window's size, the room list's handle, or the rooms drawer.
    Panels(PanelMsg),
    /// Something in the call bar.
    CallBar(CallBarMsg),
    /// Something on a share prompt.
    Share(ShareMsg),
    /// Something on the device picker.
    DevicePicker(DevicePickerMsg),
    /// A join ended: the joined call, or the idle one back with the cause.
    CallJoined(Handoff<Result<Call<Joined>, JoinFailed>>),
    /// A leave ended, and the idle call is back.
    CallLeft(Handoff<Call<Idle>>),
    /// A key went down that a shortcut may use; the keymap says which, if any.
    Pressed(Pressed),
    /// Something on the shortcuts card.
    Shortcuts(ShortcutsMsg),
    /// Something on the sign-out card, or its deadline.
    SignOut(SignOutMsg),
    /// A sign-out ended, and the signed-out session is back.
    SignedOut(Handoff<SignedOutAgain>),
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
    /// The idle call a join starts from; `None` while a call is joined or a join or leave runs.
    idle: Option<Call<Idle>>,
    /// The call this window is in; `None` while not in one.
    joined: Option<Call<Joined>>,
    /// The call view-model version the GUI last showed.
    shown_call: Option<u64>,
    /// The call settings version the GUI last showed.
    shown_prefs: Option<u64>,
    /// The session view-model version the GUI last showed; `None` before the first copy.
    shown_session: Option<u64>,
    /// The room list and rooms view-model versions the GUI last showed.
    shown_rooms: Option<(u64, u64)>,
    /// How many rows the room list last had, so a change of count is logged once.
    shown_rows: Option<usize>,
    /// The timeline view-model version the GUI last showed.
    shown_timeline: Option<u64>,
    shown_thread: Option<u64>,
    shown_settings: Option<u64>,
    shown_profile: Option<u64>,
    shown_members: Option<u64>,
    /// The mention list version the picker last showed.
    shown_mentions: Option<u64>,
    shown_encryption: Option<u64>,
    /// The keymap version the shortcuts last matched against.
    shown_keymap: Option<u64>,
    shown_sign_out: Option<u64>,
    /// The call version the sign-out last asked the core about while leaving the call.
    sign_out_call: Option<u64>,
    /// How long the core said to wait for the call to end, while a sign-out waits on it.
    sign_out_wait: Option<Duration>,
    /// The passphrase prompt in front of the restore.
    gate: GateArea,
    shown_vault: Option<u64>,
    /// The gate's token between steps.
    vault: Option<VaultSlot>,
    /// The signed-out session the gate guards until it opens.
    guarded: Option<Session<SignedOut>>,
    /// Where the core pushes its one-shot events.
    events: Arc<Inbox>,
    /// The platform's notifier and sound player.
    alerts: Alerts,
    /// A line telling the user why the last thing they asked for did nothing.
    notice: Option<&'static str>,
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
                        Task::none()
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
            core,
            gui: IcedFrontend::new::<C>(),
            session,
            shown_call: None,
            shown_prefs: None,
            shown_session: None,
            shown_rooms: None,
            shown_rows: None,
            shown_timeline: None,
            shown_thread: None,
            shown_settings: None,
            shown_profile: None,
            shown_members: None,
            shown_mentions: None,
            shown_encryption: None,
            shown_keymap: None,
            shown_sign_out: None,
            sign_out_call: None,
            sign_out_wait: None,
            gate: GateArea::default(),
            shown_vault: None,
            vault: None,
            guarded: None,
            events,
            alerts: Alerts::default(),
            notice: None,
        };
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

    /// Show notices and play sounds through the platform's `alerts`.
    #[must_use]
    pub fn with_alerts(mut self, alerts: Alerts) -> Self {
        self.alerts = alerts;
        self
    }

    /// The core this shell shows.
    #[must_use]
    pub const fn core(&self) -> &Arc<C> {
        &self.core
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one short arm per message, each handing off to the area or a method"
    )]
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::CoreChanged => self.core_changed(),
            Message::Quit => {
                tracing::info!("closing the window");
                iced::exit()
            }
            Message::SignIn(field, value) => {
                self.gui.sign_in_area().edit(field, value);
                Task::none()
            }
            Message::SubmitSignIn => self.submit_sign_in(),
            Message::SubmitSso => self.submit_sso(),
            Message::CancelSso => {
                tracing::info!("cancelling single sign-on");
                self.core.cancel_sign_in();
                Task::none()
            }
            Message::SignInFinished(result) => {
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
            Message::Restored(slot) => {
                match slot.take() {
                    Some(SessionSlot::SignedIn(session)) => {
                        tracing::info!("restored the saved session");
                        return self.signed_in(session);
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
            Message::RoomListStarted(result) => {
                match result {
                    Ok(()) => tracing::info!("room list opened"),
                    Err(failure) => tracing::warn!(%failure, "room list not opened"),
                }
                self.drain();
                self.refresh();
                Task::none()
            }
            Message::OpenRoom(room) => {
                self.gui.panels_update(PanelMsg::RoomPicked);
                self.open_room(room)
            }
            Message::Panels(message) => {
                self.gui.panels_update(message);
                Task::none()
            }
            Message::Timeline(message) => self.timeline_message(message),
            Message::TimelineActed { failed, result } => {
                if let Err(error) = result {
                    tracing::warn!(%error, failed, "timeline action failed");
                    self.notice = Some(failed);
                }
                Task::none()
            }
            Message::AnswerInvite(room, accept) => self.answer_invite(room, accept),
            Message::InviteAnswered(result) => self.invite_answered(&result),
            Message::CallBar(message) => self.call_bar(message),
            Message::Pressed(pressed) => self.shortcut(pressed),
            Message::Shortcuts(message) => {
                self.gui.shortcuts_area().update(message);
                Task::none()
            }
            Message::Share(message) => self.share(message),
            Message::DevicePicker(message) => self.device_picker(message),
            Message::CallJoined(result) => self.call_joined(&result),
            Message::CallLeft(result) => self.call_left(&result),
            Message::SignOut(message) => self.sign_out(message),
            Message::SignedOut(result) => self.signed_out(&result),
            Message::Settings(message) => {
                self.notice = None;
                self.edit_setting(message);
                self.take_events()
            }
            Message::Dialog(message) => self.dialog(message),
            Message::DialogDone(result) => self.dialog_done(result),
            Message::Cards(CardsMsg::Dismiss) => self.dismiss_card(),
            Message::Gate(message) => self.gate_message(message),
            Message::Mention(message) => {
                self.pick_mention(message);
                Task::none()
            }
            Message::Encryption(message) => self.encryption(message),
            Message::Composer(message) => self.compose(message),
            Message::Done => Task::none(),
            Message::OpenProfile(user) => self.open_profile(user),
            Message::ProfileFetched => self.profile_changed(false),
            Message::CloseProfile => self.profile_changed(true),
            Message::OpenMembers => self.open_members(),
            Message::MembersRead => self.members_changed(false),
            Message::CloseMembers => self.members_changed(true),
            Message::Profile(message) => self.edit_profile(message),
            Message::Stage(message) => self.stage(message),
            Message::FocusNext => iced::widget::operation::focus_next(),
            Message::FocusPrevious => iced::widget::operation::focus_previous(),
            Message::RoomOpened(result) => {
                match result {
                    Ok(room) => tracing::info!(%room, "room opened"),
                    Err(failure) => tracing::warn!(%failure, "room not opened"),
                }
                self.drain();
                self.refresh();
                Task::none()
            }
        }
    }

    /// Something on the encryption panel: pass it on, and copy the core in once a call ends.
    fn encryption(&mut self, message: EncryptionMsg) -> Task<Message> {
        let ended = matches!(
            message,
            EncryptionMsg::Finished | EncryptionMsg::SetUpFinished(_)
        );
        let request = self.gui.encryption_area().update(message);
        if ended {
            self.drain();
            self.refresh();
        }
        self.encryption_call(request)
    }

    /// The core published something: copy it in, open the rooms of clicked notices, and act
    /// on the core's events.
    fn core_changed(&mut self) -> Task<Message> {
        // Everything published before this point is copied below; a later change must wake
        // the shell again.
        ui_wake::frame_started();
        self.drain();
        self.refresh();
        let mut tasks: Vec<_> = self
            .alerts
            .take_clicked()
            .into_iter()
            .map(|room| self.open_room(room))
            .collect();
        tasks.push(self.take_events());
        tasks.push(self.follow_invite());
        tasks.push(self.follow_sign_out());
        Task::batch(tasks)
    }

    /// Take back the idle call a leave ended with.
    fn call_left(&mut self, result: &Handoff<Call<Idle>>) -> Task<Message> {
        if let Some(call) = result.take() {
            tracing::info!("left the call");
            self.gui.device_picker_area().set_open(false);
            self.idle = Some(call);
        } else {
            tracing::warn!("a leave result was delivered twice");
        }
        self.refresh();
        self.follow_sign_out()
    }

    /// Hold the call a join ended with, joined or handed back idle, and redraw.
    fn call_joined(&mut self, result: &Handoff<Result<Call<Joined>, JoinFailed>>) -> Task<Message> {
        match result.take() {
            Some(Ok(call)) => {
                tracing::info!(room = %call.room(), "joined the call");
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
        Task::none()
    }

    /// Do what a press in the call bar asks of the core.
    fn call_bar(&mut self, message: CallBarMsg) -> Task<Message> {
        match message {
            CallBarMsg::Join => return self.join_call(),
            CallBarMsg::Leave => return self.leave_call(),
            CallBarMsg::ToggleMicrophone
            | CallBarMsg::ToggleCamera
            | CallBarMsg::ToggleShare
            | CallBarMsg::NextShareAudio
            | CallBarMsg::ToggleFollowTab
            | CallBarMsg::ToggleObsShare => {}
        }
        let Some(call) = &self.joined else {
            tracing::debug!(?message, "call control ignored: no call is up");
            return Task::none();
        };
        let vm = self.core.call().snapshot();
        match message {
            CallBarMsg::ToggleMicrophone => {
                self.core
                    .set_microphone_muted(call, !vm.mute.microphone_muted);
            }
            CallBarMsg::ToggleCamera => self.core.set_camera_on(call, !vm.mute.camera_on),
            CallBarMsg::ToggleShare => {
                if vm.local_share.is_some() {
                    self.core.stop_share(call);
                } else {
                    self.core.start_screen_share(call);
                }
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
            CallBarMsg::Join | CallBarMsg::Leave => {}
        }
        Task::none()
    }

    /// Watch or stop watching a person's share, if this shell is in a call.
    fn share(&self, message: ShareMsg) -> Task<Message> {
        let ShareMsg::Watch(user, watched) = message;
        if let Some(call) = &self.joined {
            self.core.watch_share(call, &user, watched);
        } else {
            tracing::debug!(%user, "watch ignored: not in a call");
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
        self.gui.device_picker_area().set_open(true);
    }

    /// Join the call of the room on screen, if nobody is signed out and no call is held.
    fn join_call(&mut self) -> Task<Message> {
        let (Held::SignedIn(session), Some(room)) = (&self.session, self.gui.open_room_id()) else {
            tracing::debug!("join ignored: nobody is signed in or no room is open");
            return Task::none();
        };
        let room = room.clone();
        let Some(call) = self.idle.take() else {
            tracing::debug!(%room, "join ignored: a call is held or busy");
            return Task::none();
        };
        tracing::info!(%room, "joining the call");
        Task::perform(self.core.join(session, call, room), |result| {
            Message::CallJoined(Handoff::new(result))
        })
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
                Event::Open(Surface::DevicePicker) => {
                    tracing::info!("opening the device picker");
                    self.open_device_picker();
                }
                Event::Open(Surface::SignOut) => {
                    tracing::info!("opening the sign-out card");
                    self.core.ask_sign_out();
                    self.refresh();
                }
                Event::SaveDiagnostics => {
                    tracing::info!("asked to save diagnostics, which iced cannot yet");
                    self.notice = Some(SAVE_DIAGNOSTICS_NOT_BUILT);
                }
                Event::Notify(notice) => self.alerts.notify(&notice),
                Event::PlaySound { sound, volume } => self.alerts.play(sound, volume),
                Event::SignInFailed(_) | Event::Toast(_) => {
                    tracing::trace!("core event iced does not act on yet");
                }
            }
        }
        Task::batch(tasks)
    }

    /// Close the top card, if one is open.
    fn dismiss_card(&mut self) -> Task<Message> {
        if self.gui.shortcuts_area().is_open() {
            self.gui.shortcuts_area().update(ShortcutsMsg::Toggle);
        } else if self.gui.sign_out_area().is_open() {
            return self.sign_out(SignOutMsg::Keep);
        } else if self.gui.device_picker_area().is_open() {
            self.gui.device_picker_area().set_open(false);
        } else if self.gui.dialogs().is_open() {
            self.gui.dialogs_area().close();
        } else if self.gui.encryption_area().is_open() {
            let _ = self.gui.encryption_area().update(EncryptionMsg::Toggle);
        } else if self.gui.profile_area().is_editing() {
            let _ = self.gui.profile_area_mut().update(ProfileMsg::Cancel);
        } else if self.gui.profile_area().is_open() {
            return self.profile_changed(true);
        } else if self.gui.members_area().is_open() {
            return self.members_changed(true);
        } else if self.gui.settings_area().is_open() {
            self.edit_setting(SettingsMsg::Toggle);
        } else if self.gui.panels().drawer_open() {
            self.gui.panels_update(PanelMsg::CloseDrawer);
        } else {
            let _ = self.gui.timeline_area().update(TimelineMsg::CancelDelete);
        }
        Task::none()
    }

    /// Hand a composer message to the composer, and what it changes to the core.
    fn compose(&mut self, message: ComposerMsg) -> Task<Message> {
        match message {
            ComposerMsg::Edit(action) => self.edit_composer(action),
            ComposerMsg::Send => self.send_composer(),
            ComposerMsg::CancelReply => {
                self.gui.composer_area().cancel_reply();
                Task::none()
            }
            ComposerMsg::EditLast => match self.gui.timeline_area().last_editable() {
                Some((event, body, cap)) => self.start_edit(event, &body, cap),
                None => Task::none(),
            },
            ComposerMsg::CancelEdit => {
                let edits = self.gui.composer_area().cancel_edit();
                self.apply_draft_edits(edits);
                self.typing()
            }
            ComposerMsg::Edited {
                draft,
                text,
                event,
                result,
            } => {
                match result {
                    Ok(()) => {
                        tracing::info!("message edited");
                        if *self.core.draft(&draft).text == *text {
                            self.core.clear_draft(&draft);
                        }
                        self.gui.composer_area().edit_sent(&draft, &event);
                    }
                    Err(error) => tracing::warn!(%error, "message not edited"),
                }
                let composer = self.gui.composer_area();
                composer.sent(result);
                composer.show_draft(&draft, &self.core.draft(&draft));
                self.typing()
            }
            ComposerMsg::Sent {
                draft,
                text,
                reply,
                result,
            } => {
                match result {
                    Ok(()) => {
                        tracing::info!("message sent");
                        // Cleared only when nothing was written since it went.
                        if *self.core.draft(&draft).text == *text {
                            self.core.clear_draft(&draft);
                        }
                        self.gui.composer_area().reply_sent(&draft, reply.as_ref());
                    }
                    Err(error) => tracing::warn!(%error, "message not sent"),
                }
                let composer = self.gui.composer_area();
                composer.sent(result);
                composer.show_draft(&draft, &self.core.draft(&draft));
                self.typing()
            }
        }
    }

    /// Apply an editor action, pass the change to the core's draft, and tell the core where
    /// the caret is, for the mention list.
    fn edit_composer(&mut self, action: iced::widget::text_editor::Action) -> Task<Message> {
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        let edits = self.gui.composer_area().perform(action);
        self.apply_draft_edits(edits);
        let caret = self.gui.composer_area().caret();
        Task::batch([self.typing(), self.mention_caret(draft, caret)])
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
    }

    /// Put `event`'s text, `body`, in the composer, whose next send replaces it.
    fn start_edit(&mut self, event: EventId, body: &str, cap: CanEdit) -> Task<Message> {
        tracing::info!("editing a message");
        let editing = Editing {
            event,
            cap,
            preview: composer::preview(body),
        };
        let edits = self.gui.composer_area().start_edit(editing, body);
        self.apply_draft_edits(edits);
        Task::batch([
            iced::widget::operation::focus(composer::FIELD_ID),
            self.typing(),
        ])
    }

    /// Send the edit of the message being edited, if the draft holds anything.
    fn send_edit(&mut self, editing: Editing) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        let text = self.core.draft(&draft).text;
        let body = text.trim();
        if body.is_empty() {
            return Task::none();
        }
        self.gui.composer_area().sending();
        let edit = self
            .core
            .edit(session, &editing.event, body.to_owned(), &editing.cap);
        let event = editing.event;
        Task::perform(edit, move |result| {
            Message::Composer(ComposerMsg::Edited {
                draft: draft.clone(),
                text: Arc::clone(&text),
                event: event.clone(),
                result,
            })
        })
    }

    /// Send the open draft, if it holds anything and someone is signed in.
    fn send_composer(&mut self) -> Task<Message> {
        if let Some(editing) = self.gui.composer_area().editing().cloned() {
            return self.send_edit(editing);
        }
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        let text = self.core.draft(&draft).text;
        let Some(mut message) = self.core.outgoing(&draft) else {
            return Task::none();
        };
        let reply = self
            .gui
            .composer_area()
            .reply()
            .map(|reply| reply.event.clone());
        message.in_reply_to.clone_from(&reply);
        message.thread_root = self.gui.timeline_area().thread_root().cloned();
        tracing::info!(mentions = message.mentions.len(), "sending a message");
        self.gui.composer_area().sending();
        let send = self.core.send(session, message);
        Task::perform(send, move |result| {
            Message::Composer(ComposerMsg::Sent {
                draft: draft.clone(),
                text: Arc::clone(&text),
                reply: reply.clone(),
                result,
            })
        })
    }

    /// Tell the open room whether this account is typing, when the core says that is due.
    fn typing(&mut self) -> Task<Message> {
        if !matches!(self.session, Held::SignedIn(_)) {
            return Task::none();
        }
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        self.core
            .notice_typing(&draft, now())
            .map_or_else(Task::none, |notice| Task::future(notice).discard())
    }

    /// Hand a timeline message to the timeline, and a reaction it hands back to the core.
    fn timeline_message(&mut self, message: TimelineMsg) -> Task<Message> {
        let (event, key) = match self.gui.timeline_area().update(message) {
            None => return Task::none(),
            Some(TimelineRequest::Reply { event, sender }) => {
                tracing::info!("replying to a message");
                self.gui.composer_area().reply_to(Reply { event, sender });
                return iced::widget::operation::focus(composer::FIELD_ID);
            }
            Some(TimelineRequest::Edit { event, body, cap }) => {
                return self.start_edit(event, &body, cap);
            }
            Some(TimelineRequest::Delete { event, cap }) => {
                let Held::SignedIn(session) = &self.session else {
                    tracing::debug!("delete ignored: nobody is signed in");
                    return Task::none();
                };
                self.notice = None;
                tracing::info!("deleting a message");
                return Task::perform(self.core.redact(session, &event, &cap), |result| {
                    Message::TimelineActed {
                        failed: "Deleting the message failed. The log has details.",
                        result,
                    }
                });
            }
            Some(TimelineRequest::OpenThread { root }) => {
                let Held::SignedIn(session) = &self.session else {
                    tracing::debug!("thread ignored: nobody is signed in");
                    return Task::none();
                };
                tracing::info!("opening a thread");
                // How it went shows in the core's thread view-model.
                return Task::future(self.core.open_thread(session, &root)).discard();
            }
            Some(TimelineRequest::CloseThread) => {
                tracing::info!("closing the thread");
                self.core.close_thread();
                self.refresh();
                return Task::none();
            }
            Some(TimelineRequest::React { event, key }) => (event, key),
        };
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("reaction ignored: nobody is signed in");
            return Task::none();
        };
        self.notice = None;
        tracing::info!(%event, "toggling a reaction");
        Task::perform(self.core.react(session, &event, &key), |result| {
            Message::TimelineActed {
                failed: "Reacting to the message failed. The log has details.",
                result,
            }
        })
    }

    /// Hand a stage message to the call area, and play any volume it chose.
    fn stage(&mut self, message: StageMsg) -> Task<Message> {
        if let Some(change) = self.gui.call_area().stage_update(message) {
            self.apply_volume(&change);
        }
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
        let Some((page, row, edit)) = self.gui.settings_area().update(message) else {
            return;
        };
        if let Err(error) = self.core.edit_setting(page, row, edit) {
            tracing::warn!(page, row, %error, "settings edit refused");
            self.gui.settings_area().refused(error.to_string());
        }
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
        self.shown_mentions = None;
        self.refresh();
        read.map_or_else(Task::none, |read| {
            Task::perform(read, |()| Message::CoreChanged)
        })
    }

    /// Hand a picker message to the picker, and any pick it makes to the core.
    fn pick_mention(&mut self, message: MentionMsg) {
        let Some((draft, target)) = self.gui.mentions_area().update(message) else {
            return;
        };
        if let Some(pick) = self.core.pick_mention(&draft, &target) {
            tracing::info!("mention picked");
            self.gui.mentions_area().picked(pick);
            if let Some(pick) = self.gui.mentions_area().take_pick() {
                self.gui.composer_area().apply_pick(&pick);
            }
        } else {
            tracing::warn!("mention pick refused: the list changed under it");
        }
        self.refresh();
    }

    /// Hold `session`, open the room list and read the encryption status.
    fn signed_in(&mut self, session: Session<SignedIn>) -> Task<Message> {
        let start = self.core.start_room_list(&session);
        self.session = Held::SignedIn(session);
        self.refresh();
        Task::batch([
            Task::perform(start, Message::RoomListStarted),
            self.encryption_call(Some(EncryptionRequest::Refresh)),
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
            EncryptionRequest::Step(command) => {
                Task::perform(core.verification_step(session, command), finished)
            }
        }
    }

    /// Show `room`'s timeline now and ask the core to open it, which fills the timeline.
    fn open_room(&mut self, room: RoomId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!(%room, "room ignored: nobody is signed in");
            return Task::none();
        };
        // An invite answer's failure belongs to the invite it was about.
        self.core.forget_invite_failure();
        self.core.show_room(Some(room.as_str()));
        self.gui.show_open_room(room.clone());
        tracing::info!(%room, "opening room");
        Task::perform(self.core.open_room(session, room), Message::RoomOpened)
    }

    /// Show the member list as the core now has it, closing it first when `close` is set.
    fn members_changed(&mut self, close: bool) -> Task<Message> {
        if close {
            self.core.close_members();
        }
        self.refresh();
        Task::none()
    }

    /// Open the open room's member list and run the read that fills it.
    fn open_members(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("member list ignored: nobody is signed in");
            return Task::none();
        };
        let Some(room) = self.core.timeline().snapshot().room.clone() else {
            tracing::debug!("member list ignored: no room is open");
            return Task::none();
        };
        tracing::info!(%room, "opening member list");
        let read = self.core.open_members(session, room);
        self.refresh();
        read.map_or_else(Task::none, |read| {
            Task::perform(read, |()| Message::MembersRead)
        })
    }

    /// Show the profile card as the core now has it, closing it first when `close` is set.
    fn profile_changed(&mut self, close: bool) -> Task<Message> {
        if close {
            self.core.close_profile();
        }
        self.refresh();
        Task::none()
    }

    /// Hand `message` to the profile editor, and save the edits a Save asks for, one after
    /// another, stopping at the first the core refuses.
    fn edit_profile(&mut self, message: ProfileMsg) -> Task<Message> {
        let edits = self.gui.profile_area_mut().update(message);
        if edits.is_empty() {
            return Task::none();
        }
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("profile edit ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(fields = edits.len(), "saving profile");
        let saves: Vec<_> = edits
            .into_iter()
            .map(|edit| self.core.save_profile(session, edit))
            .collect();
        Task::perform(
            async move {
                for save in saves {
                    save.await?;
                }
                Ok(())
            },
            |result| Message::Profile(ProfileMsg::Saved(result)),
        )
    }

    /// Open `user`'s card, from the open room if there is one, and run the fetch that fills it.
    fn open_profile(&mut self, user: UserId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!(%user, "profile ignored: nobody is signed in");
            return Task::none();
        };
        let room = self.core.timeline().snapshot().room.clone();
        tracing::info!(%user, "opening profile card");
        let fetch = self.core.open_profile(session, user, room);
        self.refresh();
        fetch.map_or_else(Task::none, |fetch| {
            Task::perform(fetch, |()| Message::ProfileFetched)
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
            DialogMsg::OpenCreateRoom => {
                Some((NAME_FIELD, self.core.rooms().snapshot().create.busy))
            }
            DialogMsg::OpenStartDm => {
                Some((USER_FIELD, self.core.rooms().snapshot().start_dm.busy))
            }
            _ => None,
        };
        let request = self.gui.dialogs_area().update(message);
        if let Some((field, busy)) = first_field {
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
            Request::StartDm(user_id) => {
                tracing::info!("starting a direct message");
                Task::perform(self.core.start_dm(session, user_id), Message::DialogDone)
            }
        }
    }

    /// Show how the dialog's request ended; a made room or chat closes the card and opens.
    fn dialog_done(&mut self, result: Result<RoomId, RoomsFailure>) -> Task<Message> {
        self.drain();
        self.refresh();
        match result {
            Ok(room) => {
                tracing::info!(%room, "dialog done; opening its room");
                self.gui.dialogs_area().close();
                self.open_room(room)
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

    /// Hand the homeserver to the core's single sign-on, under the same guard as a password
    /// sign-in. The core opens the browser and waits; the result is a `SignInFinished`.
    fn submit_sso(&mut self) -> Task<Message> {
        let Held::SignedOut(session) = std::mem::replace(&mut self.session, Held::Lent) else {
            tracing::debug!("single sign-on ignored: a session is signed in or busy");
            return Task::none();
        };
        let request = self.gui.sign_in_area().sso_request();
        self.gui.sign_in_area().set_sso_waiting(true);
        tracing::info!("signing in through single sign-on");
        Task::perform(self.core.sign_in_sso(session, request), |result| {
            Message::SignInFinished(Handoff::new(result))
        })
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let mut lines = column![text("Photon").size(24)].spacing(8).padding(16);
        if let Some(notice) = self.notice {
            lines = lines.push(text(notice).boxed());
        }
        // Until the gate opens, the prompt is the whole window.
        if self.guarded.is_some() {
            return lines.push(self.gate.view()).boxed();
        }
        lines = lines.push(self.gui.view());
        for area in self.gui.unbuilt() {
            lines = lines.push(text(format!("{area}: {}", NotYetBuilt::WHY)).boxed());
        }
        lines.boxed()
    }

    /// A message each time the core asks the UI to wake, and one for each Tab press. The room list and timeline need no
    /// timer: draining them leaves a waker that wakes the UI when the next batch arrives.
    pub fn subscription(&self) -> Subscription<Message> {
        // A focused text field keeps the keys it uses; Tab reaches the shell only when
        // no widget took it, which is when focus should move.
        let drag = if self.gui.panels().dragging() {
            iced::event::listen_with(panels::drag_event)
        } else {
            Subscription::none()
        };
        Subscription::batch([
            Subscription::run(core_wakes),
            iced::keyboard::listen().filter_map(tab_key),
            iced::keyboard::listen().filter_map(cards::escape_key),
            iced::keyboard::listen().filter_map(crate::shortcuts::key_press),
            crate::sign_out::deadline(self.sign_out_wait),
            iced::window::resize_events().map(|(_, size)| Message::Panels(PanelMsg::Resized(size))),
            drag,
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

    /// Copy the call settings into the call area when they changed.
    fn show_call_prefs(&mut self) {
        let prefs = self.core.call_prefs();
        let version = prefs.version();
        if self.shown_prefs != Some(version) {
            self.gui.call().show_prefs(&prefs.snapshot());
            self.shown_prefs = Some(version);
        }
    }

    /// Copy each view-model the core changed into the GUI.
    #[tracing::instrument(name = "iced.refresh", skip_all)]
    fn refresh(&mut self) {
        let session = self.core.session();
        let version = session.version();
        if self.shown_session != Some(version) {
            self.gui.sign_in().show_session(&session.snapshot());
            self.shown_session = Some(version);
            tracing::debug!(version, "showed session");
        }
        let (list, rooms) = (self.core.room_list(), self.core.rooms());
        let versions = (list.version(), rooms.version());
        if self.shown_rooms != Some(versions) {
            let rows = list.snapshot();
            let shown = rooms.snapshot();
            self.gui.room_list().show_rooms(&rows, &shown);
            let open = match &shown.open {
                RoomOpenState::Open { room } => Some(room.as_str()),
                _ => None,
            };
            self.gui
                .encryption_area()
                .show_person(direct_person(open, &rows));
            self.shown_rooms = Some(versions);
            if self.shown_rows != Some(rows.len()) {
                self.shown_rows = Some(rows.len());
                tracing::info!(rows = rows.len(), "room list rows changed");
            }
        }
        let (timeline, thread) = (self.core.timeline(), self.core.thread());
        let versions = (timeline.version(), thread.version());
        if (self.shown_timeline, self.shown_thread) != (Some(versions.0), Some(versions.1)) {
            let shown = timeline.snapshot();
            self.gui.timeline().show_timeline(&shown);
            self.gui.timeline_area().show_thread(&thread.snapshot());
            self.point_composer(shown.room.as_ref());
            (self.shown_timeline, self.shown_thread) = (Some(versions.0), Some(versions.1));
            tracing::debug!(?versions, "showed timeline");
        }
        let call = self.core.call();
        let version = call.version();
        if self.shown_call != Some(version) {
            self.gui.call().show_call(&call.snapshot());
            self.shown_call = Some(version);
            tracing::debug!(version, "showed call");
        }
        self.show_call_prefs();
        self.show_keymap();
        self.show_sign_out();
        let settings = self.core.settings();
        let version = settings.version();
        if self.shown_settings != Some(version) {
            self.gui.settings().show_settings(&settings.snapshot());
            self.shown_settings = Some(version);
            tracing::debug!(version, "showed settings");
        }
        let vault = self.core.vault();
        let version = vault.version();
        if self.shown_vault != Some(version) {
            self.gate.show_vault(&vault.snapshot());
            self.shown_vault = Some(version);
            tracing::debug!(version, "showed the passphrase gate");
        }
        let mentions = self.core.mentions();
        let version = mentions.version();
        if self.shown_mentions != Some(version) {
            self.gui.mentions_area().show(&mentions.snapshot());
            self.shown_mentions = Some(version);
            tracing::debug!(version, "showed mention list");
        }
        let encryption = self.core.encryption();
        let version = encryption.version();
        if self.shown_encryption != Some(version) {
            self.gui
                .encryption()
                .show_encryption(&encryption.snapshot());
            self.shown_encryption = Some(version);
            tracing::debug!(version, "showed encryption");
        }
        let card = self.core.profile_card();
        let version = card.version();
        if self.shown_profile != Some(version) {
            self.gui
                .profile()
                .show_profile(card.snapshot().as_ref().as_ref());
            self.shown_profile = Some(version);
            tracing::debug!(version, "showed profile card");
        }
        let members = self.core.members();
        let version = members.version();
        if self.shown_members != Some(version) {
            self.gui
                .members()
                .show_members(members.snapshot().as_ref().as_ref());
            self.shown_members = Some(version);
            tracing::debug!(version, "showed member list");
        }
    }
}

impl<C: PhotonCore> Shell<C> {
    /// Copy the core's keymap in when it changed: what key presses are matched against.
    fn show_keymap(&mut self) {
        let keymap = self.core.keymap();
        let version = keymap.version();
        if self.shown_keymap != Some(version) {
            self.gui.keymap().show_keymap(&keymap.snapshot());
            self.shown_keymap = Some(version);
            tracing::debug!(version, "showed keymap");
        }
    }

    /// Do what the shortcut `pressed` is bound to. The shortcuts card opens and closes from
    /// anywhere; the other shortcuts act only while signed in with no card open, as their
    /// buttons do.
    fn shortcut(&mut self, pressed: Pressed) -> Task<Message> {
        // Enter on the sign-out card says yes, unless a button has focus and took it.
        if pressed.key == photon_api::keymap::Key::Enter
            && pressed.modifiers.is_empty()
            && self.gui.sign_out_area().is_asking()
            && !self.gui.shortcuts_area().is_open()
        {
            return self.sign_out(SignOutMsg::Confirm);
        }
        let Some(action) = crate::shortcuts::action(self.gui.shortcuts_area().keymap(), pressed)
        else {
            return Task::none();
        };
        tracing::debug!(?action, "shortcut");
        if action == Action::ShortcutsHelp {
            self.gui.shortcuts_area().update(ShortcutsMsg::Toggle);
            return Task::none();
        }
        if action == Action::SignOut {
            return self.sign_out(SignOutMsg::Toggle);
        }
        if !matches!(self.session, Held::SignedIn(_)) || self.gui.has_card() {
            return Task::none();
        }
        self.shortcut_message(action)
            .map_or_else(Task::none, |message| self.update(message))
    }

    /// The message a shortcut sends, the same one its button sends, or `None` for one this
    /// GUI has no control for yet.
    // Scoped, not crate-wide: a wildcard here would hide a new shortcut from this GUI.
    #[deny(clippy::wildcard_enum_match_arm)]
    const fn shortcut_message(&self, action: Action) -> Option<Message> {
        Some(match action {
            Action::OpenSettings => Message::Settings(SettingsMsg::Toggle),
            Action::CreateRoom => Message::Dialog(DialogMsg::OpenCreateRoom),
            Action::StartChat => Message::Dialog(DialogMsg::OpenStartDm),
            Action::JoinOrLeaveCall => Message::CallBar(if self.joined.is_some() {
                CallBarMsg::Leave
            } else {
                CallBarMsg::Join
            }),
            Action::ToggleMicrophone => Message::CallBar(CallBarMsg::ToggleMicrophone),
            Action::ToggleCamera => Message::CallBar(CallBarMsg::ToggleCamera),
            Action::ToggleScreenShare => Message::CallBar(CallBarMsg::ToggleShare),
            Action::ToggleShareAudio => Message::CallBar(CallBarMsg::NextShareAudio),
            Action::FollowActiveTab => Message::CallBar(CallBarMsg::ToggleFollowTab),
            Action::DevicePicker => Message::DevicePicker(DevicePickerMsg::Open),
            Action::VerifyDevice | Action::Recovery => Message::Encryption(EncryptionMsg::Toggle),
            Action::ToggleRoomList => Message::Panels(PanelMsg::ToggleRooms),
            Action::ShortcutsHelp
            | Action::QuickSwitcher
            | Action::PreviousRoom
            | Action::NextRoom
            | Action::PreviousUnreadRoom
            | Action::NextUnreadRoom
            | Action::Upload
            | Action::ToggleObsShare
            | Action::ToggleWatchChat
            | Action::SaveDiagnostics => return None,
            Action::SignOut => Message::SignOut(SignOutMsg::Toggle),
        })
    }
}

impl<C: PhotonCore> Shell<C> {
    /// Copy the core's sign-out card, and the account it names, when the card changed.
    fn show_sign_out(&mut self) {
        let card = self.core.sign_out_card();
        let version = card.version();
        if self.shown_sign_out != Some(version) {
            let user = self
                .core
                .session()
                .snapshot()
                .user
                .as_ref()
                .map(|user| user.user_id.to_string());
            let area = self.gui.sign_out_area();
            area.show(*card.snapshot());
            area.show_user(user.as_deref());
            self.shown_sign_out = Some(version);
            tracing::debug!(version, "showed the sign-out card");
        }
    }

    /// Open, close, confirm or wake the sign-out card.
    fn sign_out(&mut self, message: SignOutMsg) -> Task<Message> {
        let task = match message {
            SignOutMsg::Toggle if self.gui.sign_out_area().is_open() => {
                return self.sign_out(SignOutMsg::Keep);
            }
            SignOutMsg::Toggle => {
                if matches!(self.session, Held::SignedIn(_)) && !self.gui.has_card() {
                    tracing::info!("asking before signing out");
                    self.core.ask_sign_out();
                }
                Task::none()
            }
            SignOutMsg::Keep => {
                tracing::info!("keeping the session");
                self.core.keep_session();
                Task::none()
            }
            SignOutMsg::Confirm => {
                let step = self.core.confirm_sign_out(elapsed());
                self.sign_out_step(step)
            }
            SignOutMsg::Deadline => {
                self.sign_out_wait = None;
                self.poll_sign_out()
            }
        };
        self.refresh();
        task
    }

    /// Ask the core what to do next while the call ends, when the call changed since it was
    /// last asked: the core publishes the call it left, so this needs no tick.
    fn follow_sign_out(&mut self) -> Task<Message> {
        if self.gui.sign_out_area().stage() != Some(SignOutStage::LeavingCall)
            || self.sign_out_call == Some(self.core.call().version())
        {
            return Task::none();
        }
        let task = self.poll_sign_out();
        self.refresh();
        task
    }

    fn poll_sign_out(&mut self) -> Task<Message> {
        self.sign_out_call = Some(self.core.call().version());
        let step = self.core.poll_sign_out(elapsed());
        self.sign_out_step(step)
    }

    /// Do what the core's flow says.
    fn sign_out_step(&mut self, step: SignOutStep) -> Task<Message> {
        match step {
            SignOutStep::Idle => {
                self.sign_out_wait = None;
                Task::none()
            }
            // Leave, then ask again for how long to wait for it.
            SignOutStep::LeaveCall => {
                let leave = self.leave_call();
                Task::batch([leave, self.poll_sign_out()])
            }
            // Sign out on time even if the call never answers: the subscription wakes at
            // the deadline. Keep the first wait, so the timer is not restarted on each look.
            SignOutStep::Wait(remaining) => {
                if self.sign_out_wait.is_none() {
                    self.sign_out_wait = Some(remaining);
                }
                Task::none()
            }
            SignOutStep::SignOut => {
                self.sign_out_wait = None;
                let Held::SignedIn(session) = std::mem::replace(&mut self.session, Held::Lent)
                else {
                    tracing::warn!("sign-out ignored: no signed-in session is held");
                    return Task::none();
                };
                tracing::info!("signing out");
                Task::perform(self.core.sign_out(session), |ended| {
                    Message::SignedOut(Handoff::new(ended))
                })
            }
        }
    }

    /// Hold the signed-out session a sign-out ended with.
    fn signed_out(&mut self, result: &Handoff<SignedOutAgain>) -> Task<Message> {
        if let Some(SignedOutAgain { session, failure }) = result.take() {
            if let Some(failure) = failure {
                tracing::warn!(%failure, "signed out; not everything was cleared");
            } else {
                tracing::info!("signed out");
            }
            self.session = Held::SignedOut(session);
        } else {
            tracing::warn!("a sign-out result was delivered twice");
        }
        self.refresh();
        Task::none()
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
        }
    }
}

/// A monotonic clock for the core: the time since the first look.
fn elapsed() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

/// [`elapsed`] in milliseconds.
fn now() -> Millis {
    Millis(u64::try_from(elapsed().as_millis()).unwrap_or(u64::MAX))
}

/// The core's wake requests as messages. The hook is global, so one shell owns it at a time.
fn core_wakes() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(1, async |sender| {
        let sender = Mutex::new(sender);
        ui_wake::install(move || {
            // A full channel already holds a wake that will copy this change too.
            let _ = sender
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .try_send(Message::CoreChanged);
        });
        std::future::pending::<()>().await;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_moves_on() {
        let before = elapsed();
        std::thread::sleep(Duration::from_millis(5));
        assert!(elapsed() > before);
    }
}
