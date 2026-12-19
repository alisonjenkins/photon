//! Resizing the room list, hiding it, and the narrow and portrait layouts where it becomes a
//! drawer over the timeline (spec 017 rows 20 and 21).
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
use serde::{Deserialize, Serialize};

use crate::shell::Message;

/// The room list's width beside the timeline until the user drags it.
pub const ROOM_COLUMN: f32 = 318.0;
/// The narrowest the room list can be dragged.
pub const ROOMS_MIN: f32 = 220.0;
/// The widest the room list can be dragged.
pub const ROOMS_MAX: f32 = 560.0;
/// The timeline keeps at least this width beside the room list.
pub const CHAT_MIN: f32 = 360.0;
/// Narrower than this, or taller than wide, the room list is a drawer.
pub const NARROW_BELOW: f32 = 760.0;
/// The window's padding and the gaps between the rail, room list and timeline.
const CHROME: f32 = 64.0;
/// The window iced opens before it reports a size.
pub const DEFAULT_WINDOW: Size = Size::new(1024.0, 768.0);
/// How far the drawer stops short of the window's far edge, so there is something to click to
/// close it.
const DRAWER_SLACK: f32 = 48.0;

/// What the user chose, kept between launches.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelPrefs {
    /// The room list's width in its column.
    pub rooms_width: f32,
    /// The user hid the room list.
    pub rooms_hidden: bool,
}

impl Default for PanelPrefs {
    fn default() -> Self {
        Self {
            rooms_width: ROOM_COLUMN,
            rooms_hidden: false,
        }
    }
}

impl PanelPrefs {
    /// The prefs with the width inside its bounds, as read from a file someone may have edited.
    #[must_use]
    pub fn sanitised(self) -> Self {
        Self {
            rooms_width: if self.rooms_width.is_finite() {
                self.rooms_width.clamp(ROOMS_MIN, ROOMS_MAX)
            } else {
                ROOM_COLUMN
            },
            ..self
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

/// Where the room list goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RoomsPlace {
    /// A column left of the timeline, this wide.
    Column(f32),
    /// Hidden, the timeline taking its column.
    Hidden,
    /// No column fits: the list covers the timeline this wide while `open`.
    Drawer { open: bool, width: f32 },
}

/// Whether the window is too narrow, or portrait, for a room list column.
#[must_use]
pub fn is_compact(size: Size) -> bool {
    size.width < NARROW_BELOW || size.height > size.width
}

/// Where the room list goes in a window of `size`. With no room open the list always shows,
/// or the window would be empty.
#[must_use]
pub fn place_rooms(
    size: Size,
    prefs: &PanelPrefs,
    drawer_open: bool,
    room_open: bool,
) -> RoomsPlace {
    if is_compact(size) {
        let widest = (size.width - DRAWER_SLACK).max(ROOMS_MIN.min(size.width));
        return RoomsPlace::Drawer {
            open: drawer_open || !room_open,
            width: prefs.rooms_width.clamp(ROOMS_MIN, ROOMS_MAX).min(widest),
        };
    }
    if prefs.rooms_hidden && room_open {
        return RoomsPlace::Hidden;
    }
    let widest = (size.width - CHROME - CHAT_MIN).clamp(ROOMS_MIN, ROOMS_MAX);
    RoomsPlace::Column(prefs.rooms_width.clamp(ROOMS_MIN, widest).round())
}

/// The prefs after the handle moved from `anchor_x` to `cursor_x` while the list was
/// `start_width` wide. Relative, so it holds wherever the rail leaves the list's edge.
#[must_use]
pub fn dragged(prefs: PanelPrefs, start_width: f32, anchor_x: f32, cursor_x: f32) -> PanelPrefs {
    PanelPrefs {
        rooms_width: (start_width + cursor_x - anchor_x)
            .clamp(ROOMS_MIN, ROOMS_MAX)
            .round(),
        ..prefs
    }
}

/// The button that hides or shows the room list, or opens and closes the drawer.
#[must_use]
pub const fn toggle_label(place: RoomsPlace) -> &'static str {
    match place {
        RoomsPlace::Column(_) => "Hide rooms",
        RoomsPlace::Hidden => "Show rooms",
        RoomsPlace::Drawer { open: false, .. } => "Rooms",
        RoomsPlace::Drawer { open: true, .. } => "Close rooms",
    }
}

/// Something on the panels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PanelMsg {
    /// The window changed size.
    Resized(Size),
    /// The header button or Ctrl+Shift+B: hide or show the list, or open or close the drawer.
    ToggleRooms,
    /// Escape, or a click beside the drawer.
    CloseDrawer,
    /// The pointer went down on the handle right of the room list.
    Grab,
    /// The pointer moved, to this x in the window, while the handle is held.
    Moved(f32),
    /// The mouse button went up.
    Released,
    /// A room was picked: the drawer closes and the room list has a room open behind it.
    RoomPicked,
}

