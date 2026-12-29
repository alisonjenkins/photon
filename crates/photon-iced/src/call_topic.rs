//! What the call is about (spec 021 B34), beside the line that says where the call stands: a
//! press on it opens a field to write it in, in the same place.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::calls::CallStatus;
use photon_api::calls::CallVm;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::menu;
use crate::shell::Message;

/// The field the topic is written in.
pub const TOPIC_FIELD: &str = "call-topic";
/// The button while the call has no topic.
pub const SET_TOPIC: &str = "Set a topic";
/// As tall as the field, so that opening it moves nothing.
const HEIGHT: f32 = 26.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallTopicMsg {
    /// Open the field with the topic as it is.
    Edit,
    Typed(String),
    /// Say what the field says, and close it. Empty takes the topic away.
    Save,
    Cancel,
}

/// The topic while the user writes it.
#[derive(Debug, Default)]
pub struct TopicField(Option<String>);

impl TopicField {
    /// Apply `message` in a call about `topic`; what to say it is about now, if that was asked.
    pub fn update(&mut self, message: CallTopicMsg, topic: Option<&str>) -> Option<String> {
        match message {
            CallTopicMsg::Edit => self.0 = Some(topic.unwrap_or_default().to_owned()),
            CallTopicMsg::Typed(typed) => {
                if let Some(field) = &mut self.0 {
                    *field = typed;
                }
            }
            CallTopicMsg::Save => {
                let typed = self.0.take()?;
                let typed = typed.trim();
                return (typed != topic.unwrap_or_default()).then(|| typed.to_owned());
            }
            CallTopicMsg::Cancel => self.0 = None,
        }
        None
    }

    /// The topic of `call`, or the field; `None` while there is neither.
    pub(crate) fn view(&self, call: &CallVm) -> Option<Element<'_, Message>> {
        if !matches!(
            call.status,
            CallStatus::Connected | CallStatus::Reconnecting { .. }
        ) {
            return None;
        }
        if self.0.is_none() && call.topic.is_none() {
            return None;
        }
        let content = self.0.as_ref().map_or_else(
            || press(call.topic.as_deref().unwrap_or_default().to_owned(), CallTopicMsg::Edit),
            |typed| {
                let field = text_input(tr!("Everyone in the room can see this"), typed)
                    .id(TOPIC_FIELD)
                    .size(look::size::SMALL)
                    .padding([2, 8])
                    .width(280)
                    .on_input(|typed| Message::CallTopic(CallTopicMsg::Typed(typed)))
                    .on_submit(Message::CallTopic(CallTopicMsg::Save));
                row![
                    field,
                    press(tr!("Save topic").to_owned(), CallTopicMsg::Save),
                    press(tr!("Cancel").to_owned(), CallTopicMsg::Cancel),
                ]
                .spacing(4)
                .align_y(Center)
                .boxed()
            },
        );
        Some(container(content).center_y(Fill).height(HEIGHT).boxed())
    }
}

/// The line of the call's menu that gives `call` a topic, or changes it.
pub(crate) fn menu_line<'a>(call: &CallVm) -> Element<'a, Message> {
    let words = if call.topic.is_some() { tr!("Change the topic") } else { tr(SET_TOPIC) };
    menu::line(Icon::Pencil, words, Message::CallTopic(CallTopicMsg::Edit))
}

fn press<'a>(label: String, message: CallTopicMsg) -> Element<'a, Message> {
    focusable_button(
        text(label).size(look::size::SMALL),
        Message::CallTopic(message),
    )
    .padding([2, 8])
    .style(look::ghost)
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_says_only_what_changed() {
        let mut field = TopicField::default();
        assert_eq!(field.update(CallTopicMsg::Edit, Some("Raid")), None);
        assert_eq!(field.update(CallTopicMsg::Save, Some("Raid")), None);

        field.update(CallTopicMsg::Edit, Some("Raid"));
        field.update(CallTopicMsg::Typed("  ".to_owned()), Some("Raid"));
        let said = field.update(CallTopicMsg::Save, Some("Raid"));
        assert_eq!(said.as_deref(), Some(""), "emptied");

        field.update(CallTopicMsg::Edit, None);
        field.update(CallTopicMsg::Typed("Raid".to_owned()), None);
        assert_eq!(field.update(CallTopicMsg::Cancel, None), None);
        assert_eq!(field.update(CallTopicMsg::Save, None), None);
    }
}
