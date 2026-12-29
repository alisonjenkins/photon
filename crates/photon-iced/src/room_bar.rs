//! The buttons on the line over the chat: calls, the search, and the pages about the room.
//!
//! In a narrow chat the ones used least are in a menu behind "⋯", so that the room's name keeps
//! its place.

use iced::Center;
use iced::Element;
use iced::Widget as _;
use iced::widget::Row;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use iced::widget::text::Wrapping;
use iced::widget::tooltip::Position;
use photon_api::keymap::Action;
use photon_api::keymap::KeymapVm;
use photon_api::ringing::CallKind;
use photon_text::tr;

use crate::call_bar::CallBarMsg;
use crate::icons::Icon;
use crate::look;
use crate::menu;
use crate::menu::Menu;
use crate::planned_calls::PLAN;
use crate::planned_calls::PlannedCallMsg;
use crate::room_list::pill_style;
use crate::shell::Message;
use crate::tool;

/// One of the buttons.
#[derive(Debug, Clone)]
pub struct Tool {
    icon: Icon,
    name: String,
    press: Message,
    /// The action whose shortcut does the same.
    action: Option<Action>,
    /// What stands beside the icon, such as how many threads are not read.
    count: Option<String>,
    /// In the menu while the chat is narrow.
    folds: bool,
}

impl Tool {
    /// The button that shows `icon`, is called `name` and does `press`.
    #[must_use]
    pub fn new(icon: Icon, name: impl Into<String>, press: Message) -> Self {
        Self {
            icon,
            name: name.into(),
            press,
            action: None,
            count: None,
            folds: true,
        }
    }

    /// Stays on the line in a narrow chat too.
    #[must_use]
    pub const fn stays(mut self) -> Self {
        self.folds = false;
        self
    }

    /// `action` does the same: its shortcut stands in the tip.
    #[must_use]
    pub const fn with_action(mut self, action: Action) -> Self {
        self.action = Some(action);
        self
    }

    /// Shows `count` beside the icon.
    #[must_use]
    pub fn with_count(mut self, count: Option<String>) -> Self {
        self.count = count;
        self
    }

    fn drawn<'a>(self, keys: &KeymapVm) -> Element<'a, Message> {
        let tip = self
            .action
            .map_or_else(|| self.name.clone(), |action| keys.with_keys(&self.name, action));
        let button = tool::tool(self.icon, self.name, self.press);
        let button = match self.count {
            Some(count) => row![button, badge(count)].align_y(Center).boxed(),
            None => button.boxed(),
        };
        tool::tip(button, tip, Position::Bottom)
    }
}

/// `count` in a small pill.
fn badge<'a>(count: String) -> Element<'a, Message> {
    container(
        text(count)
            .size(look::size::CAPTION)
            .wrapping(Wrapping::None),
    )
    .padding([1, 6])
    .style(|theme| pill_style(theme, false))
    .boxed()
}

/// The buttons that start a call or plan one.
#[must_use]
pub fn calls() -> [Tool; 3] {
    let start = |kind| Message::CallBar(CallBarMsg::Start(kind));
    [
        Tool::new(Icon::Phone, tr!("Voice call"), start(CallKind::Voice)).stays(),
        Tool::new(Icon::Video, tr!("Video call"), start(CallKind::Video)).stays(),
        Tool::new(
            Icon::Calendar,
            photon_text::tr(PLAN),
            Message::PlannedCall(PlannedCallMsg::Open),
        ),
    ]
}

/// `tools` in a line: all of them where it is `wide`, else the rest in the menu that is `open`
/// or not.
#[must_use]
pub fn line<'a>(
    tools: Vec<Tool>,
    wide: bool,
    open: Option<Menu>,
    keys: &KeymapVm,
) -> Element<'a, Message> {
    let (folded, shown): (Vec<_>, Vec<_>) = tools
        .into_iter()
        .partition(|tool| tool.folds && !wide);
    let menu = (!folded.is_empty()).then(|| {
        menu::under(Menu::Room, open, Icon::Ellipsis, tr!("More"), || {
            let lines = folded.into_iter();
            lines
                .map(|tool| menu::line(tool.icon, tool.name, tool.press))
                .collect()
        })
    });
    Row::with_children(shown.into_iter().map(|tool| tool.drawn(keys)))
        .extend(menu)
        .spacing(tool::BETWEEN)
        .align_y(Center)
        .boxed()
}
