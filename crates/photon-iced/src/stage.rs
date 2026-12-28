//! The call stage (spec 017, rows 65 and 66): every tile in a grid, or one tile large with the
//! rest in a strip beside it, and each other person's menu for their volume.
//!
//! The choices live in [`Stage`]; [`Stage::update`] hands back the volume the core should play
//! a person at, so this module never holds a call.

use iced::Widget as _;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use iced::window;
use iced::widget::popover;
use iced::widget::popover::Position;
use iced::widget::{Space, column, container, mouse_area, opaque, responsive, row, shader, slider, stack, text};
use iced::{Element, Length, Size};
use photon_api::call_reactions::CallReactionsVm;
use photon_api::call_trust::CallTrustVm;
use photon_api::calls::LinkQuality;
use photon_api::calls::PausedVm;
use photon_api::calls::UnsupportedTrack;
use photon_api::calls::{ParticipantRow, SpeakingLook, UnsupportedVm, tile_notice};
use photon_api::connection::ConnectionVm;
use photon_api::connection::MEASURING;
use photon_api::connection::picture_line;
use photon_api::device_check::is_preview;
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_api::parts::{TileKind, TileVm};
use photon_api::screen_control::{ControlOf, ScreenAct};
use photon_api::share::ShareMarkVm;
use photon_api::share_zoom::Point as At;
use photon_api::share_zoom::ShareZoom;
use photon_api::video_recording;
use photon_api::{UserId, Volume};

use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::own_windows;
use crate::screen_control::{self, ControlLayer};
use crate::share_marks::{self, MarkLayer};
use crate::share_window::{self, BRING_BACK};
use crate::share_zoom::{self, ZoomMsg, ZoomableTile};
use crate::stage_pages::{self, GAP, Page, Split, tile_height};
use crate::take_out::{self, TakingOut};
use crate::breakout;
use crate::call_stage;
use photon_api::breakout::BreakoutVm;
use photon_api::stage::StageVm;
use photon_text::tr;

use crate::tile::VideoTile;
use crate::tile_chrome::Faces;
use crate::tile_chrome::INNER_RADIUS;
use crate::tile_chrome::{TileChrome, fallback_name};
use crate::tile_order::{Step, TileOrder};
use crate::video::VideoFrames;
use crate::windows::Windows;

/// With this many videos or more the stage follows whoever speaks, as the Bevy GUI does.
pub const SPEAKER_VIEW_FROM: usize = 9;

/// How loud a person plays until the user says otherwise.
const FULL: Volume = Volume::new(Volume::MAX);

/// One cell of the stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot {
    /// A camera or screen with a picture to draw.
    Video(FrameTarget),
    /// A person in the call with no video.
    Person(UserId),
}

impl Slot {
    #[must_use]
    pub const fn user(&self) -> &UserId {
        match self {
            Self::Video(target) => &target.user,
            Self::Person(user) => user,
        }
    }
}

/// What the stage reacts to.
// Not `Eq`: a wheel move carries a pointer position.
#[derive(Debug, Clone, PartialEq)]
pub enum StageMsg {
    /// A tile was clicked: show it large, or back in the grid when it already is.
    Focus(Slot),
    /// Show this tile large beside the one picked, or no longer.
    AlsoLarge(Slot),
    /// Verify this person: their menu closes, and the encryption area does the rest.
    Verify(UserId),
    /// Show this page of the tiles.
    TurnTo(usize),
    /// Show everybody in a grid, however many send video, or whoever speaks large again.
    ShowEverybody(bool),
    /// Keep the sharer's camera over their screen where it fills a window, or not.
    Presenter(bool),
    /// Swap this tile with the one before or after it.
    Move(Slot, Step),
    /// Open this person's menu, or close it when it is open.
    ToggleMenu(UserId),
    /// The volume slider moved to this percent.
    SetVolume(UserId, u8),
    /// Silence this person for the user alone, or play them again.
    ToggleMute(UserId),
    /// Receive this person's paused track again.
    RetryPaused(UserId, UnsupportedTrack),
    /// Hide this person's emoji for the user alone, or show them again.
    HideReactions(UserId, bool),
    /// Ask this person to mute their microphone.
    AskToMute(UserId),
    /// Take this person out of the call, once pressed twice.
    TakeOut(UserId),
    /// Let the person speak on the stage of the call, or have them listen.
    LetSpeak(UserId, bool),
    /// Put the person in a breakout room, or in the main room.
    MoveTo(UserId, Option<usize>),
    /// Zoom into, pan or fit this screen's picture.
    Zoom(FrameTarget, ZoomMsg),
    /// Hear a person over the others, or like them again.
    HearFirst(UserId, bool),
    /// Move this screen into a window of its own.
    PopOut(FrameTarget),
    /// Bring this screen back from its window to the stage.
    PutBack(FrameTarget),
    /// Take this screen's window full screen, or out of it: the main window's, when the
    /// screen has none of its own.
    Fullscreen(FrameTarget),
    /// Draw on this shared screen, or stop.
    Draw(FrameTarget),
    /// The user drew this line on this shared screen, or pointed at one place.
    Mark(FrameTarget, Vec<At>),
    /// Ask to control this shared screen, take that back, or stop controlling it.
    Control(FrameTarget),
    /// Let this person control the screen this user shares, or say no.
    LetControl(UserId, bool),
    /// Do these on the screen this user controls.
    Act(Vec<ScreenAct>),
    /// Let go of every key and button held there.
    LetGo,
    /// Open the small window with the whole call in it, or close it.
    CallWindow,
    /// This window has the focus: if it is the small call window, let it be resized.
    Focused(window::Id),
}

/// A volume for the core to apply to one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeChange {
    pub user: UserId,
    pub volume: Volume,
}

#[derive(Debug, Clone, Copy)]
struct Level {
    volume: Volume,
    muted: bool,
}

impl Level {
    const fn heard(self) -> Volume {
        if self.muted {
            Volume::new(0)
        } else {
            self.volume
        }
    }
}

/// The tiles the user chose not to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hidden {
    /// Their own camera.
    pub own_camera: bool,
    /// People who send no video, while someone does.
    pub without_video: bool,
}

/// The user's choices about the stage.
#[derive(Debug, Default)]
pub struct Stage {
    pinned: Option<Slot>,
    /// Shown large beside `pinned`, in the order they were picked.
    also_large: Vec<Slot>,
    order: TileOrder,
    /// The page of tiles on show, from 0. Drawing takes the last there is when it is past that.
    page: usize,
    /// Everybody shows in a grid, though there are enough of them to follow the speaker.
    everybody: bool,
    menu: Option<UserId>,
    /// The person with the open menu was asked to mute since it opened.
    asked: bool,
    /// How far taking them out of the call has come since the menu opened; `None` when this
    /// user does not moderate the room.
    taking: Option<TakingOut>,
    /// Who may speak in the call.
    speakers: StageVm,
    /// The breakout rooms of the call.
    groups: BreakoutVm,
    /// The shared screen the pointer draws on.
    drawing: Option<FrameTarget>,
    /// What people drew on the shared screens, for the tiles.
    marks: Arc<[ShareMarkVm]>,
    /// Whose screen this user controls, or asks to.
    control: ControlOf,
    /// This user's own shared screen, which is theirs to use as it is.
    own_screen: Option<FrameTarget>,
    /// How the person whose card is open reaches this device.
    connection: Option<ConnectionVm>,
    hidden: Hidden,
    /// Whose share shows on its offer card for a look, and so not among the tiles.
    previewed: Option<UserId>,
    levels: HashMap<UserId, Level>,
    /// The people heard over the others.
    heard_first: Arc<[UserId]>,
    look: SpeakingLook,
    /// How far each zoomed screen is zoomed; a screen not here shows all of its picture.
    zooms: HashMap<FrameTarget, ShareZoom>,
    /// Behind a cell because drawing remembers who spoke last.
    last_speaker: RefCell<Option<Slot>>,
    /// The sharer's camera shows over their screen where that fills a window.
    presenter: bool,
    /// This device's own camera preview, drawn mirrored.
    own_camera: Option<FrameTarget>,
    /// The hands that are up and the emoji that show, for the tiles.
    reactions: CallReactionsVm,
    /// The tracks that are paused, for the tiles to say so.
    paused: Arc<[PausedVm]>,
    /// What is known about each other person, for the tiles and cards.
    trust: CallTrustVm,
    /// Whose picture or sound cannot play, and why, for the tiles.
    notices: Arc<[UnsupportedVm]>,
}

