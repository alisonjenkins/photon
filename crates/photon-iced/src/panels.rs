//! Resizable and hideable panels, and the narrow layouts (spec 017 rows 20 and 21).
//!
//! The rules follow Bevy's (`ui/layout`, `ui/panel_sizes`) so the two GUIs behave the same:
//!
//! - Out of a call, a wide window puts the room list in a column left of the chat, at the
//!   width the user dragged it to. Narrower than [`STACK_BELOW`] the list goes above the chat.
//!   The button or Ctrl+Shift+B hides it, and with no room open it always shows.
//!   Narrower than [`PHONE_BELOW`] there is room for one of the two: the list until a room is
//!   picked, then the chat, over which the button opens the list again.
//! - In a call the stage goes between the room list and the chat, and the chat's width can be
//!   dragged too. The chat and then the room list give way to keep the stage at
//!   [`STAGE_MIN`]; when that is not enough the room list leaves its column and the button
//!   opens it over the chat instead, until a room is picked. Narrower than [`STACK_BELOW`]
//!   the stage goes above the chat and the list is always that drawer.
//!
//! The decisions are pure functions of the window size and the saved [`PanelPrefs`], so the
//! tests need no window. [`PanelsArea`] holds the state the shell feeds with resize, drag and
//! toggle events; nothing polls.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "f32 geometry has no overflow to guard"
)]

use std::fmt;
use std::sync::Arc;

use iced::Size;
use iced::window::Id;
use photon_text::tr;
use serde::{Deserialize, Serialize};

use crate::shell::Message;

/// The room list's width, spaces rail included, until the user drags it.
pub const ROOM_COLUMN: f32 = 318.0;
/// The narrowest the room list can be dragged.
pub const ROOMS_MIN: f32 = 220.0;
/// The widest the room list can be dragged.
pub const ROOMS_MAX: f32 = 560.0;
/// Out of a call the chat keeps at least this width beside the room list.
pub const CHAT_MIN: f32 = 360.0;
/// The narrowest chat with the composer's buttons beside its field, which then still holds a
/// line of some 30 letters.
const TOOLS_BESIDE: f32 = 500.0;
/// The narrowest chat with all of a message's quick actions beside the name, also where the
/// name has a warning after it.
const ACTIONS_BESIDE: f32 = 560.0;
/// The narrowest chat with the buttons of the side panel's pages on the line of the room's name,
/// which then still has room for some 25 letters.
const OPENERS_BESIDE: f32 = 800.0;
/// Narrower than this, the room list goes above the chat, or the stage above the chat in a
/// call.
pub const STACK_BELOW: f32 = 760.0;
/// Narrower than this, as on a phone held upright, the room list and the chat take turns.
pub const PHONE_BELOW: f32 = 500.0;
/// Lower than this, a window has no room for a logo over the sign-in form.
const LOW_BELOW: f32 = 600.0;
/// The window's edge left clear around the panels: the shell's padding.
pub const MARGIN: f32 = 16.0;
/// Both edges' margins together.
const MARGINS: f32 = 2.0 * MARGIN;
/// The gap between two panels. Where a panel can be resized, its gap is the handle.
pub const GAP: f32 = 10.0;
/// The chat's share of the width left beside the stage in a call, and its bounds, until the
/// user drags it.
const CALL_CHAT_SHARE: f32 = 0.3;
const CALL_CHAT_AUTO_MIN: f32 = 340.0;
const CALL_CHAT_AUTO_MAX: f32 = 520.0;
/// The narrowest and widest the chat beside a call can be dragged.
pub const CALL_CHAT_MIN: f32 = 300.0;
pub const CALL_CHAT_MAX: f32 = 760.0;
/// The stage keeps at least this width: the chat and then the room list give way first.
pub const STAGE_MIN: f32 = 640.0;
/// The window iced opens before it reports a size.
pub const DEFAULT_WINDOW: Size = Size::new(1024.0, 768.0);

/// What the user chose, kept between launches.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelPrefs {
    /// The room list's width in its column.
    pub rooms_width: f32,
    /// The chat's width beside a call; `None` until the user drags it.
    pub call_chat_width: Option<f32>,
    /// The user hid the room list.
    pub rooms_hidden: bool,
}

impl Default for PanelPrefs {
    fn default() -> Self {
        Self {
            rooms_width: ROOM_COLUMN,
            call_chat_width: None,
            rooms_hidden: false,
        }
    }
}

impl PanelPrefs {
    /// The prefs with every width inside its bounds, as read from a file someone may have
    /// edited.
    #[must_use]
    pub fn sanitised(self) -> Self {
        Self {
            rooms_width: if self.rooms_width.is_finite() {
                self.rooms_width.clamp(ROOMS_MIN, ROOMS_MAX)
            } else {
                ROOM_COLUMN
            },
            call_chat_width: self
                .call_chat_width
                .filter(|width| width.is_finite())
                .map(|width| width.clamp(CALL_CHAT_MIN, CALL_CHAT_MAX)),
            rooms_hidden: self.rooms_hidden,
        }
    }

