//! The call area: where the call stands, who is in it, and each video track's newest picture.

use std::sync::Arc;

use iced::Element;
use iced::Length;
use iced::Size;
use iced::Task;
use iced::Widget as _;
use iced::time::Instant;
use iced::widget::{Row, column, shader, text};
use iced::window;
use photon_api::call_trust::CallTrustVm;
use photon_api::calls::CamerasHeld;
use photon_api::calls::{CallPrefs, CallStatus, CallVm, MissingServerVm};
use photon_api::frames::{FrameSink, FrameTarget, VideoTrack};
use photon_api::call_reactions::CallReactionsVm;
use photon_api::connection::ConnectionVm;
use photon_api::captions::CaptionsVm;
use photon_api::recording::RecordingVm;
use photon_api::share_clip::ClipVm;
use photon_api::frontend::CallReactionsView;
use photon_api::frontend::CallView;
use photon_api::ids::UserId;
use photon_api::keymap::KeymapVm;
use photon_api::ringing::OutgoingCallVm;
use photon_api::breakout::BreakoutVm;
use photon_api::stage::StageVm;
use photon_api::voice::VoiceVm;
use photon_text::tr;

use crate::call_bar;
use crate::call_bar::BarMenu;
use crate::breakout::Breakout;
use crate::call_stage;
use crate::call_lock;
use crate::call_topic;
use crate::call_topic::{CallTopicMsg, TopicField};
use crate::call_window;
use crate::icons::Icon;
use crate::menu;
use crate::menu::Menu;
use crate::own_windows;
use crate::share_window;
use crate::share_zoom::ZoomMsg;
use crate::shell::Message;
use crate::stage::{Hidden, Slot, Stage, StageMsg, VolumeChange};
use crate::tile::GpuConnector;
use crate::tile_chrome::Faces;
use crate::tile_chrome::fallback_name;
use crate::video::VideoFrames;
use crate::window_icon;
use crate::windows::{Windows, open_size, window_title};

/// The call as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct CallArea {
    /// The call bar's menu open above it, if any.
    bar_menu: Option<BarMenu>,
    pub(crate) breakout: Breakout,
    call: CallVm,
    frames: VideoFrames,
    /// Why people of other homeservers are missing, one sentence each.
    missing: Vec<Arc<str>>,
    clip: ClipVm,
    captions: CaptionsVm,
    /// This user may lock the call and let people in.
    may_lock: bool,
    recording: RecordingVm,
    stage: Stage,
    topic: TopicField,
    windows: Windows,
}

impl CallView for CallArea {
    fn show_call(&mut self, call: &CallVm) {
        if call.second_device && !self.call.second_device {
            self.bar_menu = Some(BarMenu::SecondDevice);
        } else if !call.second_device && self.bar_menu == Some(BarMenu::SecondDevice) {
            self.bar_menu = None;
        }
        self.call.clone_from(call);
        if call.status == CallStatus::Idle {
            self.stage.reset();
            self.bar_menu = None;
            self.topic = TopicField::default();
        }
        self.stage.show_marks(&call.share_marks);
        self.stage.show_control(&call.control.of, call.own_screen.as_ref());
        self.stage.show_notices(&call.unsupported);
        self.stage.set_previewed(call.share_preview.clone());
        self.stage.show_volumes(&call.volumes);
        self.stage.show_heard_first(&call.heard_first);
        self.stage.show_paused(&call.paused);
        self.stage.set_own_camera(call.own_camera.clone());
    }

    fn show_missing_servers(&mut self, servers: &[MissingServerVm]) {
        self.missing = servers
            .iter()
            .map(|server| Arc::clone(&server.notice))
            .collect();
    }

    fn show_call_trust(&mut self, trust: &CallTrustVm) {
        self.stage.show_trust(trust);
    }

    fn frames(&mut self) -> &mut impl FrameSink {
        &mut self.frames
    }
}

impl CallReactionsView for CallArea {
    fn show_call_reactions(&mut self, reactions: &CallReactionsVm) {
        self.stage.show_reactions(reactions);
    }
}

