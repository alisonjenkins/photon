//! The settings screen, drawn from the core's pages.
//!
//! These are the same pages the Bevy GUI shows, and every row's control is one Tab reaches. A
//! closed screen is one button; an open one lists the pages and the chosen page's rows.

use iced::Widget as _;
use std::collections::HashMap;
use std::sync::Arc;

use iced::widget::{Column, Row as WidgetRow, column, scrollable, text, text_input};
use iced::{Element, Fill};
use photon_api::frontend::SettingsView;
use photon_api::settings::{Control, Edit, Page, Row, SettingsVm};

use crate::focusable_button::focusable_button;
use crate::focusable_controls::{focusable_radio, focusable_toggler};
use crate::shell::Message;

/// What the settings screen reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsMsg {
    /// Open the screen, or close it.
    Toggle,
    /// Show the page with this id.
    Page(&'static str),
    /// Text typed into a number row, not yet sent.
    Draft {
        page: &'static str,
        row: &'static str,
        text: String,
    },
    /// Enter in a number row: send what was typed if it is in range.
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
    /// Text typed into number rows and not sent yet, by page and row id.
    drafts: HashMap<(&'static str, &'static str), String>,
    /// Why the last edit was not applied.
    failure: Option<String>,
    /// The number text last sent to the core, by page and row id, put back if the core refuses it.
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
                self.failure = None;
                None
            }
            SettingsMsg::Page(page) => {
                self.page = Some(page);
                self.failure = None;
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
        let Control::Number { min, max, .. } = found.control else {
            return None;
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
                self.failure = Some(format!(
                    "{}: enter a whole number from {min} to {max}",
                    found.label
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

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        if !self.open {
            return focusable_button(
                text("Settings").size(crate::look::size::SMALL),
                settings(SettingsMsg::Toggle),
            )
            .padding([4, 10])
            .style(crate::look::secondary)
            .boxed();
        }
        let shown = self.shown_page();
        let tabs = self
            .pages
            .iter()
            .fold(WidgetRow::new().spacing(8), |tabs, page| {
                tabs.push(focusable_radio(
                    page.info.title,
                    page.info.id,
                    shown.map(|page| page.info.id),
                    |id| settings(SettingsMsg::Page(id)),
                ))
            });
        let mut screen = column![
            focusable_button(text("Close settings"), settings(SettingsMsg::Toggle)),
            tabs,
        ]
        .spacing(8);
        if let Some(failure) = &self.failure {
            screen = screen.push(text(failure.as_str()).boxed());
        }
        if let Some(page) = shown {
            for line in &page.rows {
                screen = screen.push(self.row(page.info.id, line));
            }
        }
        scrollable(screen).boxed()
    }

    fn row<'a>(&'a self, page: &'static str, line: &'a Row) -> Element<'a, Message> {
        let id = line.id;
        let edit = move |edit| {
            settings(SettingsMsg::Edit {
                page,
                row: id,
                edit,
            })
        };
        let mut main = WidgetRow::new().spacing(8);
        match &line.control {
            Control::Toggle(on) => {
                main = main.push(focusable_toggler(line.label.as_str(), *on, move |on| {
                    edit(Edit::Toggle(on))
                }));
            }
            Control::Choice { options, selected } => {
                main = main.push(text(line.label.as_str()).boxed());
                for (index, option) in options.iter().enumerate() {
                    main = main.push(focusable_radio(
                        option.as_str(),
                        index,
                        Some(*selected),
                        move |index| edit(Edit::Choose(index)),
                    ));
                }
            }
            Control::Number { value, .. } => {
                let shown = self
                    .drafts
                    .get(&(page, id))
                    .cloned()
                    .unwrap_or_else(|| value.to_string());
                main = main.push(text(line.label.as_str()).boxed()).push(
                    text_input("", shown)
                        .on_input(move |text| {
                            settings(SettingsMsg::Draft {
                                page,
                                row: id,
                                text,
                            })
                        })
                        .on_submit(settings(SettingsMsg::Submit { page, row: id }))
                        .width(120)
                        .boxed(),
                );
            }
            Control::Value(value) => {
                main = main
                    .push(text(line.label.as_str()).boxed())
                    .push(text(value.as_str()).boxed());
            }
            Control::None => main = main.push(text(line.label.as_str()).boxed()),
        }
        for action in &line.actions {
            main = main.push(
                focusable_button(text(action.label.as_str()), edit(Edit::Action(action.id)))
                    .boxed(),
            );
        }
        let mut lines = Column::new().push(main.width(Fill).boxed());
        if let Some(hint) = &line.hint {
            lines = lines.push(text(hint.as_str()).size(12).boxed());
        }
        lines.boxed()
    }
}

const fn settings(message: SettingsMsg) -> Message {
    Message::Settings(message)
}