impl Stage {
    /// Apply `message`; the volume to set on the core, if it changed one.
    pub fn update(&mut self, message: StageMsg) -> Option<VolumeChange> {
        match message {
            StageMsg::Focus(slot) => {
                if self.is_pinned(&slot) {
                    self.unpin(&slot);
                } else {
                    self.pinned = Some(slot);
                    self.also_large.clear();
                }
                None
            }
            StageMsg::TurnTo(page) => {
                self.page = page;
                None
            }
            StageMsg::ShowEverybody(on) => {
                self.everybody = on;
                self.page = 0;
                None
            }
            StageMsg::Presenter(shown) => {
                self.presenter = shown;
                None
            }
            StageMsg::AlsoLarge(slot) => {
                if self.is_pinned(&slot) {
                    self.unpin(&slot);
                } else {
                    self.also_large.push(slot);
                }
                None
            }
            StageMsg::Verify(_) => {
                self.menu = None;
                None
            }
            StageMsg::Move(slot, step) => {
                self.order.step(&slot, step);
                None
            }
            StageMsg::ToggleMenu(user) => {
                self.asked = false;
                self.taking = self.taking.map(|_| TakingOut::default());
                self.menu = if self.menu.as_ref() == Some(&user) {
                    None
                } else {
                    Some(user)
                };
                None
            }
            StageMsg::SetVolume(user, percent) => {
                let level = self.level_mut(&user);
                level.volume = Volume::new(percent);
                // Moving the slider is asking to hear them.
                level.muted = false;
                Some(change(user, *level))
            }
            StageMsg::ToggleMute(user) => {
                let level = self.level_mut(&user);
                level.muted = !level.muted;
                Some(change(user, *level))
            }
            StageMsg::Zoom(target, step) => {
                let zoomed = step.apply(&self.zoom_of(&target));
                if zoomed == ShareZoom::FIT {
                    self.zooms.remove(&target);
                } else {
                    tracing::debug!(scale = zoomed.scale, "share zoom");
                    self.zooms.insert(target, zoomed);
                }
                None
            }
            // The shell tells the core.
            StageMsg::AskToMute(_) => {
                self.asked = true;
                None
            }
            StageMsg::Draw(target) => {
                self.drawing = (self.drawing.as_ref() != Some(&target)).then_some(target);
                None
            }
            // The windows are the call area's: it opens or closes them and tells the stage.
            // Whose emoji are hidden, a retry and what is drawn on a share are the core's.
            StageMsg::HideReactions(..)
            | StageMsg::Mark(..)
            | StageMsg::TakeOut(_)
            | StageMsg::LetSpeak(..)
            | StageMsg::MoveTo(..)
            | StageMsg::RetryPaused(..)
            | StageMsg::PopOut(_)
            | StageMsg::PutBack(_)
            | StageMsg::Control(_)
            | StageMsg::LetControl(..)
            | StageMsg::Act(_)
            | StageMsg::LetGo
            | StageMsg::Fullscreen(_)
            | StageMsg::CallWindow
            | StageMsg::HearFirst(..)
            | StageMsg::Focused(_) => None,
        }
    }

    /// Whose card is open.
    #[must_use]
    pub const fn open_card(&self) -> Option<&UserId> {
        self.menu.as_ref()
    }

    /// The open card says how its person's voice and pictures arrive.
    pub fn show_connection(&mut self, connection: Option<&ConnectionVm>) {
        self.connection = connection.cloned();
    }

    /// How `user` reaches this device, in the card's words.
    fn connection_lines(&self, user: &UserId) -> Vec<String> {
        self.connection
            .as_ref()
            .filter(|connection| &connection.user == user)
            .map_or_else(|| vec![tr(MEASURING).to_owned()], ConnectionVm::lines)
    }

    /// Lets go of the pin on `slot`, if that is what is pinned.
    pub fn unpin(&mut self, slot: &Slot) {
        self.also_large.retain(|other| other != slot);
        if self.pinned.as_ref() == Some(slot) {
            self.pinned = (!self.also_large.is_empty()).then(|| self.also_large.remove(0));
        }
    }

    /// The one cell the small call window shows, of `slots`: the user's pick, else a shared
    /// screen, else whoever speaks or spoke last. This user's own camera only when it is all
    /// there is.
    #[must_use]
    pub fn small_focus(&self, slots: &[Slot], people: &[ParticipantRow]) -> Option<Slot> {
        if let Some(pinned) = self.pinned.as_ref().filter(|pin| slots.contains(pin)) {
            return Some(pinned.clone());
        }
        let screen = slots
            .iter()
            .find(|slot| matches!(slot, Slot::Video(t) if t.track == VideoTrack::Screen));
        if let Some(screen) = screen {
            return Some(screen.clone());
        }
        let own = |slot: &&Slot| matches!(slot, Slot::Video(t) if self.mirrored(t));
        let others: Vec<Slot> = slots.iter().filter(|slot| !own(slot)).cloned().collect();
        let mut last = self.last_speaker.borrow_mut();
        let shown = speaker_slot(&others, people, last.as_ref())
            .or_else(|| others.first().cloned());
        if shown.is_some() {
            last.clone_from(&shown);
        }
        drop(last);
        shown.or_else(|| slots.first().cloned())
    }

    /// How a speaking person's tile shows it.
    #[must_use]
    pub const fn look(&self) -> SpeakingLook {
        self.look
    }

    fn pins(&self) -> impl Iterator<Item = &Slot> {
        self.pinned.iter().chain(&self.also_large)
    }

    fn is_pinned(&self, slot: &Slot) -> bool {
        self.pins().any(|pin| pin == slot)
    }

    /// The tile card's button that shows `slot` large beside the one picked; `None` while
    /// nothing else is picked, when a click on the tile does.
    fn beside_button<'a>(&self, slot: &Slot) -> Option<Element<'a, StageMsg>> {
        self.pins().find(|pin| *pin != slot)?;
        let words = if self.is_pinned(slot) {
            tr!("Not large any more")
        } else {
            tr!("Show large as well")
        };
        let button = focusable_button(
            text(words).size(look::size::SMALL),
            StageMsg::AlsoLarge(slot.clone()),
        );
        Some(button.padding([4, 8]).style(look::ghost).boxed())
    }