impl CallArea {
    /// Apply `message` to the topic's field; what to say the call is about, if that was asked.
    pub fn write_topic(&mut self, message: CallTopicMsg) -> Option<String> {
        self.topic.update(message, self.call.topic.as_deref())
    }

    /// The hands and emoji of the call, as the core last showed them.
    #[must_use]
    pub const fn reactions(&self) -> &CallReactionsVm {
        self.stage.reactions()
    }

    /// The breakout rooms of the call.
    pub fn show_breakout(&mut self, groups: &BreakoutVm) {
        self.breakout.show(groups);
        self.stage.show_breakout(groups);
    }

    /// Who may speak in the call.
    pub fn show_call_stage(&mut self, speakers: &StageVm) {
        self.stage.show_speakers(speakers);
    }

    /// See [`Stage::show_may_take_out`](crate::stage::Stage::show_may_take_out).
    pub fn show_may_take_out(&mut self, may: bool) {
        self.stage.show_may_take_out(may);
    }

    /// Offer the call's lock to a user who `may` turn it.
    pub const fn show_may_lock(&mut self, may: bool) {
        self.may_lock = may;
    }

    /// See [`Stage::press_take_out`](crate::stage::Stage::press_take_out).
    pub fn press_take_out(&mut self) -> bool {
        self.stage.press_take_out()
    }

    /// Show the clip that can be saved of the own share.
    pub fn show_clip(&mut self, clip: &ClipVm) {
        self.clip.clone_from(clip);
    }

    /// The clip of the own share, as the core last showed it.
    #[must_use]
    pub const fn clip(&self) -> &ClipVm {
        &self.clip
    }

    /// Show how recording the call stands.
    pub fn show_recording(&mut self, recording: &RecordingVm) {
        self.recording.clone_from(recording);
    }

    /// How recording the call stands, as the core last showed it.
    #[must_use]
    pub const fn recording(&self) -> &RecordingVm {
        &self.recording
    }

    /// The call bar's menu open above it, if any.
    #[must_use]
    pub const fn bar_menu(&self) -> Option<BarMenu> {
        self.bar_menu
    }

    /// Open `menu` above the call bar, or close it when it is the one open.
    pub fn toggle_bar_menu(&mut self, menu: BarMenu) {
        self.bar_menu = (self.bar_menu != Some(menu)).then_some(menu);
    }

    /// Close the call bar's menu.
    pub const fn close_bar_menu(&mut self) {
        self.bar_menu = None;
    }

    /// Show the captions of the call.
    pub fn show_captions(&mut self, captions: &CaptionsVm) {
        self.captions.clone_from(captions);
    }

    /// The captions of the call, as the core last showed them.
    #[must_use]
    pub const fn captions(&self) -> &CaptionsVm {
        &self.captions
    }

    /// The pictures kept for each video track.
    #[must_use]
    pub const fn video(&self) -> &VideoFrames {
        &self.frames
    }

    /// Take in the pictures that could not be shown in the tiles as they were built.
    pub fn settle_frames(&mut self) {
        self.frames.settle();
    }

    /// Where across the stage each person in the call is; see [`crate::stage::places`].
    #[must_use]
    pub fn places(&self) -> Vec<(photon_api::UserId, f32)> {
        let targets = self.frames.pictures().map(|(target, _)| target);
        crate::stage::places(&self.stage.slots(&self.call.participants, targets))
    }

    /// Apply a stage message; the volume the core should play a person at, if it changed one.
    pub fn stage_update(&mut self, message: StageMsg) -> Option<VolumeChange> {
        self.stage.update(message)
    }

    /// Whose card is open on the stage.
    #[must_use]
    pub const fn open_card(&self) -> Option<&UserId> {
        self.stage.open_card()
    }

    /// The open card says how its person's voice and pictures arrive.
    pub fn show_connection(&mut self, connection: Option<&ConnectionVm>) {
        self.stage.show_connection(connection);
    }