    /// The prefs saved in `bytes`, or the defaults when they cannot be read.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        serde_json::from_slice::<Self>(bytes).map_or_else(
            |error| {
                tracing::warn!(%error, "panel sizes unreadable; using the defaults");
                Self::default()
            },
            Self::sanitised,
        )
    }

    /// The bytes to save.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }
}

/// What the layout needs from the user's choices and the moment: the saved prefs, whether
/// the drawer is open, whether a room is open and whether a call is held.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Situation {
    pub prefs: PanelPrefs,
    pub drawer: bool,
    pub room_open: bool,
    pub in_call: bool,
}

/// Where the room list goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rooms {
    /// A column left of the chat (or of the stage in a call), this wide.
    Column(f32),
    /// Above the chat, in a narrow window out of a call.
    Above,
    /// Hidden by the user; the chat takes its place.
    Hidden,
    /// No column fits: the list covers the chat until a room is picked.
    Drawer,
    /// No column fits and the drawer is closed.
    Away,
    /// All there is in a window with no place for a chat beside or under it, while no room is
    /// open.
    Alone,
    /// Folded to the spaces rail beside a watch party's stage, the drawer closed: rooms stay
    /// one click away while a screen fills the window.
    Rail,
}

/// Where a call's stage goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stage {
    /// Left of the chat, which is this wide.
    Beside { chat_width: f32 },
    /// Above the chat, in a narrow window.
    Above,
    /// Alone, filling the window: the chat folded away for a watch party.
    Alone,
}

/// Where everything goes in one window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub rooms: Rooms,
    /// The stage, while a call is held.
    pub stage: Option<Stage>,
    /// Whether the window holds a column for the room list, so the button hides it rather
    /// than opening the drawer.
    pub rooms_fit: bool,
}

impl Placed {
    /// Whether the open room's chat has a place, though the room drawer may cover it.
    #[must_use]
    pub const fn has_chat(&self) -> bool {
        !matches!(self.stage, Some(Stage::Alone)) && !matches!(self.rooms, Rooms::Alone)
    }

    /// Whether the room list has a place.
    #[must_use]
    pub const fn has_rooms(&self) -> bool {
        matches!(self.rooms, Rooms::Column(_) | Rooms::Above | Rooms::Drawer | Rooms::Alone)
    }

    /// Whether the handle right of the room list can be dragged.
    #[must_use]
    pub const fn rooms_handle(&self) -> bool {
        matches!(self.rooms, Rooms::Column(_))
    }

    /// The chat's width beside the stage, while its handle can be dragged.
    #[must_use]
    pub const fn chat_handle(&self) -> Option<f32> {
        match (self.stage, self.rooms) {
            (_, Rooms::Drawer) | (None | Some(Stage::Above | Stage::Alone), _) => None,
            (Some(Stage::Beside { chat_width }), _) => Some(chat_width),
        }
    }

    /// How wide the chat's column is in a window `window_width` wide; nothing while the chat is
    /// folded away.
    #[must_use]
    pub fn chat_column(&self, window_width: f32) -> f32 {
        let inner = window_width - MARGINS;
        match (self.stage, self.rooms) {
            (Some(Stage::Alone), _) => 0.0,
            (Some(Stage::Beside { chat_width }), _) => chat_width,
            (None, Rooms::Column(rooms)) => inner - rooms - GAP,
            (None | Some(Stage::Above), _) => inner,
        }
    }

    /// This placing with the chat folded away while `folded`, so a held call's stage fills
    /// the window, as Bevy's `chat_fold` has it. The room list folds to the spaces rail, or
    /// is the drawer while `drawer` is open, so another room's chat is never out of reach.
    #[must_use]
    pub const fn with_chat_folded(self, folded: bool, drawer: bool) -> Self {
        match (folded, self.stage) {
            (true, Some(_)) => Self {
                rooms: if drawer { Rooms::Drawer } else { Rooms::Rail },
                stage: Some(Stage::Alone),
                rooms_fit: false,
            },
            _ => self,
        }
    }
}

/// Where everything goes in a window of `size`.
#[must_use]
pub fn place(size: Size, situation: &Situation) -> Placed {
    let hidden = situation.prefs.rooms_hidden && situation.room_open;
    // With no room open the list always shows, or the window would be empty.
    let drawer = situation.drawer || !situation.room_open;
    if situation.in_call {
        return place_call(size, &situation.prefs, hidden, drawer);
    }
    if size.width < PHONE_BELOW {
        return Placed {
            rooms: match (situation.room_open, situation.drawer) {
                (false, _) => Rooms::Alone,
                (true, true) => Rooms::Drawer,
                (true, false) => Rooms::Away,
            },
            stage: None,
            rooms_fit: false,
        };
    }
    let rooms = if hidden {
        Rooms::Hidden
    } else if size.width < STACK_BELOW {
        Rooms::Above
    } else {
        let inner = size.width - MARGINS;
        let widest = (inner - GAP - CHAT_MIN).clamp(ROOMS_MIN, ROOMS_MAX);
        Rooms::Column(situation.prefs.rooms_width.clamp(ROOMS_MIN, widest).round())
    };
    Placed {
        rooms,
        stage: None,
        rooms_fit: true,
    }
}

