//! The settings screen, drawn from the core's pages.
//!
//! These are the same pages the Bevy GUI shows, and every row's control is one Tab reaches. A
//! closed screen is one button; an open one lists the pages and the chosen page's rows.

use iced::Widget as _;
use std::collections::HashMap;
use std::sync::Arc;

use iced::widget::{
    Column, Row as WidgetRow, Space, column, container, row, scrollable, text,
};
use iced::widget::text::Wrapping;
use iced::{Center, Element, Fill, Fit};
use photon_api::frontend::SettingsView;
use photon_api::settings::{Control, Edit, Page, PageGroup, Row, SettingsVm};
use photon_api::settings_search::find_settings;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::focusable_controls::{focusable_radio, focusable_toggler};
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;

/// The width of a row's value, and no more of the card.
const VALUE_WIDTH: f32 = 280.0;

/// What the settings screen reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsMsg {
    /// Open the screen, or close it.
    Toggle,
    /// Show the page with this id.
    Page(&'static str),
    /// Show the list of pages, where that takes turns with the page.
    Pages,
    /// Text typed into the search field.
    Search(String),
    /// Text typed into a number or text row, not yet sent.
    Draft {
        page: &'static str,
        row: &'static str,
        text: String,
    },
    /// Enter in a number or text row: send what was typed, a number only if it is in range.
    Submit {
        page: &'static str,
        row: &'static str,
    },
    /// An edit for the core to apply.
    Edit {
        page: &'static str,
        row: &'static str,
        edit: Edit,
    },
}

/// An edit the core should apply: page id, row id and what the user did.
pub type SettingEdit = (&'static str, &'static str, Edit);

/// The settings screen as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct SettingsArea {
    pages: Arc<[Page]>,
    open: bool,
    /// The page the user picked; the first page when `None` or gone.
    page: Option<&'static str>,
    /// What is typed in the search field.
    search: String,
    /// Text typed into number and text rows and not sent yet, by page and row id.
    drafts: HashMap<(&'static str, &'static str), String>,
    /// Why the last edit was not applied.
    failure: Option<String>,
    /// The text last sent to the core, by page and row id, put back if the core refuses it.
    sent: Option<((&'static str, &'static str), String)>,
}

impl SettingsView for SettingsArea {
    fn show_settings(&mut self, settings: &SettingsVm) {
        self.pages = Arc::clone(&settings.pages);
    }
}

impl SettingsArea {
    /// Applies a screen message, and returns the edit it asks the core for, if any.
    pub fn update(&mut self, message: SettingsMsg) -> Option<SettingEdit> {
        self.sent = None;
        match message {
            SettingsMsg::Toggle => {
                self.open = !self.open;
                self.search.clear();
                self.failure = None;
                None
            }
            SettingsMsg::Pages => {
                self.page = None;
                None
            }
            SettingsMsg::Page(page) => {
                self.page = Some(page);
                self.search.clear();
                self.failure = None;
                None
            }
            SettingsMsg::Search(typed) => {
                self.search = typed;
                None
            }
            SettingsMsg::Draft { page, row, text } => {
                self.drafts.insert((page, row), text);
                None
            }
            SettingsMsg::Submit { page, row } => self.submit(page, row),
            SettingsMsg::Edit { page, row, edit } => {
                self.failure = None;
                Some((page, row, edit))
            }
        }
    }

    /// Closes the screen, with nothing half typed left in it.
    pub fn close(&mut self) {
        self.open = false;
        self.search.clear();
        self.failure = None;
        self.drafts.clear();
    }

    /// Shows why the core did not apply the last edit.
    pub fn refused(&mut self, reason: String) {
        self.failure = Some(reason);
        if let Some((key, text)) = self.sent.take() {
            self.drafts.insert(key, text);
        }
    }

