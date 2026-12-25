//! The sync-lost banner: one line above the chat while sync is lost (parity row 6, T036).
//!
//! The area holds the line to show. Nothing feeds it yet: the core's sync status view-model
//! is T012, which this crate may not add, so the shell calls [`BannerArea::show`] once that
//! lands.

use iced::Element;
use iced::Widget as _;
use iced::widget::{Space, text};

use crate::shell::Message;

/// The banner as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct BannerArea {
    line: Option<String>,
}

impl BannerArea {
    /// Show `line`, or hide the banner when it is `None`.
    pub fn show(&mut self, line: Option<String>) {
        self.line = line;
    }

    /// Whether a line is showing.
    #[must_use]
    pub const fn is_shown(&self) -> bool {
        self.line.is_some()
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        self.line
            .as_deref()
            .map_or_else(
                || Space::new().boxed(),
                |line| {
                    iced::widget::container(text(line).size(crate::look::size::SMALL))
                        .padding([6, 12])
                        .width(iced::Fill)
                        .style(|theme: &iced::Theme| iced::widget::container::Style {
                            text_color: Some(crate::look::main(theme)),
                            background: Some(iced::Background::Color(iced::Color {
                                a: 0.22,
                                ..crate::look::alarm(theme)
                            })),
                            border: iced::Border::default().rounded(crate::look::radius::CONTROL),
                            ..iced::widget::container::Style::default()
                        })
                        .boxed()
                },
            )
    }
}