/// [`place`] while a call is held: room list, stage, chat, as Bevy's
/// `call_island_rects_with` does it.
fn place_call(size: Size, prefs: &PanelPrefs, hidden: bool, drawer: bool) -> Placed {
    let away = if drawer { Rooms::Drawer } else { Rooms::Away };
    if size.width < STACK_BELOW {
        return Placed {
            rooms: away,
            stage: Some(Stage::Above),
            rooms_fit: false,
        };
    }
    let inner = size.width - MARGINS;
    let wanted_chat = |beside: f32| {
        prefs
            .call_chat_width
            .unwrap_or_else(|| {
                (beside * CALL_CHAT_SHARE).clamp(CALL_CHAT_AUTO_MIN, CALL_CHAT_AUTO_MAX)
            })
            .clamp(CALL_CHAT_MIN, CALL_CHAT_MAX)
    };
    let mut rooms_width = prefs.rooms_width.clamp(ROOMS_MIN, ROOMS_MAX);
    let mut chat_width = wanted_chat(inner - rooms_width - GAP);
    let mut over = 2.0f32.mul_add(GAP, rooms_width + chat_width + STAGE_MIN) - inner;
    let chat_gives = over.clamp(0.0, chat_width - CALL_CHAT_MIN);
    chat_width -= chat_gives;
    over -= chat_gives;
    let rooms_give = over.clamp(0.0, rooms_width - ROOMS_MIN);
    rooms_width -= rooms_give;
    over -= rooms_give;
    let rooms_fit = over <= 0.0;
    let docked = rooms_fit && !hidden;
    if !docked {
        // The stage keeps its least width while the chat can give; past that the stage gives.
        chat_width = wanted_chat(inner)
            .min(inner - GAP - STAGE_MIN)
            .max(CALL_CHAT_MIN);
    }
    let rooms = if docked {
        Rooms::Column(rooms_width.round())
    } else if rooms_fit {
        Rooms::Hidden
    } else {
        away
    };
    Placed {
        rooms,
        stage: Some(Stage::Beside {
            chat_width: chat_width.round(),
        }),
        rooms_fit,
    }
}

/// Which handle is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Divider {
    /// Right of the room list: sets its width.
    Rooms,
    /// Left of the call's chat: sets its width.
    Chat,
}

/// The prefs after `divider` was dragged to `cursor_x` in a window `window_width` wide: the
/// handle's middle follows the pointer.
#[must_use]
pub fn dragged(
    prefs: PanelPrefs,
    divider: Divider,
    cursor_x: f32,
    window_width: f32,
) -> PanelPrefs {
    let half_gap = GAP / 2.0;
    match divider {
        Divider::Rooms => PanelPrefs {
            rooms_width: (cursor_x - MARGIN - half_gap)
                .clamp(ROOMS_MIN, ROOMS_MAX)
                .round(),
            ..prefs
        },
        Divider::Chat => PanelPrefs {
            call_chat_width: Some(
                (window_width - MARGIN - cursor_x - half_gap)
                    .clamp(CALL_CHAT_MIN, CALL_CHAT_MAX)
                    .round(),
            ),
            ..prefs
        },
    }
}

/// The button that hides or shows the room list, or opens and closes the drawer.
#[must_use]
pub fn toggle_label(rooms: Rooms) -> &'static str {
    match rooms {
        Rooms::Column(_) | Rooms::Above => tr!("Hide rooms"),
        Rooms::Hidden => tr!("Show rooms"),
        Rooms::Away | Rooms::Rail => tr!("Open rooms"),
        Rooms::Drawer | Rooms::Alone => tr!("Close rooms"),
    }
}

/// Something on the panels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PanelMsg {
    /// The window changed size.
    Resized(Size),
    /// The button or Ctrl+Shift+B: hide or show the list, or open or close the drawer.
    ToggleRooms,
    /// Escape closes the drawer.
    CloseDrawer,
    /// The pointer went down on a handle.
    Grab(Divider),
    /// The pointer moved, to this x in the window, while a handle is held.
    Moved(f32),
    /// The mouse button went up.
    Released,
    /// A room was picked: the drawer closes and a room is open behind it.
    RoomPicked,
}

/// A window's new size, when it is the `main` one: the panels lie in no other, so a screen in
/// a window of its own is free to be small.
#[must_use]
pub fn resized((main, (window, size)): (Option<Id>, (Id, Size))) -> Option<Message> {
    (main == Some(window)).then_some(Message::Panels(PanelMsg::Resized(size)))
}

/// While a handle is held: where the pointer is, and when the button goes up.
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn drag_event(
    event: iced::Event,
    _: iced::event::Status,
    _: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            Some(Message::Panels(PanelMsg::Moved(position.x)))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            Some(Message::Panels(PanelMsg::Released))
        }
        _ => None,
    }
}

/// Called with the prefs each time they change for good.
#[derive(Clone)]
pub struct PrefsSaver(Arc<dyn Fn(&PanelPrefs) + Send + Sync>);

impl PrefsSaver {
    #[must_use]
    pub fn new(save: impl Fn(&PanelPrefs) + Send + Sync + 'static) -> Self {
        Self(Arc::new(save))
    }
}

impl fmt::Debug for PrefsSaver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PrefsSaver")
    }
}