    /// Whether the sharer's camera shows over their screen where that fills a window.
    #[must_use]
    pub const fn shows_presenter(&self) -> bool {
        self.presenter
    }

    /// How far `target`'s picture is zoomed.
    #[must_use]
    pub fn zoom_of(&self, target: &FrameTarget) -> ShareZoom {
        self.zooms.get(target).copied().unwrap_or(ShareZoom::FIT)
    }

    /// The screen the keys and the zoom bar act on: the only one shown large, or else the only
    /// one.
    #[must_use]
    pub fn zoomable(&self, slots: &[Slot], people: &[ParticipantRow]) -> Option<FrameTarget> {
        let screen = |slot: &Slot| match slot {
            Slot::Video(target) if target.track == VideoTrack::Screen => Some(target.clone()),
            _ => None,
        };
        let large = self.shown_large(slots, people);
        let looked_at = if large.is_empty() { slots } else { &large };
        let mut screens = looked_at.iter().filter_map(screen);
        screens.next().filter(|_| screens.next().is_none())
    }

    /// How loud `user` plays for this user, and whether muted for them.
    #[must_use]
    pub fn level(&self, user: &UserId) -> (Volume, bool) {
        self.levels
            .get(user)
            .map_or((FULL, false), |level| (level.volume, level.muted))
    }

    /// Forget everyone: the call ended, and the next one says how loud each person starts.
    pub fn reset(&mut self) {
        *self = Self {
            hidden: self.hidden,
            look: self.look,
            presenter: self.presenter,
            ..Self::default()
        };
    }

    /// Whose share is only previewed, and has no tile of its own yet.
    pub fn set_previewed(&mut self, user: Option<UserId>) {
        self.previewed = user;
    }

    /// The hands that are up and the emoji that show now.
    pub fn show_reactions(&mut self, reactions: &CallReactionsVm) {
        self.reactions.clone_from(reactions);
    }

    /// The breakout rooms of the call.
    pub fn show_breakout(&mut self, groups: &BreakoutVm) {
        self.groups.clone_from(groups);
    }

    /// Who may speak in the call.
    pub fn show_speakers(&mut self, speakers: &StageVm) {
        self.speakers.clone_from(speakers);
    }

    /// Who may speak in the call, as last shown.
    #[must_use]
    pub const fn speakers(&self) -> &StageVm {
        &self.speakers
    }

    /// Whether this user may take people out of the call.
    pub fn show_may_take_out(&mut self, may: bool) {
        self.taking = may.then(|| self.taking.unwrap_or_default());
    }

    /// The button that takes the person with the open menu out was pressed; whether to do it.
    pub fn press_take_out(&mut self) -> bool {
        self.taking.as_mut().is_some_and(TakingOut::press)
    }

    /// The tracks that are paused now.
    pub fn show_paused(&mut self, paused: &Arc<[PausedVm]>) {
        self.paused.clone_from(paused);
    }

    /// What is known about each other person in the call.
    pub fn show_trust(&mut self, trust: &CallTrustVm) {
        self.trust.clone_from(trust);
    }

    /// What people drew on the shared screens now.
    pub fn show_marks(&mut self, marks: &Arc<[ShareMarkVm]>) {
        self.marks.clone_from(marks);
    }

    /// Whose screen this user controls now, or asks to.
    pub fn show_control(&mut self, of: &ControlOf, own_screen: Option<&FrameTarget>) {
        self.control.clone_from(of);
        self.own_screen = own_screen.cloned();
    }

    /// The button that asks to control the share at `target`, unless it is this user's own.
    #[must_use]
    pub fn control_button<'a>(&self, target: &FrameTarget) -> Option<Element<'a, StageMsg>> {
        let others = self.own_screen.as_ref() != Some(target);
        others.then(|| screen_control::button(target, &self.control))
    }