/// Ctrl+Shift+B hides or shows the room list.
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn toggle_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key};
    match event {
        Event::KeyPressed {
            key: Key::Character(c),
            modifiers,
            ..
        } if c.eq_ignore_ascii_case("b") && modifiers.command() && modifiers.shift() => {
            Some(Message::Panels(PanelMsg::ToggleRooms))
        }
        _ => None,
    }
}

/// While the handle is held: where the pointer is, and when the button goes up.
#[must_use]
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

#[derive(Debug, Clone, Copy)]
enum Drag {
    /// Grabbed, waiting for the first pointer position to anchor on.
    Pending {
        start_width: f32,
    },
    Held {
        start_width: f32,
        anchor_x: f32,
    },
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

/// The panels' state: the window size, the saved choices, and the drawer and the drag.
#[derive(Debug)]
pub struct PanelsArea {
    size: Size,
    prefs: PanelPrefs,
    drawer: bool,
    room_open: bool,
    drag: Option<Drag>,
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

    /// Where the room list goes now.
    #[must_use]
    pub fn place(&self) -> RoomsPlace {
        place_rooms(self.size, &self.prefs, self.drawer, self.room_open)
    }

    /// Whether the room list is open over the timeline.
    #[must_use]
    pub fn drawer_open(&self) -> bool {
        matches!(self.place(), RoomsPlace::Drawer { open: true, .. }) && self.drawer
    }