    /// Whether a call is held (joining, in it, reconnecting, failed or leaving), so the
    /// window makes room for the stage.
    #[must_use]
    pub fn held(&self) -> bool {
        self.call.status != CallStatus::Idle
    }

    /// Whether a screen share fills the stage as a watch party.
    #[must_use]
    pub fn watching(&self) -> bool {
        let slots = self.stage.slots(
            &self.call.participants,
            self.frames.pictures().map(|(target, _)| target),
        );
        self.stage.watching(&slots)
    }

    /// Apply a zoom key to the watched screen, if there is one.
    pub fn zoom_key(&mut self, step: ZoomMsg) {
        if let Some(target) = self.zoomable_screen() {
            self.stage.update(StageMsg::Zoom(target, step));
        }
    }

    /// The windows popped-out screens are in.
    #[must_use]
    pub const fn windows(&self) -> &Windows {
        &self.windows
    }

    /// Opens a window of its own for the watched screen or camera `target`. Nothing happens
    /// when it has no picture, or already has a window.
    pub fn pop_out(&mut self, target: &FrameTarget) -> Task<Message> {
        let Some((width, height)) = self
            .frames
            .picture(target)
            .map(|picture| (picture.width, picture.height))
        else {
            return Task::none();
        };
        if self.windows.is_popped(target) || !own_windows::POSSIBLE {
            return Task::none();
        }
        let leave_fullscreen = self.leave_main_fullscreen_on(target);
        let (width, height) = open_size(target.track, width, height);
        let (id, open) = window::open(window::Settings {
            size: Size::new(width, height),
            // A close request is the shell's to answer, so it can put the screen back.
            exit_on_close_request: false,
            ..window_icon::settings()
        });
        self.windows.pop_out(target.clone(), id);
        self.stage.unpin(&Slot::Video(target.clone()));
        tracing::info!(user = %target.user, track = ?target.track, "popped out into its own window");
        Task::batch([open.map(|_| Message::Done), leave_fullscreen])
    }

    /// Opens the small window with the whole call in it, or closes it. There is none out of a
    /// call.
    pub fn toggle_call_window(&mut self) -> Task<Message> {
        if let Some(id) = self.windows.close_call() {
            tracing::info!("the small call window closes");
            return window::close(id);
        }
        if !call_bar::is_up(&self.call.status) || !own_windows::POSSIBLE {
            return Task::none();
        }
        let (id, open) = window::open(call_window::settings());
        self.windows.open_call(id);
        tracing::info!("the call opens in a small window");
        open.map(|_| Message::Done)
    }

    /// Window `id` has the focus, so it is on screen: the small call window may be resized
    /// from now on.
    pub fn free_call_window(&mut self, id: window::Id) -> Task<Message> {
        if self.windows.free_call(id) {
            call_window::free(id)
        } else {
            Task::none()
        }
    }

