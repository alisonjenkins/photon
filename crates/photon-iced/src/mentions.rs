//! The @mention picker (spec 017, T039): typing `@` in the composer offers the room's members.
//!
//! The core finds the `@` being typed, reads the members and ranks them
//! ([`DraftsApi::mentions`](photon_api::drafts::DraftsApi::mentions)); a pick replaces `@query`
//! with the person's name and a space in the core's draft, and the core remembers whom the name
//! means. What stays here is the list on screen and its highlight: Up and Down move it, Enter
//! picks it, Escape closes the list until the next `@`. Each row is its own Tab stop that Enter,
//! Space or a click picks.
//!
//! The composer hooks in through the shell: it reports its caret with
//! [`Shell::mention_caret`](crate::shell::Shell::mention_caret), hands the picker the keys it
//! does not want with [`MentionPicker::key`], and places its caret after
//! [`MentionPicker::take_pick`].

use iced::Widget as _;
use std::sync::Arc;

use iced::widget::{button, column, container, row, text};
use iced::{Background, Border, Color, Element, Length};
use photon_api::DraftId;
use photon_api::drafts::{MentionCandidate, MentionPick, MentionQuery, MentionTarget, MentionsVm};

use crate::focusable_button::focusable_button;

/// Something the picker reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MentionMsg {
    /// Move the highlight up one row, wrapping to the last.
    Up,
    /// Move the highlight down one row, wrapping to the first.
    Down,
    /// Pick the highlighted row.
    PickHighlighted,
    /// Pick this member, or the whole room.
    Pick(MentionTarget),
    /// Close the list until the next `@`.
    Dismiss,
}

/// The core's mention list as the composer shows it, and the highlight in it.
#[derive(Debug, Default)]
pub struct MentionPicker {
    /// The draft the composer edits; the core's list for any other draft is not shown.
    composer: Option<DraftId>,
    query: Option<MentionQuery>,
    results: Arc<[MentionCandidate]>,
    selected: usize,
    /// Escape closed the list for the `@` at this byte offset.
    dismissed: Option<usize>,
    /// The pick the core took last, for the composer to place its caret after.
    picked: Option<MentionPick>,
}

impl MentionPicker {
    /// The composer now edits draft `id`, or none.
    pub fn bind(&mut self, id: Option<DraftId>) {
        if self.composer != id {
            self.composer = id;
            self.query = None;
            self.results = Arc::default();
            self.selected = 0;
        }
    }

    /// The draft the composer edits.
    #[must_use]
    pub const fn composer(&self) -> Option<&DraftId> {
        self.composer.as_ref()
    }

    /// Mirror the core's list. A new set of results puts the highlight back on the first; a
    /// new `@` undoes Escape.
    pub fn show(&mut self, vm: &MentionsVm) {
        let ours = self.composer.is_some() && vm.draft == self.composer;
        let query = vm.query.clone().filter(|_| ours);
        let results = if ours {
            Arc::clone(&vm.results)
        } else {
            Arc::default()
        };
        if self.results != results {
            self.selected = 0;
        }
        if query.as_ref().map(|query| query.start) != self.dismissed {
            self.dismissed = None;
        }
        self.query = query;
        self.results = results;
    }