    /// `picture`, the share at `target` with its picture's `size`, under what people draw on it
    /// and what passes the mouse on while this user controls it.
    #[must_use]
    pub fn with_marks<'a>(
        &self,
        picture: Element<'a, StageMsg>,
        target: &FrameTarget,
        size: (u32, u32),
    ) -> Element<'a, StageMsg> {
        let zoom = self.zoom_of(target);
        let layer = MarkLayer::new(target, size, zoom, &self.marks, self.draws_on(target));
        let layer = layer.map(iced::Widget::boxed);
        let controls = matches!(&self.control, ControlOf::Theirs(on) if on == target)
            && !self.draws_on(target);
        let hands = controls.then(|| ControlLayer::new(size, zoom).boxed());
        stack(std::iter::once(picture).chain(layer).chain(hands)).boxed()
    }

    /// Whether the pointer draws on the share at `target`.
    #[must_use]
    pub fn draws_on(&self, target: &FrameTarget) -> bool {
        self.drawing.as_ref() == Some(target)
    }

    /// Whose picture or sound cannot play now, and why.
    pub fn show_notices(&mut self, notices: &Arc<[UnsupportedVm]>) {
        self.notices.clone_from(notices);
    }

    /// What the tile of `slot` says of media that cannot play. A share that never showed a
    /// picture has no tile, so its person's own tile speaks for it.
    fn notice(&self, slot: &Slot, frames: &VideoFrames) -> Option<Arc<str>> {
        let user = slot.user();
        if matches!(slot, Slot::Video(target) if target.track == VideoTrack::Screen) {
            return tile_notice(&self.notices, user, TileKind::Screen);
        }
        let screen_shown = frames
            .pictures()
            .any(|(target, _)| target.track == VideoTrack::Screen && &target.user == user);
        tile_notice(&self.notices, user, TileKind::Camera).or_else(|| {
            (!screen_shown)
                .then(|| tile_notice(&self.notices, user, TileKind::Screen))
                .flatten()
        })
    }

    #[must_use]
    pub const fn reactions(&self) -> &CallReactionsVm {
        &self.reactions
    }

    /// The volumes the call plays people at. One already set here stands: the call's may still
    /// be on its way to it.
    pub fn show_volumes(&mut self, volumes: &[(UserId, Volume)]) {
        for (user, volume) in volumes {
            let muted = volume.percent() == 0;
            self.levels.entry(user.clone()).or_insert(Level {
                volume: if muted { FULL } else { *volume },
                muted,
            });
        }
    }

    /// Whom the user hears over the others.
    pub fn show_heard_first(&mut self, people: &Arc<[UserId]>) {
        self.heard_first = Arc::clone(people);
    }

    /// The tile of this device's own camera preview, which is drawn flipped like a mirror.
    pub fn set_own_camera(&mut self, own_camera: Option<FrameTarget>) {
        self.own_camera = own_camera;
    }

    /// Whether `target` is drawn flipped left to right: only this device's own camera.
    #[must_use]
    pub fn mirrored(&self, target: &FrameTarget) -> bool {
        self.own_camera.as_ref() == Some(target)
    }

    /// How a speaking person's tile shows it.
    pub const fn set_look(&mut self, look: SpeakingLook) {
        self.look = look;
    }

    /// Which tiles the user chose not to see.
    pub const fn set_hidden(&mut self, hidden: Hidden) {
        self.hidden = hidden;
    }

    /// The cells to draw, in the user's order: those of [`slots`] without the ones they hid.
    ///
    /// People without video stay until another person sends some, so the user's own camera or
    /// screen never hides the person they talk to. Their own camera stays while it is all there
    /// is.
    #[must_use]
    pub fn slots<'a>(
        &self,
        people: &[ParticipantRow],
        targets: impl Iterator<Item = &'a FrameTarget>,
    ) -> Vec<Slot> {
        let previewed = |target: &FrameTarget| {
            target.track == VideoTrack::Screen && self.previewed.as_ref() == Some(&target.user)
        };
        let mut slots = slots(people, targets.filter(|target| !previewed(target)));
        let own_camera = |slot: &Slot| matches!(slot, Slot::Video(t) if self.mirrored(t));
        if self.hidden.own_camera && slots.iter().any(|slot| !own_camera(slot)) {
            slots.retain(|slot| !own_camera(slot));
        }
        let video = |slot: &Slot| matches!(slot, Slot::Video(_));
        let theirs = |slot: &Slot| people.iter().any(|person| &person.user == slot.user());
        if self.hidden.without_video && slots.iter().any(|slot| video(slot) && theirs(slot)) {
            slots.retain(video);
        }
        // A share is for everybody who watches it, also from another breakout room.
        let share = |slot: &Slot| matches!(slot, Slot::Video(t) if t.track == VideoTrack::Screen);
        slots.retain(|slot| share(slot) || self.groups.sees(slot.user()));
        self.order.arrange(&mut slots);
        slots
    }

    fn level_mut(&mut self, user: &UserId) -> &mut Level {
        self.levels.entry(user.clone()).or_insert(Level {
            volume: FULL,
            muted: false,
        })
    }

    /// Whether a watch party is on, as Bevy's `ShownFocus::watch` has it: the user's pick is a
    /// screen while it is still on the stage, or with no pick some screen is.
    #[must_use]
    pub fn watching(&self, slots: &[Slot]) -> bool {
        let screen = |slot: &Slot| matches!(slot, Slot::Video(t) if t.track == VideoTrack::Screen);
        let mut picked = self.pins().filter(|pin| slots.contains(pin)).peekable();
        if picked.peek().is_some() {
            picked.any(screen)
        } else {
            slots.iter().any(screen)
        }
    }

    /// The cells shown large: every pick of the user that is still on the stage, or else what
    /// [`Self::shown_focus`] has.
    #[must_use]
    pub fn shown_large(&self, slots: &[Slot], people: &[ParticipantRow]) -> Vec<Slot> {
        let picked = self.pins().filter(|pin| slots.contains(pin));
        let picked: Vec<Slot> = picked.cloned().collect();
        if picked.is_empty() {
            self.shown_focus(slots, people).into_iter().collect()
        } else {
            picked
        }
    }

    /// Whether there are so many tiles that whoever speaks is shown large: [`SPEAKER_VIEW_FROM`]
    /// videos, or more people than a page holds, where the speaker could be on another.
    fn follows_speaker(slots: &[Slot]) -> bool {
        let videos = slots.iter().filter(|slot| matches!(slot, Slot::Video(_)));
        videos.count() >= SPEAKER_VIEW_FROM || slots.len() > stage_pages::PAGE
    }

    /// The cell shown large, if any: the user's first pick while it is still on the stage, else the
    /// speaker in a call [`large enough`](Self::follows_speaker) unless they want everybody.
    pub fn shown_focus(&self, slots: &[Slot], people: &[ParticipantRow]) -> Option<Slot> {
        if let Some(pinned) = self.pins().find(|pin| slots.contains(pin)) {
            return Some(pinned.clone());
        }
        if self.everybody || !Self::follows_speaker(slots) {
            return None;
        }
        let mut last = self.last_speaker.borrow_mut();
        let speaker = speaker_slot(slots, people, last.as_ref()).or_else(|| slots.first().cloned());
        last.clone_from(&speaker);
        speaker
    }
}

/// The button of a person's volume card that turns everyone else down while they speak.
pub const HEAR_FIRST: &str = "Hear them over the others";
/// The buttons of a person's volume card about the emoji they send.
pub const HIDE_REACTIONS: &str = "Hide their reactions";
/// See [`HIDE_REACTIONS`].
pub const SHOW_REACTIONS: &str = "Show their reactions";
/// The speaker in the corner of each other person's tile, which opens their volume card.
pub const VOLUME_BUTTON: &str = "stage-tile-volume";
/// The button that receives a paused track again.
pub const RETRY_PAUSED: &str = "Retry";
/// Moves a screen or camera into a window of its own.
const POP_OUT: &str = "Pop out";
/// The speaker's gap from the tile's corner, and its height: its icon and padding.
const CORNER: f32 = 8.0;
const SPEAKER: f32 = 28.0;

/// The button of a person's card that starts verifying them.
pub const VERIFY: &str = "Verify";

/// What a popped-out screen's or camera's tile shows on the stage while the picture is in its own window.
fn popped_out<'a>(height: f32) -> Element<'a, StageMsg> {
    container(
        text(tr!("Popped out into its own window"))
            .size(crate::look::size::SMALL)
            .style(crate::look::quiet_text),
    )
    .center(Length::Fill)
    .height(height)
    .style(crate::look::island)
        .boxed()
}

/// The tile for `slot`: a person's name, whether they speak, whether their microphone is off,
/// whether they send music and how their connection holds up; on their face, not on their
/// screen, their raised hand and the emoji they sent.
pub(crate) fn tile_vm(slot: &Slot, people: &[ParticipantRow], reactions: &CallReactionsVm) -> TileVm {
    let screen = matches!(slot, Slot::Video(target) if target.track == VideoTrack::Screen);
    let reactions = (!screen).then_some(reactions);
    let user = slot.user();
    let person = people.iter().find(|person| &person.user == user);
    TileVm {
        user: user.clone(),
        name: Arc::from(fallback_name(user)),
        kind: match slot {
            Slot::Video(target) if target.track == VideoTrack::Screen => TileKind::Screen,
            Slot::Video(_) => TileKind::Camera,
            Slot::Person(_) => TileKind::Avatar,
        },
        speaking: person.is_some_and(|person| person.speaking),
        microphone_muted: person.is_some_and(|person| person.microphone_muted),
        deafened: person.is_some_and(|person| person.deafened),
        music: person.is_some_and(|person| person.music),
        trust: None,
        connection: person.map_or_else(LinkQuality::default, |person| person.connection),
        unsupported: None,
        paused: Arc::default(),
        hand: reactions.and_then(|now| now.place(user)),
        reaction: reactions.and_then(|now| now.reaction(user)).cloned(),
    }
}

/// The button that asks `person` to mute, once their microphone is on; what became of it
/// after the press.
fn ask_to_mute<'a>(person: &ParticipantRow, asked: bool) -> Option<Element<'a, StageMsg>> {
    if person.microphone_muted {
        return None;
    }
    if asked {
        return Some(
            text(tr!("Asked. They see it if they use Photon."))
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed(),
        );
    }
    Some(
        focusable_button(
            text(tr!("Ask to mute")).size(look::size::SMALL),
            StageMsg::AskToMute(person.user.clone()),
        )
        .padding([4, 8])
        .style(look::ghost)
        .boxed(),
    )
}

const fn is_screen(slot: &Slot) -> bool {
    matches!(slot, Slot::Video(target) if matches!(target.track, VideoTrack::Screen))
}

/// Whether `slot` is the first of its person's cells.
fn is_first(slot: &Slot, slots: &[Slot]) -> bool {
    slots.iter().find(|other| other.user() == slot.user()) == Some(slot)
}