    /// What the small call window shows, each avatar card with its person's picture from
    /// `faces`.
    #[must_use]
    pub fn small_view(
        &self,
        faces: &Faces,
        voice: Option<&VoiceVm>,
        keys: &KeymapVm,
    ) -> Element<'_, Message> {
        let shown = self.stage.slots(
            &self.call.participants,
            self.frames.pictures().map(|(target, _)| target),
        );
        // What has a window of its own is seen there.
        let here = |slot: &Slot| !matches!(slot, Slot::Video(t) if self.windows.is_popped(t));
        let shown: Vec<Slot> = shown.into_iter().filter(here).collect();
        call_window::view(
            &self.call,
            self.stage.small_focus(&shown, &self.call.participants),
            &self.stage,
            &self.frames,
            faces,
            call_bar::small(&self.call, voice, keys),
        )
    }

    /// Takes the main window out of full screen when it is filled by `target`, which is
    /// moving out: the task that does it.
    fn leave_main_fullscreen_on(&mut self, target: &FrameTarget) -> Task<Message> {
        let main = self.windows.main();
        match main {
            Some(main) if self.windows.shown_in(main) == Some(target) => {
                self.leave_fullscreen_task(main)
            }
            _ => Task::none(),
        }
    }

    fn leave_fullscreen_task(&mut self, id: window::Id) -> Task<Message> {
        self.windows.leave_fullscreen(id, Instant::now());
        window::set_mode(id, window::Mode::Windowed)
    }

    /// Records the id of the main window.
    pub fn set_main_window(&mut self, id: window::Id) {
        self.windows.set_main(id);
    }

    /// The main window is gone, though the app goes on.
    pub fn clear_main_window(&mut self) {
        self.windows.clear_main();
    }

    /// Takes `target`'s window full screen, or out of it: the pop-out's own, or else the main
    /// window, which then shows nothing but the screen. A camera fills only its own window.
    pub fn fullscreen(&mut self, target: &FrameTarget) -> Task<Message> {
        let fills = target.track == VideoTrack::Screen || self.windows.is_popped(target);
        if !fills || self.frames.picture(target).is_none() {
            return Task::none();
        }
        let Some((id, on)) = self.windows.toggle_fullscreen(target, Instant::now()) else {
            return Task::none();
        };
        tracing::info!(user = %target.user, on, "full screen");
        let mode = if on {
            window::Mode::Fullscreen
        } else {
            window::Mode::Windowed
        };
        window::set_mode(id, mode)
    }

    /// F11 in window `id`: its screen goes full screen, or leaves it. In the main window the
    /// screen is the focused one, or the only one.
    pub fn fullscreen_key(&mut self, id: window::Id) -> Task<Message> {
        let target = match self.windows.shown_in(id) {
            Some(target) => Some(target.clone()),
            None if self.windows.main() == Some(id) => self.zoomable_screen(),
            None => None,
        };
        target.map_or_else(Task::none, |target| self.fullscreen(&target))
    }

    /// Escape in window `id`: leaves full screen, and is then spent. In a pop-out it is
    /// spent in any case; `None` when the main window should take it as any other Escape.
    pub fn escape(&mut self, id: window::Id) -> Option<Task<Message>> {
        if self.windows.is_fullscreen(id) {
            return Some(self.leave_fullscreen_task(id));
        }
        let small = self.windows.call() == Some(id);
        (small || self.windows.is_pop_out(id)).then(Task::none)
    }

    /// The clock moved on, or the user did something in window `id`: calm is judged afresh.
    pub fn input(&mut self, id: window::Id, now: Instant) {
        self.windows.input(id, now);
    }

    /// The clock moved on.
    pub const fn tick(&mut self, now: Instant) {
        self.windows.advance(now);
    }

    fn zoomable_screen(&self) -> Option<FrameTarget> {
        let slots = self.stage.slots(
            &self.call.participants,
            self.frames.pictures().map(|(target, _)| target),
        );
        self.stage.zoomable(&slots, &self.call.participants)
    }

    /// Closes `target`'s window, which puts the screen back on the stage.
    pub fn put_back(&mut self, target: &FrameTarget) -> Task<Message> {
        self.windows.put_back(target).map_or_else(Task::none, |id| {
            tracing::info!(user = %target.user, track = ?target.track, "put back on the stage");
            window::close(id)
        })
    }

    /// The user asked window `id` to close: closes it if it is a pop-out, and says so.
    pub fn close_requested(&mut self, id: window::Id) -> Option<Task<Message>> {
        if self.windows.call() == Some(id) {
            return Some(self.toggle_call_window());
        }
        let target = self.windows.target_of(id)?.clone();
        Some(self.put_back(&target))
    }

    /// Window `id` is gone: its screen goes back to the stage.
    pub fn window_closed(&mut self, id: window::Id) {
        if self.windows.call() == Some(id) {
            self.windows.close_call();
            tracing::info!("small call window closed");
        } else if self.windows.forget(id).is_some() {
            tracing::info!(?id, "pop-out window closed");
        }
    }

    /// Closes the windows whose share ended, or all of them once the call is over.
    pub fn close_dead_windows(&mut self) -> Task<Message> {
        let ended = if self.call.status == CallStatus::Idle {
            self.windows.clear()
        } else {
            let frames = &self.frames;
            self.windows
                .retain_live(|target| frames.picture(target).is_some())
        };
        let windowed = ended
            .leave_fullscreen
            .map(|id| window::set_mode(id, window::Mode::Windowed));
        Task::batch(ended.close.into_iter().map(window::close).chain(windowed))
    }

    /// What window `id` shows when a screen fills it, or `None` for any other window.
    #[must_use]
    pub fn window_view(&self, id: window::Id) -> Option<Element<'_, Message>> {
        let target = self.windows.shown_in(id)?;
        Some(share_window::view(
            id,
            target,
            &self.stage,
            &self.frames,
            &self.windows,
        ))
    }

    /// The title of pop-out window `id` or of the small call window, `None` for any other.
    #[must_use]
    pub fn window_title(&self, id: window::Id) -> Option<String> {
        if self.windows.call() == Some(id) {
            return Some(tr(call_window::TITLE).to_owned());
        }
        let target = self.windows.target_of(id)?;
        let theirs = self
            .call
            .participants
            .iter()
            .any(|person| person.user == target.user);
        let name = theirs.then(|| fallback_name(&target.user));
        Some(window_title(target.track, name.as_deref()))
    }

    /// Take the user's call settings: how a speaking person's tile shows it, and which tiles
    /// show.
    pub const fn show_prefs(&mut self, prefs: &CallPrefs) {
        self.stage.set_look(prefs.speaking);
        self.stage.set_hidden(Hidden {
            own_camera: !prefs.show_own_camera,
            without_video: !prefs.show_without_video,
        });
    }

    /// The call as the core last published it.
    #[must_use]
    pub const fn vm(&self) -> &CallVm {
        &self.call
    }

    /// That the call is locked, while it is up.
    fn locked(&self) -> Option<Element<'_, Message>> {
        call_bar::is_up(&self.call.status)
            .then(|| call_lock::state(&self.call.lock))
            .flatten()
    }

    /// What is rarely done to the call, for its menu.
    fn menu_lines(&self) -> Vec<Element<'_, Message>> {
        let mut lines = vec![call_topic::menu_line(&self.call)];
        lines.extend(call_stage::menu_line(&self.call, self.stage.speakers()));
        lines.extend(self.breakout.menu_line(&self.call));
        if own_windows::POSSIBLE {
            lines.push(call_window::menu_line(self.windows.call().is_some()));
        }
        lines.push(menu::line(Icon::Link, tr(COPY_LINK), Message::CopyCallLink));
        lines.extend(call_lock::menu_line(&self.call.lock, self.may_lock));
        lines
    }

    /// The button of that menu, which is `open` or not, while the call is up.
    fn menu_button(&self, open: Option<Menu>) -> Option<Element<'_, Message>> {
        call_bar::is_up(&self.call.status).then(|| {
            menu::under(Menu::Call, open, Icon::Ellipsis, tr(OPTIONS), || self.menu_lines())
        })
    }

    /// Who waits to be let in, or that this user does, while the call is up.
    fn lock_lines(&self) -> Vec<Element<'_, Message>> {
        if call_bar::is_up(&self.call.status) {
            call_lock::lines(&self.call.lock, self.may_lock)
        } else {
            Vec::new()
        }
    }

    /// The call, each avatar card showing its person's picture from `faces`.
    #[must_use]
    pub fn view(&self, faces: &Faces) -> Element<'_, Message> {
        self.view_waiting(faces, None, None)
    }

    /// [`view`](Self::view), its line saying how the `outgoing` call stands while the user
    /// waits alone in a call they started, and the menu that is `open`, if any.
    #[must_use]
    pub fn view_waiting(
        &self,
        faces: &Faces,
        outgoing: Option<&OutgoingCallVm>,
        open: Option<Menu>,
    ) -> Element<'_, Message> {
        // One pixel, drawn first: it hands iced's device to the GPU slot before any call video
        // arrives, so the first GPU frame is not refused for lack of a device.
        let connector = shader(GpuConnector::new(self.frames.gpu().clone()))
            .width(Length::Fixed(1.0))
            .height(Length::Fixed(1.0));
        let waiting = outgoing.filter(|_| matches!(self.call.status, CallStatus::Connected));
        let style = if waiting.is_some() {
            crate::look::main_text
        } else {
            crate::look::faint_text
        };
        let line = waiting.map_or_else(|| line_of(&self.call), OutgoingCallVm::line);
        // Out of a call there is nothing to say: the buttons under the chat start or join one.
        let line = (self.call.status != CallStatus::Idle).then(|| {
            text(crate::call_reactions::beside_status(line, self.reactions()))
                .size(crate::look::size::SMALL)
                .style(style)
                .boxed()
        });
        let status = Row::with_children(line).push(connector.boxed());
        let rooms = self.breakout.view(&self.call);
        let status = if self.breakout.fills_the_line() {
            status.extend(rooms)
        } else {
            status
                .extend(self.topic.view(&self.call))
                .extend(rooms)
                .extend(call_stage::beside_status(&self.call, self.stage.speakers()))
                .extend(self.locked())
                .extend(self.menu_button(open))
        };
        // On a phone the topic and the buttons take a line more, and no button folds its words.
        let status = status.spacing(4).align_y(iced::Center).wrap();
        let area = column![status]
            .extend(self.lock_lines())
            .spacing(6);
        let area = self.missing.iter().fold(area, |area, notice| {
            area.push(
                text(notice.to_string())
                    .size(crate::look::size::SMALL)
                    .style(crate::look::alarm_text)
                    .boxed(),
            )
        });
        let stage = self
            .stage
            .view(&self.call.participants, &self.frames, &self.windows, faces)
            .map(Message::Stage);
        area.push(stage.boxed()).boxed()
    }
}

