//! The emoji picker card: every emoji, searchable, to react to a message with (spec 017 T041).
//!
//! The "+" in a message's action bar opens it over the timeline with its search field
//! focused. With nothing typed it shows the recently used emoji (which the core keeps) and one
//! category at a time, picked with the tabs along the top; typing shows what the core's search
//! matches instead, best first. Enter in the search field reacts with the first emoji shown, a
//! press on an emoji reacts with it, and both close the card; Escape, Close or a click outside
//! close it without reacting. A search can be reacted with as it is, a text in place of an
//! emoji; that takes its own button, so a misspelt name and Enter send nothing. Every tab and emoji is a focusable button, so Tab reaches them.
//!
//! What the grid lists comes from the core ([`EmojiApi`](photon_api::emoji::EmojiApi)); this
//! area only lays it out. Showing one category at a time keeps the card to a few hundred
//! buttons at most, where Bevy instead draws only the rows in view.

use std::sync::Arc;

use iced::Widget as _;
use iced::alignment::Horizontal::Center;
use iced::widget::{Column, Row, Space, Text, button, container, row, scrollable, text};
use iced::Element;
use iced::Fill;
use photon_api::EventId;
use photon_api::emoji::{EmojiCell, EmojiRun, EmojiSection, EmojiVm};
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// The id of the picker's search field, which takes the keyboard when the card opens.
pub const SEARCH_ID: &str = "emoji_picker.search";
/// The card's title.
pub const PICKER_TITLE: &str = "React with an emoji";
/// What the search field says while empty.
pub const SEARCH_HINT: &str = "Search emoji";
/// The button that closes the card without reacting.
pub const CLOSE: &str = "Close";
/// What the card says when a search matches nothing.
pub const NO_MATCHES: &str = "No emoji match.";
/// Emoji in each row of the grid.
pub const COLUMNS: usize = 8;
/// Room above and below a tab's or an emoji's glyph, and none at the sides, so ten tabs or
/// eight emoji fit across the card.
const CELL_PADDING: [u16; 2] = [4, 0];

/// Something on the picker card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmojiPickerMsg {
    /// The search field now says this.
    Query(String),
    /// Enter in the search field: react with the first emoji shown.
    Submit,
    /// Show this category.
    Tab(EmojiSection),
    /// React with this emoji.
    Pick(&'static str),
    /// React with the text searched for.
    PickText(Arc<str>),
    /// Close the card without reacting.
    Close,
}

/// What the shell does for the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerRequest {
    /// Ask the core what `query` finds and [`show`](EmojiPickerArea::show) it.
    Search(String),
    /// React to `event` with `glyph`, which was picked; the card has closed.
    React { event: EventId, glyph: Arc<str> },
}

/// The open card: the message it reacts to, what is typed, the tab, and what the core listed.
#[derive(Debug)]
struct Open {
    event: EventId,
    query: String,
    tab: EmojiSection,
    vm: EmojiVm,
}

/// The emoji picker, closed until a message's "+" opens it.
#[derive(Debug, Default)]
pub struct EmojiPickerArea {
    open: Option<Open>,
}