/// The words over a person's tile for each of their paused tracks, with a retry where one can
/// help; `None` when nothing is paused.
fn paused_card<'a>(paused: Vec<PausedVm>) -> Option<Element<'a, StageMsg>> {
    if paused.is_empty() {
        return None;
    }
    let lines = paused.into_iter().map(|paused| {
        let words = text(String::from(&*paused.notice)).size(look::size::SMALL);
        let mut line = column![words].spacing(6).align_x(iced::Center);
        if paused.can_retry {
            line = line.push(
                focusable_button(
                    text(tr(RETRY_PAUSED)).size(look::size::SMALL),
                    StageMsg::RetryPaused(paused.user, paused.track),
                )
                .padding([4, 10])
                .style(look::secondary)
                .boxed(),
            );
        }
        line.boxed()
    });
    let card = container(column(lines).spacing(10).align_x(iced::Center))
        .padding(10)
        .style(look::raised);
    // Along the top, clear of the person's picture and of the speaker in the corner.
    Some(
        container(opaque(card))
            .center_x(Length::Fill)
            .padding([CORNER, CORNER + SPEAKER + 8.0])
            .boxed(),
    )
}

const fn change(user: UserId, level: Level) -> VolumeChange {
    VolumeChange {
        user,
        volume: level.heard(),
    }
}

/// The cells of the stage: each video in the order it first showed a picture, then one cell
/// for each person in the call who has none.
#[must_use]
pub fn slots<'a>(
    people: &[ParticipantRow],
    targets: impl Iterator<Item = &'a FrameTarget>,
) -> Vec<Slot> {
    let mut slots: Vec<Slot> = targets
        .filter(|target| !is_preview(target) && !video_recording::is_preview(target))
        .cloned()
        .map(Slot::Video)
        .collect();
    let without_video: Vec<Slot> = people
        .iter()
        .filter(|person| !slots.iter().any(|slot| slot.user() == &person.user))
        .map(|person| Slot::Person(person.user.clone()))
        .collect();
    slots.extend(without_video);
    slots
}

/// How many of `count` people are heard side by side: as square as the count allows.
#[must_use]
pub fn columns(count: usize) -> usize {
    (1..=count)
        .find(|c| c.saturating_mul(*c) >= count)
        .unwrap_or(1)
}

/// Where each person is heard, from -1 on the left to 1 on the right, as in a square grid.
///
/// Making one tile large, or the window another shape, moves nobody: voices do not jump about,
/// and stay apart where the tiles are all above each other.
#[must_use]
pub fn places(slots: &[Slot]) -> Vec<(UserId, f32)> {
    let share = |slot: &Slot| matches!(slot, Slot::Video(t) if t.track == VideoTrack::Screen);
    let mut places: Vec<(UserId, f32)> = Vec::new();
    // A person is where their face is; a share of theirs counts only without one.
    for faces in [true, false] {
        for row in slots.chunks(columns(slots.len()).max(1)) {
            let count = f32::from(u16::try_from(row.len()).unwrap_or(u16::MAX));
            let mut middle = -count.recip();
            for slot in row {
                middle += 2.0 / count;
                let known = places.iter().any(|(user, _)| user == slot.user());
                if share(slot) != faces && !known {
                    places.push((slot.user().clone(), middle - 1.0));
                }
            }
        }
    }
    places
}

/// The cell to show large for whoever speaks: `last` while its person still speaks or nobody
/// does, else a speaker's camera, else their screen, else their avatar.
#[must_use]
pub fn speaker_slot(
    slots: &[Slot],
    people: &[ParticipantRow],
    last: Option<&Slot>,
) -> Option<Slot> {
    let speaking = |slot: &Slot| {
        people
            .iter()
            .any(|person| person.speaking && &person.user == slot.user())
    };
    let anyone = people.iter().any(|person| person.speaking);
    if let Some(last) = last.filter(|last| slots.contains(last))
        && (speaking(last) || !anyone)
    {
        return Some(last.clone());
    }
    let track = |wanted: VideoTrack| {
        slots
            .iter()
            .find(|slot| matches!(slot, Slot::Video(t) if t.track == wanted) && speaking(slot))
    };
    track(VideoTrack::Camera)
        .or_else(|| track(VideoTrack::Screen))
        .or_else(|| slots.iter().find(|slot| speaking(slot)))
        .cloned()
}

