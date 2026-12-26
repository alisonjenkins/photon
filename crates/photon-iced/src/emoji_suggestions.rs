//! The emoji a typed `:name` offers (spec 021 M15): the list above the composer.
//!
//! The core finds the name being typed and what it matches
//! ([`EmojiApi::suggest_emoji`](photon_api::emoji::EmojiApi::suggest_emoji)). What stays here is
//! the list on screen and its highlight, which work as the @mention list's do: Up and Down move
//! it, Enter or Tab picks it, Escape closes the list until the next `:`, and a click picks a row.

use iced::Element;
use iced::Length;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::DraftId;
use photon_api::emoji::EmojiPick;
use photon_api::emoji::EmojiSuggestion;
use photon_api::emoji::EmojiSuggestions;
use photon_api::emoji::Suggested;
use photon_api::media::PictureSize;
use photon_text::tr;

use crate::emoticon;
use crate::emoticon::Source;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Wanted;
use crate::mentions::row_style;

/// The width of the emoji's column, so the names line up.
const GLYPH_WIDTH: f32 = 22.0;

/// Something the list reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmojiSuggestionMsg {
    /// Close the list until the next `:`.
    Dismiss,
    /// Move the highlight down one row, wrapping to the first.
    Down,
    /// Pick the row at this place.
    Pick(usize),
    /// Pick the highlighted row.
    PickHighlighted,
    /// Move the highlight up one row, wrapping to the last.
    Up,
}

/// The open list, the draft it is for, and its highlight.
#[derive(Debug, Default)]
pub struct EmojiSuggester {
    /// The draft the name is typed in, and what it offers.
    list: Option<(DraftId, EmojiSuggestions)>,
    selected: usize,
    /// Escape closed the list for the `:` at this byte offset of this draft.
    dismissed: Option<(DraftId, usize)>,
}

impl EmojiSuggester {
    /// The caret moved or the text changed in `draft`, where the name typed at the caret now
    /// offers `list`. Other results put the highlight back on the first.
    pub fn show(&mut self, draft: &DraftId, list: Option<EmojiSuggestions>) {
        let same = match (&self.list, &list) {
            (Some((_, was)), Some(now)) => was.results == now.results,
            _ => false,
        };
        if !same {
            self.selected = 0;
        }
        // Another `:`, or none, undoes Escape.
        let start = list.as_ref().map(|list| list.start);
        if self
            .dismissed
            .as_ref()
            .is_some_and(|(at, colon)| at != draft || Some(*colon) != start)
        {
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

    /// Act on `message`, and return the draft and the pick to put in it, if one was made.
    pub fn update(&mut self, message: EmojiSuggestionMsg) -> Option<(DraftId, EmojiPick)> {
        let (draft, list) = self.list.as_ref()?;
        let index = match message {
            EmojiSuggestionMsg::Up => {
                self.selected = self
                    .selected
                    .checked_sub(1)
                    .unwrap_or_else(|| list.results.len().saturating_sub(1));
                return None;
            }
            EmojiSuggestionMsg::Down => {
                self.selected = self
                    .selected
                    .saturating_add(1)
                    .checked_rem(list.results.len())
                    .unwrap_or_default();
                return None;
            }
            EmojiSuggestionMsg::Dismiss => {
                self.dismissed = Some((draft.clone(), list.start));
                self.list = None;
                return None;
            }
            EmojiSuggestionMsg::PickHighlighted => self.selected,
            EmojiSuggestionMsg::Pick(index) => index,
        };
        let picked = (draft.clone(), list.pick(index)?);
        self.list = None;
        self.selected = 0;
        Some(picked)
    }

    /// Each emoji offered, best first, and whether it is the highlighted row.
    pub fn rows(&self) -> impl Iterator<Item = (&EmojiSuggestion, bool)> {
        self.list
            .iter()
            .flat_map(|(_, list)| list.results.iter())
            .enumerate()
            .map(|(index, found)| (found, index == self.selected))
    }

    /// The pictures of the custom emoji offered.
    pub fn wanted_pictures(&self) -> impl Iterator<Item = Wanted> + '_ {
        self.rows().filter_map(|(found, _)| match &found.shows {
            Suggested::Glyph(_) => None,
            Suggested::Custom { emoji, .. } => {
                Some((emoji.picture.clone(), PictureSize::Emoticon))
            }
        })
    }

    /// The open list, one row per emoji: the emoji, its `:name:`, and the pack a custom one is
    /// from. Nothing while it is shut.
    #[must_use]
    pub fn view(
        &self,
        draft: Option<&DraftId>,
        source: Source<'_>,
    ) -> Option<Element<'_, EmojiSuggestionMsg>> {
        if !self.is_open(draft) {
            return None;
        }
        let rows = self
            .rows()
            .enumerate()
            .map(|(index, (found, highlighted))| {
                focusable_button(
                    offered(found, source),
                    EmojiSuggestionMsg::Pick(index),
                )
                .style(row_style(highlighted))
                .width(Length::Fill)
                .boxed()
            });
        let unencrypted = self.list.as_ref().is_some_and(|(_, list)| list.unencrypted);
        let note = unencrypted.then(|| {
            text(tr!("The pictures of custom emoji are not encrypted."))
                .size(12)
                .style(look::quiet_text)
        });
        Some(column(rows).extend(note.map(iced::Widget::boxed)).spacing(2).boxed())
    }
}

/// What a row says of `found`.
fn offered<'a>(
    found: &'a EmojiSuggestion,
    source: Source<'_>,
) -> Element<'a, EmojiSuggestionMsg> {
    let name = text(format!(":{}:", found.shortcode));
    match &found.shows {
        Suggested::Glyph(glyph) => row![text(*glyph).width(GLYPH_WIDTH), name]
            .spacing(8)
            .boxed(),
        Suggested::Custom { emoji, pack } => {
            let size = GLYPH_WIDTH / emoticon::HEIGHT;
            let wanted = (emoji.picture.clone(), PictureSize::Emoticon);
            let picture = emoticon::picture(&wanted, source, size, 1.0);
            let place = container(column![].extend(picture.map(|(picture, _)| picture)))
                .width(GLYPH_WIDTH)
                .height(GLYPH_WIDTH);
            let pack = text(pack.as_ref()).size(12).style(look::quiet_text);
            row![place, name, pack]
                .align_y(iced::Center)
                .spacing(8)
                .boxed()
        }
    }
}