    fn submit(&mut self, page: &'static str, row: &'static str) -> Option<SettingEdit> {
        let typed = self.drafts.get(&(page, row))?;
        let found = self
            .pages
            .iter()
            .find(|candidate| candidate.info.id == page)
            .and_then(|found| found.rows.iter().find(|candidate| candidate.id == row))?;
        let (min, max) = match found.control {
            Control::Number { min, max, .. } => (min, max),
            Control::Text { .. } => {
                let text = self.drafts.remove(&(page, row))?;
                self.sent = Some(((page, row), text.clone()));
                self.failure = None;
                return Some((page, row, Edit::Text(text)));
            }
            _ => return None,
        };
        match typed.trim().parse::<i64>() {
            Ok(value) if (min..=max).contains(&value) => {
                self.sent = self
                    .drafts
                    .remove(&(page, row))
                    .map(|text| ((page, row), text));
                self.failure = None;
                Some((page, row, Edit::Number(value)))
            }
            _ => {
                self.failure = Some(tr!(
                    "{label}: enter a whole number from {min} to {max}",
                    label = found.label,
                    min = min,
                    max = max
                ));
                None
            }
        }
    }

    fn shown_page(&self) -> Option<&Page> {
        self.page
            .and_then(|id| self.pages.iter().find(|page| page.info.id == id))
            .or_else(|| self.pages.first())
    }

