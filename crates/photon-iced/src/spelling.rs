//! The spelling check in the composer (spec 021, D5): misspelled words in red, and the list of
//! what can be done about one.
//!
//! The core finds the words and their corrections
//! ([`SpellingApi`](photon_api::spelling::SpellingApi)). The list opens above the composer on a
//! right-click or the Menu key, and works as the @mention list does.

use std::ops::Range;
use std::sync::Arc;

use iced::Element;
use iced::Length;
use iced::Point;
use iced::Theme;
use iced::Widget as _;
use iced::advanced::text::Parser;
use iced::advanced::text::highlighter::Style;
use iced::widget::column;
use iced::widget::text;
use photon_api::DraftId;
use photon_api::spelling::SpellingFixes;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::mentions::row_style;

/// Something about a misspelled word.
#[derive(Debug, Clone, PartialEq)]
pub enum SpellingMsg {
    /// What can be done about the word at this place in the field, or at the caret?
    Ask(Option<Point>),
    /// Close the list.
    Dismiss,
    /// Move the highlight down one row, wrapping to the first.
    Down,
    /// What can be done about a word of this draft.
    Found(DraftId, SpellingFixes),
    /// The dictionary was loaded.
    Loaded,
    /// Pick the row at this place.
    Pick(usize),
    /// Pick the highlighted row.
    PickHighlighted,
    /// Move the highlight up one row, wrapping to the last.
    Up,
}

/// What a picked row does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    /// Put the text over these bytes of the draft.
    Fix(Range<usize>, Arc<str>),
    /// The word is right from now on.
    Learn(Arc<str>),
}

/// The list, the draft it is for, and its highlight.
#[derive(Debug, Default)]
pub struct SpellingMenu {
    list: Option<(DraftId, SpellingFixes)>,
    selected: usize,
}

impl SpellingMenu {
    /// Open the list for a word of `draft`.
    pub fn show(&mut self, draft: DraftId, fixes: SpellingFixes) {
        self.list = Some((draft, fixes));
        self.selected = 0;
    }

    /// Close the list.
    pub fn close(&mut self) {
        self.list = None;
    }

    /// The list is on screen while the composer shows `draft`.
    #[must_use]
    pub fn is_open(&self, draft: Option<&DraftId>) -> bool {
        self.list.as_ref().is_some_and(|(at, _)| Some(at) == draft)
    }

    /// Move the highlight `down` or up one row, wrapping at the ends.
    pub const fn step(&mut self, down: bool) {
        let Some((_, fixes)) = &self.list else {
            return;
        };
        // The row below the corrections adds the word.
        let last = fixes.words.len();
        self.selected = match (down, self.selected) {
            (true, at) if at >= last => 0,
            (true, at) => at.saturating_add(1),
            (false, 0) => last,
            (false, at) => at.saturating_sub(1),
        };
    }

    /// Pick the row at `index`, or the highlighted one, and close the list. Gives the draft it
    /// is for and what to do.
    pub fn pick(&mut self, index: Option<usize>) -> Option<(DraftId, Picked)> {
        let (draft, fixes) = self.list.take()?;
        let index = index.unwrap_or(self.selected);
        let picked = match fixes.words.get(index) {
            Some(word) => Picked::Fix(fixes.at, Arc::clone(word)),
            None => Picked::Learn(fixes.word),
        };
        Some((draft, picked))
    }

    /// Each row's words, and whether it is the highlighted one.
    #[must_use]
    pub fn rows(&self) -> Vec<(String, bool)> {
        let Some((_, fixes)) = &self.list else {
            return Vec::new();
        };
        let add = tr!("Add “{word}” to my words", word = fixes.word);
        let words = fixes.words.iter().map(ToString::to_string);
        words
            .chain([add])
            .enumerate()
            .map(|(index, row)| (row, index == self.selected))
            .collect()
    }

    /// The open list, one row per correction and one to add the word. Nothing while it is shut.
    #[must_use]
    pub fn view(&self, draft: Option<&DraftId>) -> Option<Element<'_, SpellingMsg>> {
        let (_, fixes) = self.list.as_ref().filter(|_| self.is_open(draft))?;
        let none = fixes.words.is_empty().then(|| {
            text(tr!("No corrections found"))
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed()
        });
        let rows = self
            .rows()
            .into_iter()
            .enumerate()
            .map(|(index, (row, highlighted))| {
                focusable_button(text(row), SpellingMsg::Pick(index))
                    .style(row_style(highlighted))
                    .width(Length::Fill)
                    .boxed()
            });
        Some(column(none.into_iter().chain(rows)).spacing(2).boxed())
    }
}

/// The misspelled words of a text: for each line, their bytes in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks(Arc<[Vec<Range<usize>>]>);

impl Marks {
    /// The marks of the bytes `misspelled` of `text`, which are in order.
    #[must_use]
    pub fn new(text: &str, misspelled: &[Range<usize>]) -> Self {
        if misspelled.is_empty() {
            return Self::default();
        }
        let mut start = 0_usize;
        let lines = text.split('\n').map(|line| {
            let end = start.saturating_add(line.len());
            let marks = misspelled
                .iter()
                .filter(|at| start <= at.start && at.end <= end)
                .map(|at| at.start.saturating_sub(start)..at.end.saturating_sub(start))
                .collect();
            start = end.saturating_add(1);
            marks
        });
        Self(lines.collect())
    }

    /// The bytes of `text`, which these are the marks of, that are marked.
    #[must_use]
    pub fn in_text(&self, text: &str) -> Vec<Range<usize>> {
        let mut start = 0_usize;
        let mut found = Vec::new();
        for (line, marks) in text.split('\n').zip(self.0.iter()) {
            found.extend(
                marks
                    .iter()
                    .map(|at| at.start.saturating_add(start)..at.end.saturating_add(start)),
            );
            start = start.saturating_add(line.len()).saturating_add(1);
        }
        found
    }
}

/// Hands iced's editor the marks of each line.
#[derive(Debug)]
pub struct Marker {
    marks: Marks,
    line: usize,
}

impl Parser for Marker {
    type Settings = Marks;
    type Output = ();
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, ())>;

    fn new(marks: &Marks) -> Self {
        Self {
            marks: marks.clone(),
            line: 0,
        }
    }

    fn update(&mut self, marks: &Marks) {
        self.marks = marks.clone();
        self.line = 0;
    }

    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
    }

    fn parse_line(&mut self, _line: &str) -> Self::Iterator<'_> {
        let marks = self.marks.0.get(self.line).cloned().unwrap_or_default();
        self.line = self.line.saturating_add(1);
        marks
            .into_iter()
            .map(|at| (at, ()))
            .collect::<Vec<_>>()
            .into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

/// How a misspelled word looks. iced's editor can colour a word but not underline it.
#[must_use]
pub fn mark((): (), theme: &Theme) -> Style {
    Style {
        color: Some(look::alarm(theme)),
        ..Style::default()
    }
}
