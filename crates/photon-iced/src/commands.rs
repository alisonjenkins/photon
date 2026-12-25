//! Commands typed in the composer (spec 021 M15): the list a `/` opens above the field, and the
//! line that says why a command was not done. A `!` opens it with the commands bots have named.
//!
//! The core knows the commands and which can be used here
//! ([`CommandsApi`](photon_api::commands::CommandsApi)). The list works as the emoji one does.

use iced::Element;
use iced::Length;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::row;
use iced::widget::text;
use photon_api::DraftId;
use photon_api::commands::CommandRead;
use photon_api::commands::CommandSuggestions;
use photon_api::commands::Offer;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::mentions::row_style;

/// The button that sends text that starts like a command as it is.
pub const SEND_ANYWAY: &str = "Send it as a message";
/// The width of the column that says how each command is written.
const USAGE_WIDTH: f32 = 150.0;

/// Something the list or the line reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandMsg {
    /// Close the list until the text no longer starts a command.
    Dismiss,
    /// Move the highlight down one row, wrapping to the first.
    Down,
    /// Pick the row at this place.
    Pick(usize),
    /// Pick the highlighted row.
    PickHighlighted,
    /// Send what is written as a message.
    SendAnyway,
    /// Move the highlight up one row, wrapping to the last.
    Up,
}

/// The open list and its highlight, or what was wrong with the last command.
#[derive(Debug, Default)]
pub struct CommandArea {
    list: Option<(DraftId, CommandSuggestions)>,
    selected: usize,
    /// Escape closed the list for this draft.
    dismissed: Option<DraftId>,
    /// The command that was not done, in the draft it is in.
    refused: Option<(DraftId, CommandRead)>,
}

impl CommandArea {
    /// The caret moved or the text changed in `draft`, where the word typed now offers `list`.
    /// Other results put the highlight back on the first.
    pub fn show(&mut self, draft: &DraftId, list: Option<CommandSuggestions>) {
        self.refused = None;
        let same = match (&self.list, &list) {
            (Some((_, was)), Some(now)) => was.results == now.results,
            _ => false,
        };
        if !same {
            self.selected = 0;
        }
        if list.is_none() || self.dismissed.as_ref().is_some_and(|at| at != draft) {
            self.dismissed = None;
        }
        self.list = list
            .filter(|_| self.dismissed.is_none())
            .map(|list| (draft.clone(), list));
    }

    /// The list is on screen while the composer shows `draft`.
    #[must_use]
    pub fn is_open(&self, draft: Option<&DraftId>) -> bool {
        self.list.as_ref().is_some_and(|(at, _)| Some(at) == draft)
    }

    /// Say why the command in `draft` was not done.
    pub fn refuse(&mut self, draft: DraftId, why: CommandRead) {
        self.list = None;
        self.refused = Some((draft, why));
    }

    /// Forget the list and the last refusal: the draft was sent or its command done.
    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// Act on `message`, and return the draft, the byte its command ends at and the text to put
    /// there, if a row was picked.
    pub fn update(&mut self, message: CommandMsg) -> Option<(DraftId, usize, String)> {
        let (draft, list) = self.list.as_ref()?;
        let bottom = list.results.len().saturating_sub(1);
        let index = match message {
            CommandMsg::Up => {
                self.selected = self.selected.checked_sub(1).unwrap_or(bottom);
                return None;
            }
            CommandMsg::Down => {
                self.selected = if self.selected >= bottom {
                    0
                } else {
                    self.selected.saturating_add(1)
                };
                return None;
            }
            CommandMsg::Dismiss => {
                self.dismissed = Some(draft.clone());
                self.list = None;
                return None;
            }
            CommandMsg::SendAnyway => return None,
            CommandMsg::PickHighlighted => self.selected,
            CommandMsg::Pick(index) => index,
        };
        let picked = (draft.clone(), list.end, list.pick(index)?);
        self.list = None;
        self.selected = 0;
        Some(picked)
    }

    /// Each command offered, and whether it is the highlighted row.
    pub fn rows(&self) -> impl Iterator<Item = (&Offer, bool)> {
        self.list
            .iter()
            .flat_map(|(_, list)| list.results.iter())
            .enumerate()
            .map(|(index, command)| (command, index == self.selected))
    }

    /// The open list, or why the last command was not done. Nothing while there is neither.
    #[must_use]
    pub fn view(&self, draft: Option<&DraftId>) -> Option<Element<'_, CommandMsg>> {
        if self.is_open(draft) {
            return Some(self.list_view());
        }
        let (_, why) = self.refused.as_ref().filter(|(at, _)| Some(at) == draft)?;
        let line = text(why.problem()?)
            .size(look::size::SMALL)
            .style(look::quiet_text);
        if !matches!(why, CommandRead::Unknown(_)) {
            return Some(line.boxed());
        }
        let send = focusable_button(
            text(tr(SEND_ANYWAY)).size(look::size::SMALL),
            CommandMsg::SendAnyway,
        )
        .padding([4, 8])
        .style(look::secondary);
        Some(
            row![line, send]
                .spacing(8)
                .align_y(iced::Center)
                .boxed(),
        )
    }

    fn list_view(&self) -> Element<'_, CommandMsg> {
        let rows = self.rows().enumerate().map(|(index, (command, highlighted))| {
            focusable_button(
                row![
                    text(command.usage()).width(USAGE_WIDTH),
                    text(command.about()).style(look::quiet_text)
                ]
                .spacing(8),
                CommandMsg::Pick(index),
            )
            .style(row_style(highlighted))
            .width(Length::Fill)
            .boxed()
        });
        column(rows).spacing(2).boxed()
    }
}