impl Stage {
    /// The stage for the call: the grid, or the focus with the rest in a strip. An avatar card
    /// shows its person's picture from `faces`.
    pub fn view<'a>(
        &'a self,
        people: &'a [ParticipantRow],
        frames: &'a VideoFrames,
        windows: &'a Windows,
        faces: &Faces,
    ) -> Element<'a, StageMsg> {
        let slots = self.slots(people, frames.pictures().map(|(target, _)| target));
        if slots.is_empty() {
            return Space::new().boxed();
        }
        // What is in a window of its own is seen there: speaking does not make its place large.
        let here = |slot: &&Slot| !matches!(slot, Slot::Video(t) if windows.is_popped(t));
        let on_stage: Vec<Slot> = slots.iter().filter(here).cloned().collect();
        let mut large = self.shown_large(&on_stage, people);
        if large.len() > 1 && large.len() == slots.len() {
            // Nobody is left for the strip, so the grid gives them more room.
            large.clear();
        }
        let zoomable = self.zoomable(&slots, people);
        let faces = faces.clone();
        let everybody = (self.pins().next().is_none() && Self::follows_speaker(&on_stage))
            .then_some(self.everybody);
        // The tiles grow to fill the stage, as large as its size allows.
        responsive(move |size| {
            let tile = |slot: &Slot, height: f32| {
                self.tile((slot, is_first(slot, &slots)), people, frames, (windows, &faces), zoomable.as_ref(), height)
            };
            let grid = |cells: &[&Slot], (across, rows): (usize, usize), room: Size, pad: bool| {
                let screens = cells.iter().filter(|slot| is_screen(slot)).count();
                let height = tile_height(room, across, rows, screens);
                column(cells.chunks(across).map(|cells| {
                    // On the last of several pages a tile is no wider than on the others.
                    let spare = if pad { across.saturating_sub(cells.len()) } else { 0 };
                    row(cells.iter().map(|slot| tile(slot, height)))
                        .extend((0..spare).map(|_| Space::new().width(Length::Fill).boxed()))
                        .spacing(GAP)
                        .boxed()
                }))
                .spacing(GAP)
            };
            let rest: Vec<&Slot> = slots.iter().filter(|slot| !large.contains(slot)).collect();
            let strip = !large.is_empty();
            let screens = large.iter().filter(|slot| is_screen(slot)).count();
            let fit = |height: f32| {
                let room = Size::new(size.width, height);
                let split = strip.then(|| Split::of(room, large.len(), screens));
                let room = split.map_or(room, |split| split.strip);
                (Page::fit(room, rest.len(), self.page), room, split)
            };
            let (mut page, mut room, mut split) = fit(size.height);
            let bar = everybody.is_some() || page.of > 1;
            if bar {
                (page, room, split) = fit(size.height - stage_pages::BAR);
            }
            let shown = rest.get(page.tiles.clone()).unwrap_or_default();
            let small = grid(shown, (page.across, page.rows), room, page.of > 1);
            let tiles = if let Some(split) = split {
                let cells: Vec<&Slot> = large.iter().collect();
                let large = grid(&cells, (split.across, split.rows), split.large, false);
                if split.below {
                    container(column![large, small].spacing(GAP)).center(Length::Fill).boxed()
                } else {
                    row![
                        container(large).width(Length::FillPortion(3)),
                        small.width(Length::FillPortion(1)),
                    ]
                    .spacing(GAP)
                    .boxed()
                }
            } else {
                container(small).center(Length::Fill).boxed()
            };
            if !bar {
                return tiles;
            }
            let bar = container(stage_pages::bar(&page, everybody)).center_x(Length::Fill);
            column![container(tiles).height(Length::Fill), bar]
                .spacing(GAP)
                .boxed()
        })
        .boxed()
    }

    fn tile<'a>(
        &self,
        (slot, first): (&Slot, bool),
        people: &[ParticipantRow],
        frames: &'a VideoFrames,
        (windows, faces): (&Windows, &Faces),
        zoomable: Option<&FrameTarget>,
        height: f32,
    ) -> Element<'a, StageMsg> {
        // One tile of a person says what of theirs is paused: the paused track itself has no
        // picture, so it may have no tile of its own.
        let paused = if first {
            self.paused.iter().filter(|paused| &paused.user == slot.user()).cloned().collect()
        } else {
            Arc::default()
        };
        let tile = TileVm {
            trust: self.trust.of(slot.user()),
            unsupported: self.notice(slot, frames),
            paused,
            ..tile_vm(slot, people, &self.reactions)
        };
        let picture: Option<Element<'a, StageMsg>> = match slot {
            Slot::Video(target) if windows.is_popped(target) => Some(popped_out(height)),
            Slot::Video(target) => frames.picture(target).map(|picture| {
                let video = VideoTile::new(target.clone(), picture.clone(), frames.gpu().clone())
                    .mirrored(self.mirrored(target))
                    .seen_by(frames.sights());
                if target.track == VideoTrack::Screen {
                    let zoomed = ZoomableTile::new(
                        video,
                        target.clone(),
                        self.zoom_of(target),
                        (picture.width, picture.height),
                    );
                    let share = shader(zoomed).width(Length::Fill).height(height).boxed();
                    self.with_marks(share, target, (picture.width, picture.height))
                } else {
                    shader(video.filling(INNER_RADIUS))
                        .width(Length::Fill)
                        .height(height)
                        .boxed()
                }
            }),
            Slot::Person(_) => None,
        };
        let mut chrome = TileChrome::of(&tile);
        let paused = paused_card(std::mem::take(&mut chrome.paused));
        let face = chrome.into_view(self.look, picture, faces.get(slot.user()), height);
        let mut cell = column![].spacing(4).width(Length::Fill);
        if let Slot::Video(target) = slot
            && target.track == VideoTrack::Screen
        {
            let popped = windows.is_popped(target);
            let (label, message) = if popped {
                (tr(BRING_BACK), StageMsg::PutBack(target.clone()))
            } else {
                (tr(POP_OUT), StageMsg::PopOut(target.clone()))
            };
            let first = own_windows::POSSIBLE
                .then(|| focusable_button(text(label), message).boxed());
            // A popped-out screen goes full screen in its own window.
            let mut buttons = row![].extend(first).spacing(8);
            if !popped {
                buttons = buttons.push(
                    focusable_button(
                        text(share_window::fullscreen_label(false)),
                        StageMsg::Fullscreen(target.clone()),
                    )
                    .boxed(),
                );
                buttons = buttons.push(share_marks::button(target, self.draws_on(target)));
                buttons = buttons.extend(self.control_button(target));
            }
            cell = cell.push(buttons.boxed());
        }
        if let Some(target) = zoomable.filter(|target| {
            matches!(slot, Slot::Video(t) if &t == target) && !windows.is_popped(target)
        }) {
            cell = cell.push(share_zoom::bar(target, &self.zoom_of(target)));
        }
        let face: Element<'a, StageMsg> =
            focusable_button(face, StageMsg::Focus(slot.clone()))
                .padding(0)
                .style(look::bare)
                .boxed();
        let user = slot.user();
        // Only other people have a volume; the local preview is not in the call's list.
        if let Some(person) = people.iter().find(|person| &person.user == user && !person.me) {
            // A right click on the tile opens their volume card too, as Bevy's tile menu.
            let face = mouse_area(face)
                .on_right_press(StageMsg::ToggleMenu(user.clone()))
                .boxed();
            cell = cell.push(
                stack(
                    std::iter::once(face)
                        .chain(paused)
                        .chain([self.volume_layer(person, slot, frames, windows)]),
                )
                .boxed(),
            );
        } else {
            cell = cell.push(face);
        }
        cell.boxed()
    }

    /// The card's button that hides `user`'s emoji for this user alone, or shows them again.
    fn reactions_button<'a>(&self, user: &UserId) -> Element<'a, StageMsg> {
        let hides = self.reactions.hides(user);
        focusable_button(
            text(if hides { tr(SHOW_REACTIONS) } else { tr(HIDE_REACTIONS) }).size(look::size::SMALL),
            StageMsg::HideReactions(user.clone(), !hides),
        )
        .padding([4, 8])
        .style(if hides { look::selected_row } else { look::ghost })
        .boxed()
    }

    /// The card's button that turns everyone else down while `user` speaks.
    fn first_button<'a>(&self, user: &UserId) -> Element<'a, StageMsg> {
        let first = self.heard_first.contains(user);
        focusable_button(
            text(tr(HEAR_FIRST)).size(look::size::SMALL),
            StageMsg::HearFirst(user.clone(), !first),
        )
        .padding([4, 8])
        .style(if first { look::selected_row } else { look::ghost })
        .boxed()
    }

    /// The layer over a person's tile: a small speaker in its top right corner, and while it is
    /// open the card under it, with their volume, the way to ask them to mute and, for a camera,
    /// its own window. Nothing is stacked under the tile, so opening it moves no tile.
    fn volume_layer<'a>(
        &self,
        person: &ParticipantRow,
        slot: &Slot,
        frames: &VideoFrames,
        windows: &Windows,
    ) -> Element<'a, StageMsg> {
        let user = &person.user;
        let muted = self.level(user).1;
        let open = self.menu.as_ref() == Some(user);
        let speaker = focusable_button(
            icons::tinted(
                if muted { Icon::VolumeX } else { Icon::Volume },
                16.0,
                if muted { look::alarm } else { |_: &iced::Theme| iced::Color::WHITE },
            ),
            StageMsg::ToggleMenu(user.clone()),
        )
        .named(tr!("Volume and options"))
        .padding(6)
        .style(look::over_video);
        let speaker = container(speaker).id(VOLUME_BUTTON);
        // The card hangs right under the speaker that opened it, so the pointer barely moves.
        // It floats over the window: a small tile would cut most of it off.
        let card = open.then(|| self.person_card(person, slot, frames, windows));
        let menu = popover(speaker, card)
            .position(Position::Bottom)
            .gap(4)
            .on_close(StageMsg::ToggleMenu(user.clone()));
        container(menu)
            .align_right(Length::Fill)
            .padding(CORNER)
            .boxed()
    }

    /// The card of `person`, which their tile's speaker opens.
    fn person_card<'a>(
        &self,
        person: &ParticipantRow,
        slot: &Slot,
        frames: &VideoFrames,
        windows: &Windows,
    ) -> Element<'a, StageMsg> {
        let user = &person.user;
        let (volume, muted) = self.level(user);
        let percent = volume.percent();
        let id = user.clone();
        let card = row![
            slider(0..=Volume::MAX, percent, move |p| StageMsg::SetVolume(
                id.clone(),
                p
            ))
            .width(140),
            text(tr!("{percent}%", percent = percent))
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .width(40),
            focusable_button(
                text(if muted {
                    tr!("Unmute for me")
                } else {
                    tr!("Mute for me")
                })
                .size(look::size::SMALL),
                StageMsg::ToggleMute(user.clone()),
            )
            .padding([4, 8])
            .style(if muted { look::selected_row } else { look::ghost }),
        ]
        .spacing(10)
        .align_y(iced::Center);
        let mut card = column![card]
            .extend(ask_to_mute(person, self.asked))
            .extend(breakout::moves(&self.groups, user))
            .extend(call_stage::button(&self.speakers, user))
            .extend(self.taking.map(|taking| take_out::button(user, taking)))
            .spacing(6);
        card = card.extend(self.trust_row(user));
        if let Slot::Video(target) = slot
            && target.track == VideoTrack::Camera
            && own_windows::POSSIBLE
        {
            let (label, message) = if windows.is_popped(target) {
                (tr(BRING_BACK), StageMsg::PutBack(target.clone()))
            } else {
                (tr(POP_OUT), StageMsg::PopOut(target.clone()))
            };
            let window = focusable_button(text(label).size(look::size::SMALL), message)
                .padding([4, 8])
                .style(look::ghost);
            card = card.push(window.boxed());
        }
        let size = match slot {
            Slot::Video(target) => frames.picture(target),
            Slot::Person(_) => None,
        }
        .map(|picture| picture_line((picture.width, picture.height)));
        let lines = self.connection_lines(user).into_iter().chain(size).map(|line| {
            text(line)
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed()
        });
        let card = card.extend(lines);
        let card = card.extend(self.beside_button(slot));
        let card = card.extend(self.order.buttons(slot));
        container(card.push(self.first_button(user)).push(self.reactions_button(user)))
            .padding([6, 10])
            .style(look::raised)
            .boxed()
    }

    /// What is known about `user`, for their card, with the way to verify them where that
    /// would settle it.
    fn trust_row<'a>(&self, user: &UserId) -> Option<Element<'a, StageMsg>> {
        let trust = self.trust.of(user)?;
        let words = text(trust.label())
            .size(look::size::SMALL)
            .style(if trust.badge().is_some() { look::alarm_text } else { look::quiet_text });
        let mut line = row![words].spacing(10).align_y(iced::Center);
        if trust.can_verify() {
            line = line.push(
                focusable_button(
                    text(tr(VERIFY)).size(look::size::SMALL),
                    StageMsg::Verify(user.clone()),
                )
                .padding([4, 8])
                .style(look::ghost)
                .boxed(),
            );
        }
        Some(line.boxed())
    }
}

