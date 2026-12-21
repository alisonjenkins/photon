//! The room switcher: a card that lists every room, for moving between them from anywhere,
//! a call included. The keymap's switcher shortcut (Ctrl+K) opens it.
//!
//! Up, Down, Home and End move the highlight; Enter opens the highlighted room, as a click or
//! Tab and Enter on its row does; Escape closes the card. The rows and the row to start on
//! come from the core (`NavigationApi::switcher`); the highlight is this GUI's.

use iced::Widget as _;
use iced::widget::{column, container, scrollable, text};
use iced::{Element, Fill, Fit};
use photon_api::RoomId;
use photon_api::navigation::SwitcherVm;

use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// A move of the highlight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    First,
    Last,
}

/// What the switcher reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitcherMsg {
    /// Open the card, or leave it open.
    Open,
    Move(Move),
    /// Open the highlighted room.
    Enter,
    /// Open this room: a click, or Tab and Enter, on its row.
    Pick(RoomId),
}

/// The switcher card: closed, or open on the core's rows with one highlighted.
#[derive(Debug, Default)]
pub struct SwitcherArea {
    listed: Option<SwitcherVm>,
    highlighted: Option<usize>,
}

impl SwitcherArea {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.listed.is_some()
    }

    /// Open on `listed`, highlighting the row the core starts on.
    pub fn open(&mut self, listed: SwitcherVm) {
        self.highlighted = listed
            .first
            .as_ref()
            .and_then(|first| listed.rows.iter().position(|row| &row.room == first));
        self.listed = Some(listed);
    }

    pub fn close(&mut self) {
        self.listed = None;
        self.highlighted = None;
    }

    /// Take the core's rows again while open, keeping the highlight on the same room.
    pub fn refresh(&mut self, listed: SwitcherVm) {
        let Some(old) = &self.listed else {
            return;
        };
        if *old == listed {
            return;
        }
        let room = self
            .highlighted
            .and_then(|at| old.rows.get(at))
            .map(|row| row.room.clone());
        self.highlighted = room
            .and_then(|room| listed.rows.iter().position(|row| row.room == room))
            .or_else(|| (!listed.rows.is_empty()).then_some(0));
        self.listed = Some(listed);
    }

    /// The highlighted room.
    #[must_use]
    pub fn highlighted(&self) -> Option<&RoomId> {
        let at = self.highlighted?;
        Some(&self.listed.as_ref()?.rows.get(at)?.room)
    }

    /// React to `message`; the room to open, which closes the card, when it picks one.
    pub fn update(&mut self, message: SwitcherMsg) -> Option<RoomId> {
        let len = self.listed.as_ref()?.rows.len();
        let room = match message {
            SwitcherMsg::Open => None,
            SwitcherMsg::Move(step) => {
                self.highlighted = moved(len, self.highlighted, step);
                None
            }
            SwitcherMsg::Enter => self.highlighted().cloned(),
            SwitcherMsg::Pick(room) => Some(room),
        };
        if room.is_some() {
            self.close();
        }
        room
    }

    /// The card, while open.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let listed = self.listed.as_ref()?;
        let rows = listed
            .rows
            .iter()
            .enumerate()
            .fold(column![].spacing(2), |rows, (at, row)| {
                let style = if self.highlighted == Some(at) {
                    crate::look::selected_row
                } else {
                    crate::look::plain_row
                };
                rows.push(
                    focusable_button(
                        text(row.label.to_string()),
                        Message::Switcher(SwitcherMsg::Pick(row.room.clone())),
                    )
                    .width(Fill)
                    .style(style),
                )
            });
        let card = column![
            text("Switch room").size(20),
            scrollable(rows).height(Fit.max(360)),
            text("Up and Down move, Enter opens, Escape closes. A call stays where it is.")
                .size(13),
        ]
        .spacing(10);
        Some(
            container(card)
                .padding(16)
                .width(Fit.max(480))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

/// The highlight after `step` in a list of `len`: stops at either end; with none, Down starts
/// at the top and Up at the bottom.
fn moved(len: usize, from: Option<usize>, step: Move) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match (step, from) {
        (Move::First, _) | (Move::Down, None) => 0,
        (Move::Last, _) | (Move::Up, None) => last,
        (Move::Down, Some(at)) => at.saturating_add(1).min(last),
        (Move::Up, Some(at)) => at.saturating_sub(1),
    })
}