/// The panels' state: the window size, the saved choices, the drawer and the drag.
#[derive(Debug)]
pub struct PanelsArea {
    size: Size,
    prefs: PanelPrefs,
    drawer: bool,
    room_open: bool,
    drag: Option<Divider>,
    saver: Option<PrefsSaver>,
}

impl Default for PanelsArea {
    fn default() -> Self {
        Self {
            size: DEFAULT_WINDOW,
            prefs: PanelPrefs::default(),
            drawer: false,
            room_open: false,
            drag: None,
            saver: None,
        }
    }
}

impl PanelsArea {
    /// Start from the saved `prefs`, and call `saver` when they change.
    pub fn with_prefs(&mut self, prefs: PanelPrefs, saver: Option<PrefsSaver>) {
        self.prefs = prefs.sanitised();
        self.saver = saver;
    }

    /// The saved choices.
    #[must_use]
    pub const fn prefs(&self) -> &PanelPrefs {
        &self.prefs
    }

    const fn situation(&self, in_call: bool) -> Situation {
        Situation {
            prefs: self.prefs,
            drawer: self.drawer,
            room_open: self.room_open,
            in_call,
        }
    }

    /// Where everything goes now, with or without a call held.
    #[must_use]
    pub fn place(&self, in_call: bool) -> Placed {
        place(self.size, &self.situation(in_call))
    }

    /// Where everything goes now, with the chat folded away for a watch party while `folded`.
    #[must_use]
    pub fn place_folded(&self, in_call: bool, folded: bool) -> Placed {
        self.place(in_call).with_chat_folded(folded, self.drawer)
    }

    /// Whether the window is too low for more than what it is for.
    #[must_use]
    pub fn is_low(&self) -> bool {
        self.size.height < LOW_BELOW
    }

    /// Whether the window is a phone's, where one thing at a time fits.
    #[must_use]
    pub fn is_phone(&self) -> bool {
        self.size.width < PHONE_BELOW
    }

    /// Whether the side panel fits beside the chat as `placed`, rather than covering it.
    #[must_use]
    pub fn side_fits(&self, placed: &Placed) -> bool {
        crate::side::fits(placed.chat_column(self.size.width))
    }

    /// Whether the composer's buttons fit beside its field as `placed`, with the side panel open
    /// or not, rather than going under it.
    #[must_use]
    pub fn tools_fit(&self, placed: &Placed, side_open: bool) -> bool {
        self.chat_beside(placed, side_open) >= TOOLS_BESIDE
    }

    /// Whether the buttons of the side panel's pages fit beside the room's name as `placed`,
    /// rather than on a line of their own. The room drawer covers that line.
    #[must_use]
    pub fn openers_fit(&self, placed: &Placed) -> bool {
        !matches!(placed.rooms, Rooms::Drawer)
            && placed.chat_column(self.size.width) >= OPENERS_BESIDE
    }

    /// Whether a message's name and all its quick actions fit on one line as `placed`, with the
    /// side panel open or not.
    #[must_use]
    pub fn actions_fit(&self, placed: &Placed, side_open: bool) -> bool {
        self.chat_beside(placed, side_open) >= ACTIONS_BESIDE
    }