#[cfg(test)]
mod tests {
    use photon_api::ids::DeviceId;

    use super::*;

    fn user(name: &str) -> UserId {
        UserId::new(format!("@{name}:example.org"))
    }

    #[test]
    fn only_the_own_camera_is_mirrored() {
        let camera = |name: &str| FrameTarget {
            user: user(name),
            device: DeviceId::new("D"),
            track: VideoTrack::Camera,
        };
        let mut stage = Stage::default();
        assert!(!stage.mirrored(&camera("me")));
        stage.set_own_camera(Some(camera("me")));
        assert!(stage.mirrored(&camera("me")));
        assert!(!stage.mirrored(&camera("you")));
        stage.set_own_camera(None);
        assert!(!stage.mirrored(&camera("me")));
    }

    fn person(name: &str, speaking: bool) -> ParticipantRow {
        ParticipantRow {
            me: false,
            user: user(name),
            speaking,
            microphone_muted: false,
            deafened: false,
            music: false,
            connection: LinkQuality::Fine,
        }
    }

    fn video(name: &str, track: VideoTrack) -> FrameTarget {
        FrameTarget {
            user: user(name),
            device: DeviceId::new("DEVICE"),
            track,
        }
    }

    fn set_speaking(people: &mut [ParticipantRow], at: usize, speaking: bool) {
        if let Some(person) = people.get_mut(at) {
            person.speaking = speaking;
        }
    }

    #[test]
    fn the_grid_is_as_square_as_the_count_allows() {
        let shown: Vec<usize> = (0..=10).map(columns).collect();
        assert_eq!(shown, [1, 1, 2, 2, 2, 3, 3, 3, 3, 3, 4]);
    }

    #[test]
    fn videos_come_first_then_one_cell_for_each_person_without_one() {
        let people = [person("alice", false), person("bob", false)];
        let target = video("bob", VideoTrack::Camera);
        let cells = slots(&people, std::iter::once(&target));
        assert_eq!(cells, [Slot::Video(target), Slot::Person(user("alice"))]);
    }

    #[test]
    fn the_own_camera_can_be_hidden_unless_it_is_all_there_is() {
        let own = video("me", VideoTrack::Camera);
        let own_screen = video("me", VideoTrack::Screen);
        let people = [person("alice", false)];
        let mut stage = Stage::default();
        stage.set_own_camera(Some(own.clone()));
        let all = stage.slots(&people, [&own, &own_screen].into_iter());
        assert_eq!(all.len(), 3);

        stage.set_hidden(Hidden {
            own_camera: true,
            ..Hidden::default()
        });
        assert_eq!(
            stage.slots(&people, [&own, &own_screen].into_iter()),
            [Slot::Video(own_screen), Slot::Person(user("alice"))]
        );
        assert_eq!(
            stage.slots(&[], std::iter::once(&own)),
            [Slot::Video(own)],
            "alone in the call, the stage is not left empty"
        );
    }

    #[test]
    fn a_previewed_share_has_no_tile_until_it_is_watched() {
        let (bob, screen) = (video("bob", VideoTrack::Camera), video("bob", VideoTrack::Screen));
        let mut stage = Stage::default();
        stage.set_previewed(Some(user("bob")));
        let targets = || [&bob, &screen].into_iter();
        assert_eq!(stage.slots(&[], targets()), [Slot::Video(bob.clone())]);

        stage.set_previewed(None);
        assert_eq!(stage.slots(&[], targets()).len(), 2);
    }

    #[test]
    fn people_without_video_can_be_hidden_while_someone_has_video() {
        let bob = video("bob", VideoTrack::Camera);
        let people = [person("alice", true), person("bob", false)];
        let mut stage = Stage::default();
        stage.set_hidden(Hidden {
            without_video: true,
            ..Hidden::default()
        });
        assert_eq!(
            stage.slots(&people, std::iter::once(&bob)),
            [Slot::Video(bob)]
        );
        assert_eq!(
            stage.slots(&people, std::iter::empty()).len(),
            2,
            "a voice call still shows everyone"
        );
        stage.reset();
        assert!(stage.hidden.without_video, "the next call hides them too");
    }