    /// Whether the screen is open, as a card over the window.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// The button that opens the screen: a gear and its name. It always holds its place, so
    /// nothing moves when a card opens over the window.
    #[must_use]
    pub fn opener(&self) -> Element<'_, Message> {
        focusable_button(
            row![
                icons::tinted(Icon::Settings, 15.0, look::quiet),
                text(tr!("Settings")).size(look::size::SMALL).style(look::quiet_text),
            ]
            .spacing(6)
            .align_y(Center),
            settings(SettingsMsg::Toggle),
        )
        .padding([4, 8])
        .style(look::ghost)
        .boxed()
    }

    /// The screen: the opener while closed; open, a card with the pages listed down the left
    /// and the chosen page's rows beside them, each row its words on the left and its control
    /// on the right.
    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        if !self.open {
            return self.opener();
        }
        let found = find_settings(&self.pages, &self.search);
        let shown = self.shown_page().filter(|_| found.is_none());
        // The close button comes first in the tree, so Tab reaches it before the pages.
        column![
            header(None),
            row![
                column![
                    self.search_field(),
                    self.page_list(shown.map(|page| page.info.id))
                ]
                .spacing(8)
                .width(NAV_WIDTH),
                container(Space::new().width(1).height(Fill)).style(look::hairline),
                self.page_rows(shown, found.as_deref(), false),
            ]
            .spacing(12)
            .height(Fill),
        ]
        .spacing(12)
        .width(CARD_WIDTH)
        .height(CARD_HEIGHT)
        .boxed()
    }

    /// The screen on a phone, open: the list of pages, or the one chosen, or what a search
    /// found.
    #[must_use]
    pub fn phone_view(&self) -> Element<'_, Message> {
        let found = find_settings(&self.pages, &self.search);
        let chosen = self.page.and_then(|_| self.shown_page()).filter(|_| found.is_none());
        let lines = column![header(chosen)].spacing(12).height(Fill);
        if chosen.is_some() {
            return lines.push(self.page_rows(chosen, None, true)).boxed();
        }
        let lines = lines.push(self.search_field());
        match &found {
            Some(found) => lines.push(self.page_rows(None, Some(found), true)),
            None => lines.push(self.page_list(None)),
        }
        .boxed()
    }

    fn search_field(&self) -> Element<'_, Message> {
        text_input(tr!("Search settings"), self.search.clone())
            .id(SEARCH_FIELD)
            .size(look::size::BODY)
            .on_input(|typed| settings(SettingsMsg::Search(typed)))
            .style(look::field)
            .boxed()
    }

    /// The names of the pages, with the one on show lit.
    fn page_list(&self, shown: Option<&str>) -> Element<'_, Message> {
        let mut list = Column::new().spacing(2).width(Fill);
        for group in PageGroup::ALL {
            let mut pages = self.pages.iter().filter(|page| page.info.group == group).peekable();
            if pages.peek().is_none() {
                continue;
            }
            let heading = text(tr(group.label()))
                .size(look::size::SMALL)
                .style(look::quiet_text);
            let above = if group == PageGroup::Account { 0 } else { 12 };
            let heading = container(heading).padding(iced::padding::all(4).left(10).top(above));
            list = list.push(heading.boxed());
            list = list.extend(pages.map(|page| page_name(page, shown == Some(page.info.id))));
        }
        scrollable(list)
            .spacing(look::space::BESIDE_BAR)
            .height(Fill)
            .boxed()
    }

    /// The rows of the `shown` page, or those a search `found`. In a `narrow` place each
    /// control goes under its words.
    fn page_rows<'a>(
        &'a self,
        shown: Option<&'a Page>,
        found: Option<&[(&'a Page, Vec<&'a Row>)]>,
        narrow: bool,
    ) -> Element<'a, Message> {
        let mut rows = Column::new().spacing(0).width(Fill);
        if let Some(failure) = &self.failure {
            rows = rows.push(
                text(failure.as_str())
                    .size(look::size::SMALL)
                    .style(look::alarm_text)
                    .boxed(),
            );
        }
        if let Some(page) = shown {
            for (index, line) in page.rows.iter().enumerate() {
                if index > 0 {
                    rows = rows.push(rule());
                }
                rows = rows.push(self.row(page.info.id, line, narrow));
            }
        }
        if let Some(found) = found {
            rows = self.found(rows, found, narrow);
        }
        if narrow {
            return scrollable(rows)
                .spacing(look::space::BESIDE_BAR)
                .height(Fill)
                .boxed();
        }
        scrollable(container(rows).padding([0, 16]))
            .height(Fill)
            .boxed()
    }

    /// `list` with the rows a search found below it, under the name of each one's page.
    fn found<'a>(
        &'a self,
        mut list: Column<Element<'a, Message>>,
        found: &[(&'a Page, Vec<&'a Row>)],
        narrow: bool,
    ) -> Column<Element<'a, Message>> {
        if found.is_empty() {
            return list.push(
                text(tr(NOTHING_FOUND))
                    .size(look::size::BODY)
                    .style(look::quiet_text)
                    .boxed(),
            );
        }
        for (page, rows) in found {
            list = list.push(
                container(
                    text(page.info.title)
                        .size(look::size::SMALL)
                        .style(look::quiet_text),
                )
                .padding([8, 0])
                .boxed(),
            );
            for line in rows {
                list = list.push(rule()).push(self.row(page.info.id, line, narrow));
            }
        }
        list
    }

    /// The field of row `line`, showing `value` until something is typed, sent with Enter.
    fn field<'a>(
        &'a self,
        page: &'static str,
        line: &'a Row,
        value: String,
        placeholder: &'a str,
        width: f32,
    ) -> Element<'a, Message> {
        let id = line.id;
        let shown = self
            .drafts
            .get(&(page, id))
            .cloned()
            .unwrap_or(value);
        text_input(placeholder, shown)
            .on_input(move |text| {
                settings(SettingsMsg::Draft {
                    page,
                    row: id,
                    text,
                })
            })
            .on_submit(settings(SettingsMsg::Submit { page, row: id }))
            .width(width)
            .style(look::field)
            .named(line.label.as_str())
            .boxed()
    }

    fn row<'a>(
        &'a self,
        page: &'static str,
        line: &'a Row,
        narrow: bool,
    ) -> Element<'a, Message> {
        let id = line.id;
        let edit = move |edit| {
            settings(SettingsMsg::Edit {
                page,
                row: id,
                edit,
            })
        };
        let mut words = Column::new()
            .spacing(2)
            .width(Fill)
            .push(text(line.label.as_str()).size(look::size::BODY).style(look::main_text).boxed());
        if let Some(hint) = &line.hint {
            words = words.push(
                text(hint.as_str())
                    .size(look::size::SMALL)
                    .style(look::faint_text)
                    .boxed(),
            );
        }
        let mut controls = WidgetRow::new().spacing(8).align_y(Center);
        match &line.control {
            Control::Toggle(on) => {
                controls = controls.push(focusable_toggler(line.label.as_str(), *on, move |on| {
                    edit(Edit::Toggle(on))
                }));
            }
            Control::Choice { options, selected } => {
                for (index, option) in options.iter().enumerate() {
                    controls = controls.push(focusable_radio(
                        option.as_str(),
                        index,
                        Some(*selected),
                        move |index| edit(Edit::Choose(index)),
                    ));
                }
            }
            Control::Number { value, .. } => {
                controls = controls.push(self.field(page, line, value.to_string(), "", 120.0));
            }
            Control::Text { value, placeholder } => {
                controls = controls.push(self.field(page, line, value.clone(), placeholder, 240.0));
            }
            Control::Value(value) => {
                // A long one takes more lines, or it would push the buttons out of the card.
                let value = text(value.as_str())
                    .size(look::size::BODY)
                    .style(look::quiet_text)
                    .wrapping(Wrapping::WordOrGlyph);
                controls = controls.push(container(value).width(Fit.max(VALUE_WIDTH)).boxed());
            }
            Control::None => {}
        }
        for action in &line.actions {
            controls = controls.push(
                focusable_button(
                    text(action.label.as_str()).size(look::size::SMALL),
                    edit(Edit::Action(action.id)),
                )
                // Many rows have a "Manage…", so a screen reader says which this is.
                .named(format!("{}, {}", action.label, line.label))
                .padding([4, 10])
                .boxed(),
            );
        }
        // A choice's options are too wide to sit beside its words: they go under them. On a
        // phone only a switch is not.
        let wide = matches!(line.control, Control::Choice { .. })
            || (narrow && !(matches!(line.control, Control::Toggle(_)) && line.actions.is_empty()));
        if wide {
            return column![words, controls.spacing(14).wrap().vertical_spacing(8)]
                .spacing(8)
                .padding([10, 0])
                .boxed();
        }
        row![words, controls]
            .spacing(16)
            .padding([10, 0])
            .align_y(Center)
            .boxed()
    }
}