    /// Whether the handle is held, so the shell listens to the pointer.
    #[must_use]
    pub const fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Apply one message.
    pub fn update(&mut self, message: PanelMsg) {
        match message {
            PanelMsg::Resized(size) => self.size = size,
            PanelMsg::ToggleRooms => self.toggle(),
            PanelMsg::CloseDrawer => self.drawer = false,
            PanelMsg::Grab => {
                self.drag = Some(Drag::Pending {
                    start_width: self.prefs.rooms_width,
                });
            }
            PanelMsg::Moved(x) => self.drag_to(x),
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

    fn toggle(&mut self) {
        if is_compact(self.size) {
            self.drawer = !self.drawer;
        } else {
            self.prefs.rooms_hidden = !self.prefs.rooms_hidden;
            self.drawer = false;
            self.save();
        }
    }

    fn drag_to(&mut self, x: f32) {
        match self.drag {
            Some(Drag::Pending { start_width }) => {
                self.drag = Some(Drag::Held {
                    start_width,
                    anchor_x: x,
                });
            }
            Some(Drag::Held {
                start_width,
                anchor_x,
            }) => self.prefs = dragged(self.prefs, start_width, anchor_x, x),
            None => {}
        }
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

    const WIDE: Size = Size::new(1280.0, 800.0);

    #[test]
    fn a_wide_window_gives_the_list_a_column_of_the_saved_width() {
        let prefs = PanelPrefs {
            rooms_width: 400.0,
            ..PanelPrefs::default()
        };
        assert_eq!(
            place_rooms(WIDE, &prefs, false, true),
            RoomsPlace::Column(400.0)
        );
    }

    #[test]
    fn the_column_gives_way_to_the_timeline_in_a_small_window() {
        let prefs = PanelPrefs {
            rooms_width: ROOMS_MAX,
            ..PanelPrefs::default()
        };
        let place = place_rooms(Size::new(900.0, 600.0), &prefs, false, true);
        assert_eq!(place, RoomsPlace::Column(900.0 - CHROME - CHAT_MIN));
    }

    #[test]
    fn hiding_the_list_takes_its_column_only_with_a_room_open() {
        let prefs = PanelPrefs {
            rooms_hidden: true,
            ..PanelPrefs::default()
        };
        assert_eq!(place_rooms(WIDE, &prefs, false, true), RoomsPlace::Hidden);
        assert!(matches!(
            place_rooms(WIDE, &prefs, false, false),
            RoomsPlace::Column(_)
        ));
    }

    #[test]
    fn narrow_and_portrait_windows_get_a_drawer() {
        let prefs = PanelPrefs::default();
        for size in [Size::new(700.0, 500.0), Size::new(800.0, 1200.0)] {
            assert!(is_compact(size), "{size:?}");
            assert_eq!(
                place_rooms(size, &prefs, false, true),
                RoomsPlace::Drawer {
                    open: false,
                    width: ROOM_COLUMN
                }
            );
            assert!(matches!(
                place_rooms(size, &prefs, true, true),
                RoomsPlace::Drawer { open: true, .. }
            ));
        }
        assert!(!is_compact(Size::new(760.0, 600.0)));
        assert!(is_compact(Size::new(759.0, 600.0)));
    }

    #[test]
    fn the_drawer_stays_inside_a_tiny_window_and_shows_with_no_room_open() {
        let place = place_rooms(
            Size::new(300.0, 500.0),
            &PanelPrefs::default(),
            false,
            false,
        );
        assert_eq!(
            place,
            RoomsPlace::Drawer {
                open: true,
                width: 252.0
            }
        );
    }

    #[test]
    fn dragging_moves_the_width_by_the_pointer_and_stays_in_bounds() {
        let prefs = PanelPrefs::default();
        assert!((dragged(prefs, 318.0, 340.0, 400.0).rooms_width - 378.0).abs() < f32::EPSILON);
        assert!((dragged(prefs, 318.0, 340.0, 0.0).rooms_width - ROOMS_MIN).abs() < f32::EPSILON);
        assert!(
            (dragged(prefs, 318.0, 340.0, 4000.0).rooms_width - ROOMS_MAX).abs() < f32::EPSILON
        );
    }

    #[test]
    fn saved_prefs_round_trip_and_bad_ones_fall_back() {
        let prefs = PanelPrefs {
            rooms_width: 400.0,
            rooms_hidden: true,
        };
        assert_eq!(PanelPrefs::parse(&prefs.to_bytes()), prefs);
        assert_eq!(PanelPrefs::parse(b"not json"), PanelPrefs::default());
        assert_eq!(PanelPrefs::parse(b"{}"), PanelPrefs::default());
        assert!(
            (PanelPrefs::parse(br#"{"rooms_width": 99999}"#).rooms_width - ROOMS_MAX).abs()
                < f32::EPSILON
        );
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
        area.update(PanelMsg::Resized(WIDE));
        area.update(PanelMsg::RoomPicked);
        (area, saved)
    }

    #[test]
    fn the_toggle_hides_and_shows_the_column_and_saves_it() {
        let (mut area, saved) = area();
        area.update(PanelMsg::ToggleRooms);
        assert_eq!(area.place(), RoomsPlace::Hidden);
        area.update(PanelMsg::ToggleRooms);
        assert!(matches!(area.place(), RoomsPlace::Column(_)));
        assert_eq!(saved.lock().map(|all| all.len()).unwrap_or_default(), 2);
    }

    #[test]
    fn the_toggle_opens_the_drawer_where_there_is_no_column_and_a_pick_closes_it() {
        let (mut area, saved) = area();
        area.update(PanelMsg::Resized(Size::new(600.0, 800.0)));
        area.update(PanelMsg::ToggleRooms);
        assert!(area.drawer_open());
        area.update(PanelMsg::RoomPicked);
        assert!(!area.drawer_open());
        area.update(PanelMsg::ToggleRooms);
        area.update(PanelMsg::CloseDrawer);
        assert!(!area.drawer_open());
        assert!(
            !area.prefs().rooms_hidden,
            "the drawer is not the saved choice"
        );
        assert!(saved.lock().map(|all| all.is_empty()).unwrap_or(false));
    }

    #[test]
    fn a_drag_resizes_live_and_saves_once_when_it_ends() {
        let (mut area, saved) = area();
        area.update(PanelMsg::Grab);
        area.update(PanelMsg::Moved(340.0));
        area.update(PanelMsg::Moved(440.0));
        assert_eq!(area.place(), RoomsPlace::Column(418.0));
        assert_eq!(saved.lock().map(|all| all.len()).unwrap_or_default(), 0);
        area.update(PanelMsg::Released);
        assert!(!area.dragging());
        assert_eq!(saved.lock().map(|all| all.len()).unwrap_or_default(), 1);
        area.update(PanelMsg::Released);
        assert_eq!(saved.lock().map(|all| all.len()).unwrap_or_default(), 1);
    }
}