    /// How wide the chat is as `placed`, less the side panel where that is beside it.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "f32 geometry has no overflow to guard"
    )]
    fn chat_beside(&self, placed: &Placed, side_open: bool) -> f32 {
        let chat = placed.chat_column(self.size.width);
        if side_open && self.side_fits(placed) {
            chat - crate::side::WIDTH - GAP
        } else {
            chat
        }
    }

    /// Whether the user opened the drawer, so Escape has something to close.
    #[must_use]
    pub const fn drawer_open(&self) -> bool {
        self.drawer
    }

    /// Whether a handle is held, so the shell listens to the pointer.
    #[must_use]
    pub const fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The window holds `room` times as much as before, at the same size on screen.
    pub fn rescaled(&mut self, room: f32) {
        self.size = self.size * room;
    }

    /// Apply one message; `in_call` says whether a call is held.
    pub fn update(&mut self, message: PanelMsg, in_call: bool) {
        self.update_folded(message, in_call, false);
    }

    /// Apply one message, as [`Self::update`], while the chat is `folded` for a watch party.
    pub fn update_folded(&mut self, message: PanelMsg, in_call: bool, folded: bool) {
        match message {
            PanelMsg::Resized(size) => self.size = size,
            PanelMsg::ToggleRooms => self.toggle(in_call, folded),
            PanelMsg::CloseDrawer => self.drawer = false,
            PanelMsg::Grab(divider) => self.drag = Some(divider),
            PanelMsg::Moved(x) => {
                if let Some(divider) = self.drag {
                    self.prefs = dragged(self.prefs, divider, x, self.size.width);
                }
            }
            PanelMsg::Released => {
                if self.drag.take().is_some() {
                    self.save();
                }
            }
            PanelMsg::RoomPicked => {
                self.drawer = false;
                self.room_open = true;
            }
        }
    }

    fn toggle(&mut self, in_call: bool, folded: bool) {
        if self.place_folded(in_call, folded).rooms_fit {
            self.prefs.rooms_hidden = !self.prefs.rooms_hidden;
            self.drawer = false;
            self.save();
        } else {
            self.drawer = !self.drawer;
        }
        tracing::debug!(
            hidden = self.prefs.rooms_hidden,
            drawer = self.drawer,
            "room list toggled"
        );
    }

    fn save(&self) {
        if let Some(saver) = &self.saver {
            (saver.0)(&self.prefs);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    const WIDE: Size = Size::new(1920.0, 1080.0);
    const NARROW: Size = Size::new(700.0, 1000.0);

    fn situation(prefs: PanelPrefs, in_call: bool) -> Situation {
        Situation {
            prefs,
            drawer: false,
            room_open: true,
            in_call,
        }
    }

    #[test]
    fn a_phone_shows_the_list_or_the_chat() {
        let phone = Size::new(390.0, 780.0);
        let rooms = |room_open, drawer| {
            let now = Situation {
                drawer,
                room_open,
                ..situation(PanelPrefs::default(), false)
            };
            let placed = place(phone, &now);
            assert!(!placed.rooms_fit, "the button opens the drawer");
            placed.rooms
        };
        assert_eq!(rooms(false, false), Rooms::Alone);
        assert_eq!(rooms(true, false), Rooms::Away);
        assert_eq!(rooms(true, true), Rooms::Drawer);
    }

    #[test]
    fn a_list_hidden_in_a_wide_window_is_not_lost_on_a_phone() {
        let hidden = PanelPrefs {
            rooms_hidden: true,
            ..PanelPrefs::default()
        };
        let placed = place(Size::new(390.0, 780.0), &situation(hidden, false));
        assert_eq!(placed.rooms, Rooms::Away, "the drawer still opens");
    }

    #[test]
    fn only_the_main_windows_size_moves_the_panels() {
        let (main, other) = (Id::unique(), Id::unique());
        let of_main = resized((Some(main), (main, WIDE)));
        assert!(matches!(of_main, Some(Message::Panels(PanelMsg::Resized(WIDE)))));
        assert!(resized((Some(main), (other, NARROW))).is_none());
        assert!(resized((None, (other, NARROW))).is_none());
    }

    #[test]
    fn the_chat_column_is_what_the_rooms_and_the_stage_leave() {
        let placed = |rooms, stage| Placed {
            rooms,
            stage,
            rooms_fit: true,
        };
        let beside = Some(Stage::Beside { chat_width: 400.0 });
        for (at, want) in [
            (placed(Rooms::Column(300.0), None), 658.0),
            (placed(Rooms::Hidden, None), 968.0),
            (placed(Rooms::Above, None), 968.0),
            (placed(Rooms::Column(300.0), beside), 400.0),
            (placed(Rooms::Away, Some(Stage::Above)), 968.0),
            (placed(Rooms::Rail, Some(Stage::Alone)), 0.0),
        ] {
            let got = at.chat_column(1000.0);
            assert!((got - want).abs() < 0.01, "{at:?}: {got}, not {want}");
        }
    }

    #[test]
    fn the_side_panel_fits_once_the_chat_keeps_its_least_width() {
        let least = 2.0f32.mul_add(
            crate::look::space::CARD_PADDING,
            CHAT_MIN + GAP + crate::side::WIDTH,
        );
        assert!(crate::side::fits(least));
        assert!(!crate::side::fits(least - 1.0));
    }

    #[test]
    fn the_openers_join_the_rooms_name_in_a_wide_chat_only() {
        let mut panels = PanelsArea::default();
        for (width, beside) in [(1920.0, true), (1024.0, false), (420.0, false)] {
            panels.update(PanelMsg::Resized(Size::new(width, 768.0)), false);
            assert_eq!(panels.openers_fit(&panels.place(false)), beside, "{width}");
        }
    }

    #[test]
    fn a_side_panel_in_a_small_window_moves_the_composers_buttons_under_the_field() {
        let mut panels = PanelsArea::default();
        for (width, without_side, with_side) in
            [(1920.0, true, true), (1024.0, true, false), (420.0, false, false)]
        {
            panels.update(PanelMsg::Resized(Size::new(width, 768.0)), false);
            let placed = panels.place(false);
            assert_eq!(panels.tools_fit(&placed, false), without_side, "{width}");
            assert_eq!(panels.tools_fit(&placed, true), with_side, "{width}");
        }
    }

    #[test]
    fn a_wide_window_gives_the_list_a_column_of_the_saved_width() {
        let prefs = PanelPrefs {
            rooms_width: 400.0,
            ..PanelPrefs::default()
        };
        let placed = place(WIDE, &situation(prefs, false));
        assert_eq!(placed.rooms, Rooms::Column(400.0));
        assert!(placed.rooms_fit && placed.rooms_handle());
        assert_eq!(placed.stage, None);
        assert_eq!(placed.chat_handle(), None);
    }

    #[test]
    fn the_column_gives_way_to_the_chat_in_a_small_window() {
        let prefs = PanelPrefs {
            rooms_width: ROOMS_MAX,
            ..PanelPrefs::default()
        };
        let placed = place(Size::new(900.0, 600.0), &situation(prefs, false));
        assert_eq!(
            placed.rooms,
            Rooms::Column(900.0 - MARGINS - GAP - CHAT_MIN)
        );
    }

    #[test]
    fn hiding_the_list_takes_its_column_only_with_a_room_open() {
        let prefs = PanelPrefs {
            rooms_hidden: true,
            ..PanelPrefs::default()
        };
        assert_eq!(place(WIDE, &situation(prefs, false)).rooms, Rooms::Hidden);
        let none_open = Situation {
            room_open: false,
            ..situation(prefs, false)
        };
        assert!(matches!(place(WIDE, &none_open).rooms, Rooms::Column(_)));
    }

    #[test]
    fn a_narrow_window_puts_the_list_above_the_chat_out_of_a_call() {
        let placed = place(NARROW, &situation(PanelPrefs::default(), false));
        assert_eq!(placed.rooms, Rooms::Above);
        assert!(placed.rooms_fit, "the button hides it there");
        assert!(!placed.rooms_handle());
        assert_eq!(
            place(
                Size::new(760.0, 600.0),
                &situation(PanelPrefs::default(), false)
            )
            .rooms,
            Rooms::Column(ROOM_COLUMN)
        );
        assert_eq!(
            place(
                Size::new(759.0, 600.0),
                &situation(PanelPrefs::default(), false)
            )
            .rooms,
            Rooms::Above
        );
    }

    #[test]
    fn a_wide_call_puts_the_stage_between_the_list_and_the_chat() {
        let placed = place(WIDE, &situation(PanelPrefs::default(), true));
        assert_eq!(placed.rooms, Rooms::Column(ROOM_COLUMN));
        // The chat's share of what is left beside the room list, within its bounds.
        let beside = WIDE.width - MARGINS - ROOM_COLUMN - GAP;
        assert_eq!(
            placed.stage,
            Some(Stage::Beside {
                chat_width: (beside * CALL_CHAT_SHARE).round()
            })
        );
        assert_eq!(
            placed.chat_handle(),
            Some((beside * CALL_CHAT_SHARE).round())
        );
        assert!(placed.rooms_fit);
    }

    #[test]
    fn a_dragged_call_chat_keeps_its_width() {
        let prefs = PanelPrefs {
            call_chat_width: Some(600.0),
            ..PanelPrefs::default()
        };
        let placed = place(WIDE, &situation(prefs, true));
        assert_eq!(placed.chat_handle(), Some(600.0));
    }

    #[test]
    fn the_chat_then_the_list_give_way_to_keep_the_stage() {
        // Room for the stage only once the chat and then the room list shrink to their least.
        let width = 2.0f32.mul_add(
            MARGIN,
            2.0f32.mul_add(GAP, ROOMS_MIN + CALL_CHAT_MIN + STAGE_MIN),
        );
        let placed = place(
            Size::new(width, 900.0),
            &situation(PanelPrefs::default(), true),
        );
        assert_eq!(placed.rooms, Rooms::Column(ROOMS_MIN));
        assert_eq!(placed.chat_handle(), Some(CALL_CHAT_MIN));
        // One pixel less and the list leaves its column for the drawer.
        let placed = place(
            Size::new(width - 1.0, 900.0),
            &situation(PanelPrefs::default(), true),
        );
        assert_eq!(placed.rooms, Rooms::Away);
        assert!(!placed.rooms_fit);
        // The stage keeps its least width, so the chat takes its share of the whole width.
        let inner = width - 1.0 - MARGINS;
        assert_eq!(
            placed.chat_handle(),
            Some((inner * CALL_CHAT_SHARE).round())
        );
    }

    #[test]
    fn a_call_with_the_list_hidden_widens_the_chat_up_to_its_bounds() {
        let prefs = PanelPrefs {
            rooms_hidden: true,
            ..PanelPrefs::default()
        };
        let placed = place(WIDE, &situation(prefs, true));
        assert_eq!(placed.rooms, Rooms::Hidden);
        assert!(placed.rooms_fit);
        assert_eq!(placed.chat_handle(), Some(CALL_CHAT_AUTO_MAX));
    }

    #[test]
    fn a_call_stacks_below_the_same_width_as_the_chat_does() {
        let call = situation(PanelPrefs::default(), true);
        assert!(matches!(
            place(Size::new(STACK_BELOW, 600.0), &call).stage,
            Some(Stage::Beside { .. })
        ));
        assert_eq!(
            place(Size::new(STACK_BELOW - 1.0, 600.0), &call).stage,
            Some(Stage::Above)
        );
    }

    #[test]
    fn a_wide_dragged_chat_gives_way_to_keep_the_stage_with_the_list_hidden() {
        let prefs = PanelPrefs {
            call_chat_width: Some(CALL_CHAT_MAX),
            rooms_hidden: true,
            ..PanelPrefs::default()
        };
        let placed = place(Size::new(1300.0, 800.0), &situation(prefs, true));
        assert_eq!(placed.rooms, Rooms::Hidden);
        assert_eq!(
            placed.chat_handle(),
            Some(1300.0 - MARGINS - GAP - STAGE_MIN)
        );
    }

    #[test]
    fn a_narrow_call_stacks_the_stage_and_keeps_the_list_in_a_drawer() {
        let closed = place(NARROW, &situation(PanelPrefs::default(), true));
        assert_eq!(closed.rooms, Rooms::Away);
        assert_eq!(closed.stage, Some(Stage::Above));
        assert!(!closed.rooms_fit);
        assert_eq!(closed.chat_handle(), None);
        let open = Situation {
            drawer: true,
            ..situation(PanelPrefs::default(), true)
        };
        assert_eq!(place(NARROW, &open).rooms, Rooms::Drawer);
        let none_open = Situation {
            room_open: false,
            ..situation(PanelPrefs::default(), true)
        };
        assert_eq!(place(NARROW, &none_open).rooms, Rooms::Drawer);
    }

    #[test]
    fn the_drawer_covers_the_chat_so_its_handle_goes() {
        let width = 2.0f32.mul_add(
            MARGIN,
            2.0f32.mul_add(GAP, ROOMS_MIN + CALL_CHAT_MIN + STAGE_MIN),
        ) - 1.0;
        let open = Situation {
            drawer: true,
            ..situation(PanelPrefs::default(), true)
        };
        let placed = place(Size::new(width, 900.0), &open);
        assert_eq!(placed.rooms, Rooms::Drawer);
        assert_eq!(placed.chat_handle(), None);
        assert!(!placed.rooms_handle());
    }

    #[test]
    fn dragging_puts_the_handle_under_the_pointer_and_stays_in_bounds() {
        let prefs = PanelPrefs::default();
        let rooms = |x| dragged(prefs, Divider::Rooms, x, 1920.0).rooms_width;
        assert!((rooms(MARGIN + GAP / 2.0 + 400.0) - 400.0).abs() < f32::EPSILON);
        assert!((rooms(0.0) - ROOMS_MIN).abs() < f32::EPSILON);
        assert!((rooms(4000.0) - ROOMS_MAX).abs() < f32::EPSILON);
        let chat = |x| dragged(prefs, Divider::Chat, x, 1920.0).call_chat_width;
        assert_eq!(chat(1920.0 - MARGIN - GAP / 2.0 - 500.0), Some(500.0));
        assert_eq!(chat(1900.0), Some(CALL_CHAT_MIN));
        assert_eq!(chat(0.0), Some(CALL_CHAT_MAX));
        let moved = dragged(prefs, Divider::Chat, 1000.0, 1920.0);
        assert!((moved.rooms_width - prefs.rooms_width).abs() < f32::EPSILON);
    }

    #[test]
    fn the_label_says_what_the_button_does() {
        assert_eq!(toggle_label(Rooms::Column(300.0)), "Hide rooms");
        assert_eq!(toggle_label(Rooms::Above), "Hide rooms");
        assert_eq!(toggle_label(Rooms::Hidden), "Show rooms");
        assert_eq!(toggle_label(Rooms::Away), "Open rooms");
        assert_eq!(toggle_label(Rooms::Drawer), "Close rooms");
    }

    #[test]
    fn saved_prefs_round_trip_and_bad_ones_fall_back() {
        let prefs = PanelPrefs {
            rooms_width: 400.0,
            call_chat_width: Some(450.0),
            rooms_hidden: true,
        };
        assert_eq!(PanelPrefs::parse(&prefs.to_bytes()), prefs);
        assert_eq!(PanelPrefs::parse(b"not json"), PanelPrefs::default());
        assert_eq!(PanelPrefs::parse(b"{}"), PanelPrefs::default());
        let wild = PanelPrefs::parse(br#"{"rooms_width": 99999, "call_chat_width": 1}"#);
        assert!((wild.rooms_width - ROOMS_MAX).abs() < f32::EPSILON);
        assert_eq!(wild.call_chat_width, Some(CALL_CHAT_MIN));
        let low = PanelPrefs {
            rooms_width: 1.0,
            call_chat_width: Some(f32::NAN),
            rooms_hidden: false,
        }
        .sanitised();
        assert!((low.rooms_width - ROOMS_MIN).abs() < f32::EPSILON);
        assert_eq!(low.call_chat_width, None);
        let infinite = PanelPrefs {
            rooms_width: f32::INFINITY,
            ..PanelPrefs::default()
        };
        assert!((infinite.sanitised().rooms_width - ROOM_COLUMN).abs() < f32::EPSILON);
    }

    fn drag(event: iced::Event) -> Option<Message> {
        drag_event(
            event,
            iced::event::Status::Ignored,
            iced::window::Id::unique(),
        )
    }

    #[test]
    fn a_held_handle_follows_the_pointer_until_the_left_button_goes_up() {
        use iced::mouse::{Button, Event};
        assert!(matches!(
            drag(iced::Event::Mouse(Event::CursorMoved {
                position: iced::Point::new(412.0, 30.0)
            })),
            Some(Message::Panels(PanelMsg::Moved(x))) if (x - 412.0).abs() < f32::EPSILON
        ));
        assert!(matches!(
            drag(iced::Event::Mouse(Event::ButtonReleased(Button::Left))),
            Some(Message::Panels(PanelMsg::Released))
        ));
        assert!(drag(iced::Event::Mouse(Event::ButtonReleased(Button::Right))).is_none());
        assert!(drag(iced::Event::Mouse(Event::ButtonPressed(Button::Left))).is_none());
    }

    #[test]
    fn the_saver_names_itself_in_debug_output() {
        assert_eq!(format!("{:?}", PrefsSaver::new(|_| {})), "PrefsSaver");
    }

    fn area() -> (PanelsArea, Arc<Mutex<Vec<PanelPrefs>>>) {
        let saved = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&saved);
        let mut area = PanelsArea::default();
        area.with_prefs(
            PanelPrefs::default(),
            Some(PrefsSaver::new(move |prefs| {
                sink.lock().map(|mut all| all.push(*prefs)).ok();
            })),
        );
        area.update(PanelMsg::Resized(WIDE), false);
        area.update(PanelMsg::RoomPicked, false);
        (area, saved)
    }

    fn saves(saved: &Mutex<Vec<PanelPrefs>>) -> usize {
        saved.lock().map_or(usize::MAX, |all| all.len())
    }

    #[test]
    fn the_toggle_hides_and_shows_the_column_and_saves_it() {
        let (mut area, saved) = area();
        area.update(PanelMsg::ToggleRooms, false);
        assert_eq!(area.place(false).rooms, Rooms::Hidden);
        area.update(PanelMsg::ToggleRooms, false);
        assert!(matches!(area.place(false).rooms, Rooms::Column(_)));
        assert_eq!(saves(&saved), 2);
    }

    #[test]
    fn the_toggle_opens_the_drawer_where_there_is_no_column_and_a_pick_closes_it() {
        let (mut area, saved) = area();
        area.update(PanelMsg::Resized(NARROW), true);
        area.update(PanelMsg::ToggleRooms, true);
        assert!(area.drawer_open());
        assert_eq!(area.place(true).rooms, Rooms::Drawer);
        area.update(PanelMsg::RoomPicked, true);
        assert_eq!(area.place(true).rooms, Rooms::Away);
        area.update(PanelMsg::ToggleRooms, true);
        area.update(PanelMsg::CloseDrawer, true);
        assert!(!area.drawer_open());
        area.update(PanelMsg::ToggleRooms, true);
        area.update(PanelMsg::ToggleRooms, true);
        assert!(!area.drawer_open(), "the button closes it too");
        assert!(
            !area.prefs().rooms_hidden,
            "the drawer is not the saved choice"
        );
        assert_eq!(saves(&saved), 0);
    }

    #[test]
    fn a_drag_resizes_live_and_saves_once_when_it_ends() {
        let (mut area, saved) = area();
        area.update(PanelMsg::Moved(500.0), false);
        assert_eq!(
            area.place(false).rooms,
            Rooms::Column(ROOM_COLUMN),
            "nothing held"
        );
        area.update(PanelMsg::Grab(Divider::Rooms), false);
        assert!(area.dragging());
        area.update(PanelMsg::Moved(MARGIN + GAP / 2.0 + 418.0), false);
        assert_eq!(area.place(false).rooms, Rooms::Column(418.0));
        assert_eq!(saves(&saved), 0);
        area.update(PanelMsg::Released, false);
        assert!(!area.dragging());
        assert_eq!(saves(&saved), 1);
        area.update(PanelMsg::Released, false);
        assert_eq!(saves(&saved), 1);
    }

    #[test]
    fn dragging_the_call_chat_uses_the_window_width() {
        let (mut area, _) = area();
        area.update(PanelMsg::Grab(Divider::Chat), true);
        area.update(
            PanelMsg::Moved(WIDE.width - MARGIN - GAP / 2.0 - 450.0),
            true,
        );
        area.update(PanelMsg::Released, true);
        assert_eq!(area.prefs().call_chat_width, Some(450.0));
        assert_eq!(area.place(true).chat_handle(), Some(450.0));
    }

    #[test]
    fn a_folded_chat_leaves_the_stage_alone_in_a_call_only() {
        let area = PanelsArea::default();
        let folded = area.place_folded(true, true);
        assert_eq!(folded.stage, Some(Stage::Alone));
        assert_eq!(folded.rooms, Rooms::Rail);
        assert_eq!(folded.chat_handle(), None);
        assert_eq!(area.place_folded(true, false), area.place(true));
        assert_eq!(area.place_folded(false, true), area.place(false));
    }

    #[test]
    fn a_watch_party_keeps_the_rail_and_the_button_opens_the_drawer_until_a_pick() {
        let (mut area, saved) = area();
        area.update(PanelMsg::Resized(WIDE), true);
        assert!(matches!(area.place(true).rooms, Rooms::Column(_)));
        assert_eq!(toggle_label(area.place_folded(true, true).rooms), "Open rooms");
        area.update_folded(PanelMsg::ToggleRooms, true, true);
        assert_eq!(area.place_folded(true, true).rooms, Rooms::Drawer);
        assert_eq!(saves(&saved), 0, "opening the drawer is not a saved choice");
        assert!(!area.prefs().rooms_hidden);
        area.update_folded(PanelMsg::RoomPicked, true, true);
        assert_eq!(area.place_folded(true, true).rooms, Rooms::Rail);
        area.update_folded(PanelMsg::ToggleRooms, true, true);
        area.update_folded(PanelMsg::CloseDrawer, true, true);
        assert_eq!(area.place_folded(true, true).rooms, Rooms::Rail);
    }
}