    /// The list is on screen: an `@` is being typed, someone matches, and Escape has not closed
    /// it.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.query
            .as_ref()
            .is_some_and(|query| self.dismissed != Some(query.start))
            && !self.results.is_empty()
    }

    /// The highlighted member, while the list is open.
    #[must_use]
    pub fn highlighted(&self) -> Option<&MentionCandidate> {
        self.is_open()
            .then(|| self.results.get(self.selected))
            .flatten()
    }

    /// What a key pressed in the composer does to the open list: Up, Down, Enter and Escape act
    /// on it; any other key, or any key while the list is shut, is the composer's. Tab is left
    /// to move focus, so it reaches the rows.
    #[must_use]
    pub fn key(&self, key: &iced::keyboard::Key) -> Option<MentionMsg> {
        use iced::keyboard::{Key, key::Named};
        if !self.is_open() {
            return None;
        }
        match key {
            Key::Named(Named::ArrowUp) => Some(MentionMsg::Up),
            Key::Named(Named::ArrowDown) => Some(MentionMsg::Down),
            Key::Named(Named::Enter) => Some(MentionMsg::PickHighlighted),
            Key::Named(Named::Escape) => Some(MentionMsg::Dismiss),
            Key::Named(_) | Key::Character(_) | Key::Unidentified => None,
        }
    }

    /// Act on `message`, and return whom to pick from the composer's draft, if anyone.
    pub fn update(&mut self, message: MentionMsg) -> Option<(DraftId, MentionTarget)> {
        if !self.is_open() {
            return None;
        }
        let target = match message {
            MentionMsg::Up => {
                self.step(false);
                return None;
            }
            MentionMsg::Down => {
                self.step(true);
                return None;
            }
            MentionMsg::Dismiss => {
                self.dismissed = self.query.as_ref().map(|query| query.start);
                return None;
            }
            MentionMsg::PickHighlighted => self.highlighted()?.target.clone(),
            MentionMsg::Pick(target) => target,
        };
        Some((self.composer.clone()?, target))
    }

    /// The core took a pick: the list is closed and the composer places its caret after it.
    pub fn picked(&mut self, pick: MentionPick) {
        self.query = None;
        self.results = Arc::default();
        self.selected = 0;
        self.picked = Some(pick);
    }

    /// The last pick the core took, once: the composer puts its caret after `pick.text`.
    pub const fn take_pick(&mut self) -> Option<MentionPick> {
        self.picked.take()
    }

    fn step(&mut self, down: bool) {
        let len = self.results.len();
        self.selected = if down {
            self.selected.saturating_add(1).checked_rem(len)
        } else {
            self.selected.checked_sub(1).or_else(|| len.checked_sub(1))
        }
        .unwrap_or_default();
    }

    /// Each member the list offers, best first, and whether theirs is the highlighted row.
    pub fn rows(&self) -> impl Iterator<Item = (&MentionCandidate, bool)> {
        self.results
            .iter()
            .enumerate()
            .map(|(index, candidate)| (candidate, index == self.selected))
    }

    /// The open list, one row per member: their initial on a disc, their name and user id; the
    /// whole room's row is its name and what it does, with no disc. The highlighted row is drawn
    /// as the primary button. Nothing while the list is shut.
    #[must_use]
    pub fn view(&self) -> Option<Element<'_, MentionMsg>> {
        if !self.is_open() {
            return None;
        }
        let rows = self.rows().map(|(candidate, highlighted)| {
            focusable_button(
                row_content(candidate),
                MentionMsg::Pick(candidate.target.clone()),
            )
            .style(row_style(highlighted))
            .width(Length::Fill)
            .boxed()
        });
        Some(column(rows).spacing(2).boxed())
    }
}

/// What notifying the whole room says beside its row.
pub const ROOM_HINT: &str = "Notify everyone in this room";

/// One row's content: a member's disc, name and user id, or the whole room's name and hint.
fn row_content(candidate: &MentionCandidate) -> Element<'_, MentionMsg> {
    match &candidate.target {
        MentionTarget::User(user) => row![
            disc(user.as_str(), &candidate.name),
            text(candidate.name.as_ref()),
            text(user.as_str()).size(12),
        ]
        .spacing(8)
        .boxed(),
        MentionTarget::Room => row![text(candidate.name.as_ref()), text(ROOM_HINT).size(12)]
            .spacing(8)
            .boxed(),
    }
}

/// The disc in place of a member's picture: their initial on a colour their user id picks.
/// Their picture covers it once pictures come through the core (spec 017, T014).
fn disc<'a>(user: &str, name: &str) -> Element<'a, MentionMsg> {
    let style = disc_style(user);
    container(text(initial(name)).color(Color::WHITE))
        .center(DISC)
        .style(move |_| style)
        .boxed()
}

/// The disc's width and height.
pub const DISC: f32 = 24.0;

/// How a row is drawn: the highlighted one as the primary button, the rest as secondary.
#[must_use]
pub fn row_style(highlighted: bool) -> fn(&iced::Theme, button::Status) -> button::Style {
    if highlighted {
        button::primary
    } else {
        button::secondary
    }
}

/// The disc of the member `user`: round, in their colour.
#[must_use]
pub fn disc_style(user: &str) -> container::Style {
    container::Style {
        background: Some(Background::Color(avatar_color(user))),
        border: Border::default().rounded(DISC / 2.0),
        ..container::Style::default()
    }
}

/// The letter on a disc: the name's first character, upper case, skipping the `@` a user id
/// starts with.
#[must_use]
pub fn initial(name: &str) -> String {
    name.trim_start_matches('@')
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

/// The discs' colours, picked by user id so a person keeps theirs.
const AVATAR_COLORS: [Color; 6] = [
    Color::from_rgb(0.82, 0.29, 0.34),
    Color::from_rgb(0.20, 0.55, 0.80),
    Color::from_rgb(0.25, 0.62, 0.40),
    Color::from_rgb(0.62, 0.42, 0.80),
    Color::from_rgb(0.85, 0.53, 0.20),
    Color::from_rgb(0.20, 0.60, 0.60),
];

/// A colour for `id`, the same on every run and platform (FNV-1a).
pub fn avatar_color(id: &str) -> Color {
    let hash = id.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    let index = usize::try_from(hash)
        .unwrap_or_default()
        .checked_rem(AVATAR_COLORS.len())
        .unwrap_or_default();
    AVATAR_COLORS.get(index).copied().unwrap_or(Color::BLACK)
}