/// The screen's name and the button that closes it. With `page`, the way back to the list of
/// pages and that page's name instead.
fn header(page: Option<&Page>) -> Element<'_, Message> {
    let name = page.map_or_else(|| tr!("Settings"), |page| page.info.title);
    let back = page.map(|_| {
        focusable_button(
            text(tr!("All settings")).size(look::size::SMALL),
            settings(SettingsMsg::Pages),
        )
        .padding([4, 10])
        .style(look::ghost)
        .boxed()
    });
    WidgetRow::new()
        .extend(back)
        .push(text(name).size(look::size::TITLE).style(look::main_text).boxed())
        .push(Space::new().width(Fill).boxed())
        .push(
            focusable_button(
                text(tr!("Close settings")).size(look::size::SMALL),
                settings(SettingsMsg::Toggle),
            )
            .padding([4, 10])
            .style(look::ghost)
            .boxed(),
        )
        .align_y(Center)
        .boxed()
}

/// The id iced knows the search field by.
pub const SEARCH_FIELD: &str = "settings.search";
/// Shown when no setting has the words typed.
pub const NOTHING_FOUND: &str = "No setting has those words.";

/// A hairline between two rows.
fn rule<'a>() -> Element<'a, Message> {
    container(Space::new().width(Fill).height(1))
        .style(look::hairline)
        .boxed()
}

/// One page's name in the list, lit while it is `on_show`.
fn page_name<'a>(page: &'a Page, on_show: bool) -> Element<'a, Message> {
    focusable_button(
        text(page.info.title).size(look::size::BODY),
        settings(SettingsMsg::Page(page.info.id)),
    )
    .width(Fill)
    .padding([6, 10])
    .style(if on_show { look::selected_row } else { look::plain_row })
    .boxed()
}

/// The open screen's card: as large as the window lets it be, up to a line of words that is
/// still easy to read.
const CARD_WIDTH: f32 = 1000.0;
const CARD_HEIGHT: f32 = 760.0;
/// Its list of pages.
const NAV_WIDTH: f32 = 190.0;

const fn settings(message: SettingsMsg) -> Message {
    Message::Settings(message)
}