impl EmojiPickerArea {
    /// Open the card to react to `event`, listing `vm`: what the core gives for no query.
    pub fn open(&mut self, event: EventId, vm: EmojiVm) {
        let tab = first_tab(&vm);
        self.open = Some(Open {
            event,
            query: String::new(),
            tab,
            vm,
        });
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Close the card without reacting.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// Show what the core listed for the query typed.
    pub fn show(&mut self, vm: EmojiVm) {
        if let Some(open) = &mut self.open {
            if open.query.trim().is_empty() && open.tab == EmojiSection::Recent {
                open.tab = first_tab(&vm);
            }
            open.vm = vm;
        }
    }

    /// Act on a message of the card. A search or a pick is handed back for the shell.
    pub fn update(&mut self, message: EmojiPickerMsg) -> Option<PickerRequest> {
        let open = self.open.as_mut()?;
        match message {
            EmojiPickerMsg::Query(query) => {
                open.query.clone_from(&query);
                Some(PickerRequest::Search(query))
            }
            EmojiPickerMsg::Tab(tab) => {
                open.tab = tab;
                None
            }
            EmojiPickerMsg::Submit => {
                let glyph = shown(open).into_iter().flat_map(|(_, cells)| cells).next()?.glyph;
                self.pick(glyph.into())
            }
            EmojiPickerMsg::Pick(glyph) => self.pick(glyph.into()),
            EmojiPickerMsg::PickText(text) => self.pick(text),
            EmojiPickerMsg::Close => {
                self.open = None;
                None
            }
        }
    }

    fn pick(&mut self, glyph: Arc<str>) -> Option<PickerRequest> {
        let open = self.open.take()?;
        Some(PickerRequest::React {
            event: open.event,
            glyph,
        })
    }

    /// The card, while open.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let open = self.open.as_ref()?;
        let search = text_input(tr(SEARCH_HINT), &open.query)
            .id(SEARCH_ID)
            .on_input(|query| Message::EmojiPicker(EmojiPickerMsg::Query(query)))
            .on_submit(Message::EmojiPicker(EmojiPickerMsg::Submit));
        let mut card = Column::<Element<'_, Message>>::new()
            .spacing(8)
            .width(360)
            .push(text(tr(PICKER_TITLE)).size(18).boxed())
            .push(search.boxed());
        if open.query.trim().is_empty() {
            card = card.push(tabs(open.tab).boxed());
        }
        let mut grid = Column::<Element<'_, Message>>::new().spacing(4);
        let runs = shown(open);
        if runs.iter().all(|(_, cells)| cells.is_empty()) {
            grid = grid.push(text(tr(NO_MATCHES)).size(12).boxed());
        }
        for (section, cells) in runs {
            if cells.is_empty() {
                continue;
            }
            if section.has_header() {
                grid = grid.push(text(section.title()).size(12).boxed());
            }
            for chunk in cells.chunks(COLUMNS) {
                grid = grid.push(emoji_row(chunk).boxed());
            }
        }
        if let Some(words) = &open.vm.text {
            let react = Message::EmojiPicker(EmojiPickerMsg::PickText(Arc::clone(words)));
            card = card.push(
                focusable_button(text(react_with(words)), react)
                    .style(crate::look::secondary)
                    .boxed(),
            );
        }
        card = card
            .push(scrollable(grid).height(280).boxed())
            .push(
                focusable_button(text(tr(CLOSE)), Message::EmojiPicker(EmojiPickerMsg::Close))
                    .style(crate::look::secondary)
                    .boxed(),
            );
        Some(
            container(card)
                .padding(16)
                .style(container::rounded_box)
                .boxed(),
        )
    }
}

/// The button that reacts with the text searched for, such as "React with “lgtm”".
#[must_use]
pub fn react_with(words: &str) -> String {
    tr!("React with “{words}”", words = words)
}

/// The tab a card opens on: the recent emoji when there are any, otherwise the first category.
fn first_tab(vm: &EmojiVm) -> EmojiSection {
    let recent = vm
        .runs
        .iter()
        .any(|run| run.section == EmojiSection::Recent && run.len > 0);
    if recent {
        EmojiSection::Recent
    } else {
        EmojiSection::Smileys
    }
}

/// What the grid shows, run by run: a search's matches, or the recent emoji and the open tab.
fn shown(open: &Open) -> Vec<(EmojiSection, &[EmojiCell])> {
    let searching = !open.query.trim().is_empty();
    open.vm
        .runs
        .iter()
        .filter(|run| {
            if searching {
                run.section == EmojiSection::Matches
            } else {
                run.section == open.tab
            }
        })
        .map(|run| (run.section, cells(&open.vm, run)))
        .collect()
}

/// The cells of `run`, or none when it does not lie on the results.
fn cells<'a>(vm: &'a EmojiVm, run: &EmojiRun) -> &'a [EmojiCell] {
    run.start
        .checked_add(run.len)
        .and_then(|end| vm.results.get(run.start..end))
        .unwrap_or_default()
}

/// A tab for each section, the open one marked.
fn tabs<'a>(open: EmojiSection) -> Row<Element<'a, Message>> {
    EmojiSection::TABS
        .iter()
        .fold(Row::new().spacing(2), |tabs, &tab| {
            let style = if tab == open {
                crate::look::selected_row
            } else {
                button::text
            };
            tabs.push(
                focusable_button(
                    centred(text(tab.icon()).size(16)),
                    Message::EmojiPicker(EmojiPickerMsg::Tab(tab)),
                )
                .named(tab.title())
                .padding(CELL_PADDING)
                .width(Fill)
                .style(style)
                .boxed(),
            )
        })
}

/// One row of the grid: each emoji a button that reacts with it. A short last row keeps the
/// same cell width by filling the rest with space.
fn emoji_row<'a>(cells: &[EmojiCell]) -> Row<Element<'a, Message>> {
    let line = cells.iter().fold(row![].spacing(2), |line, cell| {
        line.push(
            focusable_button(
                centred(text(cell.glyph).size(20)),
                Message::EmojiPicker(EmojiPickerMsg::Pick(cell.glyph)),
            )
            .named(cell.name)
            .padding(CELL_PADDING)
            .width(Fill)
            .style(button::text)
            .boxed(),
        )
    });
    (cells.len()..COLUMNS).fold(line, |line, _| line.push(Space::new().width(Fill).boxed()))
}