/// Up, Down, Home, End and Enter with no modifier, as switcher messages. The shell acts on
/// them only while the card is open; a focused field keeps the keys it uses.
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    let Event::KeyPressed {
        key: Key::Named(named),
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if !modifiers.is_empty() {
        return None;
    }
    let message = match named {
        Named::ArrowUp => SwitcherMsg::Move(Move::Up),
        Named::ArrowDown => SwitcherMsg::Move(Move::Down),
        Named::Home => SwitcherMsg::Move(Move::First),
        Named::End => SwitcherMsg::Move(Move::Last),
        Named::Enter => SwitcherMsg::Enter,
        _ => return None,
    };
    Some(Message::Switcher(message))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use iced_test::simulator;
    use photon_api::navigation::SwitcherRow;

    use super::*;

    fn listed(first: Option<&str>) -> SwitcherVm {
        let row = |id: &str, label: &str| SwitcherRow {
            room: RoomId::new(id),
            label: label.into(),
        };
        SwitcherVm {
            rows: vec![
                row("!a:x", "General"),
                row("!b:x", "Design  (in call)"),
                row("!c:x", "Ana"),
            ],
            first: first.map(RoomId::new),
        }
    }

    #[test]
    fn it_opens_on_the_cores_first_row() {
        let mut area = SwitcherArea::default();
        assert!(!area.is_open());
        assert!(area.card().is_none());
        area.open(listed(Some("!b:x")));
        assert!(area.is_open());
        assert_eq!(area.highlighted(), Some(&RoomId::new("!b:x")));
    }

    #[test]
    fn the_keys_move_the_highlight_and_stop_at_the_ends() {
        let mut area = SwitcherArea::default();
        area.open(listed(Some("!a:x")));
        assert_eq!(area.update(SwitcherMsg::Move(Move::Up)), None);
        assert_eq!(area.highlighted(), Some(&RoomId::new("!a:x")));
        area.update(SwitcherMsg::Move(Move::Down));
        assert_eq!(area.highlighted(), Some(&RoomId::new("!b:x")));
        area.update(SwitcherMsg::Move(Move::Last));
        area.update(SwitcherMsg::Move(Move::Down));
        assert_eq!(area.highlighted(), Some(&RoomId::new("!c:x")));
        area.update(SwitcherMsg::Move(Move::First));
        assert_eq!(area.highlighted(), Some(&RoomId::new("!a:x")));
    }

    #[test]
    fn with_no_highlight_down_starts_at_the_top_and_up_at_the_bottom() {
        assert_eq!(moved(3, None, Move::Down), Some(0));
        assert_eq!(moved(3, None, Move::Up), Some(2));
        assert_eq!(moved(0, None, Move::Down), None);
        assert_eq!(moved(3, Some(1), Move::Up), Some(0));
    }

    #[test]
    fn enter_opens_the_highlighted_room_and_closes_the_card() {
        let mut area = SwitcherArea::default();
        area.open(listed(Some("!b:x")));
        assert_eq!(area.update(SwitcherMsg::Enter), Some(RoomId::new("!b:x")));
        assert!(!area.is_open());
        assert_eq!(
            area.update(SwitcherMsg::Enter),
            None,
            "a closed card opens nothing"
        );
    }

    #[test]
    fn a_picked_row_opens_its_room() {
        let mut area = SwitcherArea::default();
        area.open(listed(None));
        assert_eq!(area.highlighted(), None);
        assert_eq!(
            area.update(SwitcherMsg::Pick(RoomId::new("!c:x"))),
            Some(RoomId::new("!c:x"))
        );
        assert!(!area.is_open());
    }

    #[test]
    fn new_rows_keep_the_highlight_on_its_room() {
        let mut area = SwitcherArea::default();
        area.refresh(listed(None));
        assert!(!area.is_open(), "refreshing a closed card opens it");
        area.open(listed(Some("!b:x")));
        let mut moved_rows = listed(None);
        moved_rows.rows.swap(0, 1);
        area.refresh(moved_rows);
        assert_eq!(area.highlighted(), Some(&RoomId::new("!b:x")));
        area.refresh(SwitcherVm {
            rows: listed(None).rows.into_iter().take(1).collect(),
            first: None,
        });
        assert_eq!(area.highlighted(), Some(&RoomId::new("!a:x")));
    }

    #[test]
    fn the_card_lists_each_rooms_label_and_a_click_picks_it() {
        let mut area = SwitcherArea::default();
        area.open(listed(None));
        let card = area.card().expect("the card is open");
        let mut ui = simulator(card);
        assert!(ui.find("Design  (in call)").is_ok());
        let _ = ui.click("Ana");
        assert!(
            ui.into_messages()
                .any(|m| m == Message::Switcher(SwitcherMsg::Pick(RoomId::new("!c:x"))))
        );
    }

    #[test]
    fn only_plain_arrows_home_end_and_enter_are_switcher_keys() {
        use iced::keyboard::{Event, Key, Location, Modifiers, key::Named};
        let press = |named, modifiers| Event::KeyPressed {
            key: Key::Named(named),
            modified_key: Key::Named(named),
            physical_key: iced::keyboard::key::Physical::Unidentified(
                iced::keyboard::key::NativeCode::Unidentified,
            ),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        };
        for (named, message) in [
            (Named::ArrowUp, SwitcherMsg::Move(Move::Up)),
            (Named::ArrowDown, SwitcherMsg::Move(Move::Down)),
            (Named::Home, SwitcherMsg::Move(Move::First)),
            (Named::End, SwitcherMsg::Move(Move::Last)),
            (Named::Enter, SwitcherMsg::Enter),
        ] {
            assert_eq!(
                key(press(named, Modifiers::empty())),
                Some(Message::Switcher(message)),
                "{named:?}"
            );
        }
        assert_eq!(key(press(Named::ArrowDown, Modifiers::ALT)), None);
        assert_eq!(key(press(Named::Tab, Modifiers::empty())), None);
    }
}