    #[test]
    fn the_own_pictures_do_not_hide_the_person_without_video() {
        let own = video("me", VideoTrack::Camera);
        let people = [person("alice", false)];
        let mut stage = Stage::default();
        let alice = Slot::Person(user("alice"));
        stage.set_own_camera(Some(own.clone()));
        stage.set_hidden(Hidden {
            own_camera: false,
            without_video: true,
        });
        assert_eq!(
            stage.slots(&people, std::iter::once(&own)),
            [Slot::Video(own.clone()), alice.clone()]
        );
        stage.set_hidden(Hidden {
            own_camera: true,
            without_video: true,
        });
        assert_eq!(stage.slots(&people, std::iter::once(&own)), [alice]);
    }

    #[test]
    fn a_click_focuses_a_tile_and_a_second_click_returns_to_the_grid() {
        let people = [person("alice", false)];
        let cells = [Slot::Person(user("alice"))];
        let mut stage = Stage::default();
        stage.update(StageMsg::Focus(cells[0].clone()));
        assert_eq!(stage.shown_focus(&cells, &people), Some(cells[0].clone()));
        stage.update(StageMsg::Focus(cells[0].clone()));
        assert_eq!(stage.shown_focus(&cells, &people), None);
    }

    #[test]
    fn several_tiles_are_shown_large_until_each_is_let_go() {
        let cells = ["alice", "bob", "cat"].map(|name| Slot::Person(user(name)));
        let [alice, bob, cat] = cells.clone();
        let mut stage = Stage::default();
        assert!(stage.beside_button(&alice).is_none(), "a click picks the first");
        stage.update(StageMsg::Focus(alice.clone()));
        assert!(stage.beside_button(&alice).is_none());
        assert!(stage.beside_button(&bob).is_some());
        stage.update(StageMsg::AlsoLarge(bob.clone()));
        assert_eq!(stage.shown_large(&cells, &[]), [alice.clone(), bob.clone()]);
        // One who left makes no gap, and is back when they are.
        assert_eq!(stage.shown_large(&cells[1..], &[]), std::slice::from_ref(&bob));

        stage.update(StageMsg::Focus(alice));
        assert_eq!(stage.shown_large(&cells, &[]), std::slice::from_ref(&bob));
        stage.update(StageMsg::AlsoLarge(bob.clone()));
        assert!(stage.shown_large(&cells, &[]).is_empty());

        stage.update(StageMsg::Focus(bob.clone()));
        stage.update(StageMsg::AlsoLarge(cat.clone()));
        stage.update(StageMsg::AlsoLarge(cat));
        assert_eq!(stage.shown_large(&cells, &[]), [bob]);
    }

    #[test]
    fn a_click_on_a_small_tile_shows_it_alone() {
        let cells = ["alice", "bob", "cat"].map(|name| Slot::Person(user(name)));
        let [alice, bob, cat] = cells.clone();
        let mut stage = Stage::default();
        stage.update(StageMsg::Focus(alice));
        stage.update(StageMsg::AlsoLarge(bob));
        stage.update(StageMsg::Focus(cat.clone()));
        assert_eq!(stage.shown_large(&cells, &[]), [cat]);
    }

    #[test]
    fn a_screen_on_the_stage_is_a_watch_party_unless_another_tile_is_picked() {
        let screen = Slot::Video(video("bob", VideoTrack::Screen));
        let camera = Slot::Video(video("alice", VideoTrack::Camera));
        let cells = [camera.clone(), screen.clone()];
        let mut stage = Stage::default();
        assert!(stage.watching(&cells));
        stage.update(StageMsg::Focus(camera));
        assert!(!stage.watching(&cells));
        stage.update(StageMsg::Focus(screen));
        assert!(stage.watching(&cells));
    }

    #[test]
    fn cameras_alone_are_no_watch_party() {
        let cells = [Slot::Video(video("alice", VideoTrack::Camera))];
        assert!(!Stage::default().watching(&cells));
        assert!(!Stage::default().watching(&[]));
    }

    #[test]
    fn a_pick_that_left_the_stage_is_not_shown() {
        let mut stage = Stage::default();
        stage.update(StageMsg::Focus(Slot::Person(user("alice"))));
        assert_eq!(stage.shown_focus(&[], &[]), None);
    }

    #[test]
    fn many_videos_follow_the_speaker_until_someone_else_speaks() {
        let names: Vec<String> = (0..SPEAKER_VIEW_FROM).map(|n| format!("p{n}")).collect();
        let cells: Vec<Slot> = names
            .iter()
            .map(|name| Slot::Video(video(name, VideoTrack::Camera)))
            .collect();
        let mut people: Vec<ParticipantRow> =
            names.iter().map(|name| person(name, false)).collect();
        let stage = Stage::default();
        assert_eq!(stage.shown_focus(&cells, &people), cells.first().cloned());

        set_speaking(&mut people, 4, true);
        assert_eq!(stage.shown_focus(&cells, &people), cells.get(4).cloned());
        set_speaking(&mut people, 4, false);
        assert_eq!(stage.shown_focus(&cells, &people), cells.get(4).cloned());
        set_speaking(&mut people, 6, true);
        assert_eq!(stage.shown_focus(&cells, &people), cells.get(6).cloned());
    }

    #[test]
    fn a_speakers_camera_wins_over_their_screen() {
        let screen = Slot::Video(video("alice", VideoTrack::Screen));
        let camera = Slot::Video(video("alice", VideoTrack::Camera));
        let cells = [screen, camera.clone()];
        let people = [person("alice", true)];
        assert_eq!(speaker_slot(&cells, &people, None), Some(camera));
    }

    #[test]
    fn the_slider_sets_the_volume_and_hears_the_person_again() {
        let alice = user("alice");
        let mut stage = Stage::default();
        stage.update(StageMsg::ToggleMute(alice.clone()));
        let moved = stage.update(StageMsg::SetVolume(alice.clone(), 40));
        assert_eq!(
            moved,
            Some(VolumeChange {
                user: alice.clone(),
                volume: Volume::new(40)
            })
        );
        assert_eq!(stage.level(&alice), (Volume::new(40), false));
    }

    #[test]
    fn mute_for_me_silences_and_unmute_restores_the_chosen_volume() {
        let alice = user("alice");
        let mut stage = Stage::default();
        stage.update(StageMsg::SetVolume(alice.clone(), 35));
        let muted = stage.update(StageMsg::ToggleMute(alice.clone()));
        assert_eq!(muted.map(|c| c.volume), Some(Volume::new(0)));
        let back = stage.update(StageMsg::ToggleMute(alice));
        assert_eq!(back.map(|c| c.volume), Some(Volume::new(35)));
    }

    #[test]
    fn a_new_call_starts_people_at_the_volumes_it_says() {
        let (alice, bob) = (user("alice"), user("bob"));
        let mut stage = Stage::default();
        let kept = [
            (alice.clone(), Volume::new(40)),
            (bob.clone(), Volume::new(0)),
        ];
        stage.show_volumes(&kept);
        assert_eq!(stage.level(&alice), (Volume::new(40), false));
        assert_eq!(stage.level(&bob), (Volume::new(100), true));

        stage.update(StageMsg::SetVolume(alice.clone(), 70));
        stage.show_volumes(&kept);
        assert_eq!(stage.level(&alice), (Volume::new(70), false));
    }

    #[test]
    fn a_reset_forgets_every_volume() {
        let alice = user("alice");
        let mut stage = Stage::default();
        stage.update(StageMsg::SetVolume(alice.clone(), 10));
        stage.reset();
        assert_eq!(stage.level(&alice), (Volume::new(100), false));
    }
}