/// A glyph centred in its cell. Tabs and emoji share the card's width evenly, so how wide a
/// glyph draws (which depends on the emoji font installed) cannot push one off the card.
fn centred(glyph: Text<'_>) -> Text<'_> {
    glyph.width(Fill).align_x(Center)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::indexing_slicing, clippy::arithmetic_side_effects)]

    use iced_test::simulator;

    use super::*;

    fn cell(glyph: &'static str, category: EmojiSection) -> EmojiCell {
        EmojiCell {
            glyph,
            name: "emoji",
            shortcode: None,
            category,
        }
    }

    /// A blank-query listing: `recent`, then two smileys and one flag.
    fn browsed(recent: &[&'static str]) -> EmojiVm {
        let mut results: Vec<EmojiCell> = recent
            .iter()
            .map(|glyph| cell(glyph, EmojiSection::Smileys))
            .collect();
        let at = results.len();
        results.extend([
            cell("😀", EmojiSection::Smileys),
            cell("😂", EmojiSection::Smileys),
            cell("🇬🇧", EmojiSection::Flags),
        ]);
        EmojiVm {
            text: None,
            results: results.into(),
            runs: Arc::from([
                EmojiRun {
                    section: EmojiSection::Recent,
                    start: 0,
                    len: at,
                },
                EmojiRun {
                    section: EmojiSection::Smileys,
                    start: at,
                    len: 2,
                },
                EmojiRun {
                    section: EmojiSection::Flags,
                    start: at + 2,
                    len: 1,
                },
            ]),
        }
    }

    fn matched(glyphs: &[&'static str]) -> EmojiVm {
        EmojiVm {
            text: None,
            results: glyphs
                .iter()
                .map(|glyph| cell(glyph, EmojiSection::Objects))
                .collect(),
            runs: Arc::from([EmojiRun {
                section: EmojiSection::Matches,
                start: 0,
                len: glyphs.len(),
            }]),
        }
    }

    fn opened(recent: &[&'static str]) -> EmojiPickerArea {
        let mut area = EmojiPickerArea::default();
        area.open(EventId::new("$e1"), browsed(recent));
        area
    }

    fn shows(area: &EmojiPickerArea, label: &str) -> bool {
        simulator(area.card().expect("open")).find(label).is_ok()
    }

    fn click(area: &EmojiPickerArea, label: &str) -> Vec<Message> {
        let mut ui = simulator(area.card().expect("open"));
        ui.click(label).expect("something to click");
        ui.into_messages().collect()
    }

    #[test]
    fn a_closed_picker_draws_nothing_and_ignores_messages() {
        let mut area = EmojiPickerArea::default();
        assert!(!area.is_open());
        assert!(area.card().is_none());
        assert_eq!(area.update(EmojiPickerMsg::Pick("😀")), None);
    }

    #[test]
    fn with_no_recent_emoji_the_card_opens_on_the_first_category() {
        let area = opened(&[]);
        assert!(shows(&area, PICKER_TITLE));
        assert!(shows(&area, "Smileys & emotion"));
        assert!(shows(&area, "😂"));
        assert!(!shows(&area, "🇬🇧"), "only the open tab's category shows");
        assert!(!shows(&area, "Recently used"));
    }

    #[test]
    fn with_recent_emoji_the_card_opens_on_them() {
        let area = opened(&["🎉"]);
        assert!(shows(&area, "Recently used"));
        assert!(shows(&area, "🎉"));
        assert!(!shows(&area, "😂"));
    }

    #[test]
    fn pressing_a_tab_switches_the_grid_to_it() {
        let mut area = opened(&[]);
        let tab = EmojiPickerMsg::Tab(EmojiSection::Flags);
        assert_eq!(
            click(&area, EmojiSection::Flags.icon()),
            vec![Message::EmojiPicker(tab.clone())]
        );
        assert_eq!(area.update(tab), None);
        assert!(shows(&area, "Flags"));
        assert!(shows(&area, "🇬🇧"));
        assert!(!shows(&area, "😂"));
    }

    #[test]
    fn every_tab_and_a_full_row_of_emoji_fit_inside_the_card() {
        let row = ["😃", "😄", "😁", "😆", "😅", "🤣", "🙂", "😉"];
        assert_eq!(row.len(), COLUMNS);
        let area = opened(&row);
        let card = area.card().expect("open");
        let mut ui = simulator(card);
        let labels = EmojiSection::TABS
            .iter()
            .map(|tab| tab.icon())
            .chain([row[0], row[COLUMNS - 1]]);
        for label in labels {
            let found = ui.find(label).expect("drawn");
            let visible = found.visible_bounds().expect("not clipped away");
            assert!(
                visible.width > 0.0 && found.bounds().width - visible.width < 0.5,
                "{label} is cut off: {:?} of {:?}",
                visible,
                found.bounds()
            );
        }
    }

    #[test]
    fn typing_asks_the_core_and_shows_its_matches_without_tabs() {
        let mut area = opened(&[]);
        assert_eq!(
            area.update(EmojiPickerMsg::Query("bulb".to_owned())),
            Some(PickerRequest::Search("bulb".to_owned()))
        );
        area.show(matched(&["💡"]));
        assert!(shows(&area, "💡"));
        assert!(!shows(&area, "Matches"), "matches have no header");
        assert!(
            !shows(&area, EmojiSection::Flags.icon()),
            "no tabs while searching"
        );
    }

    #[test]
    fn a_search_that_matches_nothing_says_so() {
        let mut area = opened(&[]);
        let _ = area.update(EmojiPickerMsg::Query("zzz".to_owned()));
        area.show(matched(&[]));
        assert!(shows(&area, NO_MATCHES));
    }

    #[test]
    fn pressing_an_emoji_reacts_with_it_and_closes() {
        let mut area = opened(&[]);
        let pick = EmojiPickerMsg::Pick("😂");
        assert_eq!(click(&area, "😂"), vec![Message::EmojiPicker(pick.clone())]);
        assert_eq!(
            area.update(pick),
            Some(PickerRequest::React {
                event: EventId::new("$e1"),
                glyph: "😂".into()
            })
        );
        assert!(!area.is_open());
    }

    #[test]
    fn enter_reacts_with_the_first_emoji_shown() {
        let mut area = opened(&[]);
        let _ = area.update(EmojiPickerMsg::Query("bulb".to_owned()));
        area.show(matched(&["💡", "🔦"]));
        assert_eq!(
            area.update(EmojiPickerMsg::Submit),
            Some(PickerRequest::React {
                event: EventId::new("$e1"),
                glyph: "💡".into()
            })
        );
        assert!(!area.is_open());
    }

    #[test]
    fn enter_with_nothing_shown_keeps_the_card_open() {
        let mut area = opened(&[]);
        let _ = area.update(EmojiPickerMsg::Query("zzz".to_owned()));
        area.show(matched(&[]));
        assert_eq!(area.update(EmojiPickerMsg::Submit), None);
        assert!(area.is_open());
    }

    #[test]
    fn close_closes_without_reacting() {
        let mut area = opened(&[]);
        assert_eq!(
            click(&area, CLOSE),
            vec![Message::EmojiPicker(EmojiPickerMsg::Close)]
        );
        assert_eq!(area.update(EmojiPickerMsg::Close), None);
        assert!(!area.is_open());
    }

    #[test]
    fn clearing_the_search_goes_back_to_the_tabs() {
        let mut area = opened(&[]);
        let _ = area.update(EmojiPickerMsg::Query("bulb".to_owned()));
        area.show(matched(&["💡"]));
        let _ = area.update(EmojiPickerMsg::Query(String::new()));
        area.show(browsed(&[]));
        assert!(shows(&area, "😂"));
        assert!(shows(&area, EmojiSection::Flags.icon()));
    }

    #[test]
    fn coming_back_from_a_search_keeps_the_tab_that_was_open() {
        let mut area = opened(&[]);
        let _ = area.update(EmojiPickerMsg::Tab(EmojiSection::Flags));
        let _ = area.update(EmojiPickerMsg::Query("bulb".to_owned()));
        area.show(matched(&["💡"]));
        let _ = area.update(EmojiPickerMsg::Query(String::new()));
        area.show(browsed(&["🎉"]));
        assert!(shows(&area, "🇬🇧"), "the flags tab was left");
        assert!(!shows(&area, "Recently used"));
    }

    #[test]
    fn the_recent_tab_with_nothing_recent_falls_back_to_the_first_category() {
        let mut area = opened(&["🎉"]);
        area.show(browsed(&[]));
        assert!(shows(&area, "😂"), "an empty recent tab stayed open");
    }

    #[test]
    fn a_long_category_wraps_into_rows_of_columns() {
        let glyphs = ["🙂", "😁", "😂", "🤣", "😃", "😄", "😅", "😆", "😉"];
        assert_eq!(glyphs.len(), COLUMNS + 1);
        let mut area = EmojiPickerArea::default();
        area.open(
            EventId::new("$e1"),
            EmojiVm {
                text: None,
                results: glyphs
                    .iter()
                    .map(|glyph| cell(glyph, EmojiSection::Smileys))
                    .collect(),
                runs: Arc::from([EmojiRun {
                    section: EmojiSection::Smileys,
                    start: 0,
                    len: glyphs.len(),
                }]),
            },
        );
        let mut ui = simulator(area.card().expect("open"));
        let first = ui.find("🙂").expect("first");
        let ninth = ui.find("😉").expect("ninth");
        assert!(
            ninth.bounds().y > first.bounds().y,
            "the ninth emoji starts a new row"
        );
    }
}