/// Opens the menu of what is rarely done to the call.
pub const OPTIONS: &str = "Call options";
/// Copies a link to the call, for others to join by.
pub const COPY_LINK: &str = "Copy link";

/// The line the area shows for `call`: its status, and why nobody's camera shows when low
/// bandwidth mode, on by choice or by itself, is the reason.
fn line_of(call: &CallVm) -> String {
    let status = with_length(status_line(&call.status), call.minutes);
    match call.cameras_held {
        CamerasHeld::No => status,
        CamerasHeld::LowBandwidth => {
            tr!("{status} Low bandwidth is on, so other people's cameras are off.", status = status)
        }
        CamerasHeld::WeakConnection => tr!(
            "{status} Your connection is weak, so other people's cameras are off until it gets better.",
            status = status
        ),
    }
}

/// `line`, and after it how long the call has run once that is a minute.
#[must_use]
pub fn with_length(line: String, minutes: Option<u64>) -> String {
    let Some(minutes) = minutes.filter(|minutes| *minutes > 0) else {
        return line;
    };
    let rest = minutes.checked_rem(60).unwrap_or_default();
    match minutes.checked_div(60).unwrap_or_default() {
        0 => tr!("{line} {rest} min", line = line, rest = rest),
        hours => tr!("{line} {hours} h {rest} min", line = line, hours = hours, rest = rest),
    }
}

/// The line the area shows for `status`: none out of a call. Every state is named here, with no catch-all arm,
/// so a new state does not compile until this GUI says how to draw it (spec 016 SC-004).
#[must_use]
pub fn status_line(status: &CallStatus) -> String {
    match status {
        CallStatus::Idle => String::new(),
        CallStatus::Joining => tr!("Joining the call…").to_owned(),
        CallStatus::Connected => tr!("In the call.").to_owned(),
        CallStatus::Reconnecting { attempt } => tr!("Reconnecting (try {attempt})…", attempt = attempt),
        CallStatus::Failed(failure) => failure.to_string(),
        CallStatus::Leaving => tr!("Leaving the call…").to_owned(),
    }
}
