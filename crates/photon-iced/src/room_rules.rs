//! What each role may do in the room, in the room panel.
//!
//! One button opens the list of actions, each with who may do it. An action this account can
//! change is a button that opens the roles under it.

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::text;
use photon_api::edit_room::RoomEdit;
use photon_api::room_info::RoomInfoVm;
use photon_api::room_rules::Needs;
use photon_api::room_rules::RoomAction;
use photon_api::room_rules::RoomRule;
use photon_api::room_rules::at_least;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::panel_row::opening_row;
use crate::room_info::RoomInfoMsg;
use crate::shell::Message;

/// Something about what each role may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RulesMsg {
    /// Open the list, or close it.
    Toggle,
    /// Open this action's roles, or close them.
    Action(RoomAction),
    /// Save this.
    Pick(RoomEdit),
}

/// The list of actions, and which one's roles are open.
#[derive(Debug, Default)]
pub struct RulesArea {
    shown: bool,
    open: Option<RoomAction>,
}

impl RulesArea {
    /// Take `message`; the change to save now, if it is one.
    pub fn update(&mut self, message: RulesMsg) -> Option<RoomEdit> {
        match message {
            RulesMsg::Toggle => {
                self.shown = !self.shown;
                self.open = None;
                None
            }
            RulesMsg::Action(action) => {
                self.open = (self.open != Some(action)).then_some(action);
                None
            }
            RulesMsg::Pick(edit) => {
                self.open = None;
                Some(edit)
            }
        }
    }

    /// The button that opens the list.
    #[must_use]
    pub fn opener(&self) -> Element<'static, Message> {
        let words = tr!("What each role may do");
        opening_row(Icon::ListChecks, words, self.shown, send(RulesMsg::Toggle))
    }

    /// The list, while it is open. A `space`'s leaves out what only a room with messages has.
    #[must_use]
    pub fn view(&self, panel: &RoomInfoVm, space: bool) -> Option<Element<'static, Message>> {
        let rules = panel.rules.iter();
        let rules = rules.filter(|rule| !(space && rule.action.needs_a_chat()));
        let rules = rules.flat_map(|rule| self.rule(rule));
        self.shown
            .then(|| Column::with_children(rules).spacing(4).boxed())
    }

    /// `rule` as words, or as the button that opens its roles for an account that may choose.
    fn rule(&self, rule: &RoomRule) -> Vec<Element<'static, Message>> {
        let line = format!("{}: {}", rule.action.label(), rule.needs.label());
        let line = text(line).size(look::size::SMALL).width(Fill);
        if rule.choices.is_empty() {
            return vec![line.boxed()];
        }
        let button = focusable_button(line, send(RulesMsg::Action(rule.action)))
            .width(Fill)
            .padding([5, 10])
            .style(look::plain_row)
            .boxed();
        let mut lines = vec![button];
        if self.open == Some(rule.action) {
            lines.extend(rule.choices.iter().map(|role| {
                let edit = RoomEdit::Needs(rule.action, *role);
                focusable_button(
                    text(at_least(*role)).size(look::size::BODY),
                    send(RulesMsg::Pick(edit)),
                )
                .width(Fill)
                .padding([5, 24])
                .style(if rule.needs == Needs::Role(*role) {
                    look::selected_row
                } else {
                    look::plain_row
                })
                .boxed()
            }));
        }
        lines
    }
}

const fn send(message: RulesMsg) -> Message {
    Message::RoomInfo(RoomInfoMsg::Rules(message))
}
