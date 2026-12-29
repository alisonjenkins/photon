//! Who may join the room, who may read it, and how long its messages last, in the room panel.
//!
//! Each is one line. For an account that may change it, the line is a button that opens the
//! choices under it. A choice that lets strangers in or deletes messages is asked about once more.

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::row;
use iced::widget::text;
use photon_api::edit_room::RoomEdit;
use photon_api::keeping::KeepFor;
use photon_api::room_access::RoomAccess;
use photon_api::room_access::WhoJoins;
use photon_api::room_access::toggled;
use photon_api::room_info::RoomInfoVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::panel_row::opening_row;
use crate::room_info::RoomInfoMsg;
use crate::shell::Message;

/// One of the lists of choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessList {
    Joins,
    Reads,
    Keeps,
}

/// Something about who may join and read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessMsg {
    /// Open this list, or close it.
    Toggle(AccessList),
    /// Choose this.
    Pick(RoomEdit),
    /// Go on with the choice that was asked about.
    Confirm,
    /// Leave it as it was.
    Cancel,
}

/// The lists, of which one at most is open.
#[derive(Debug, Default)]
pub struct AccessArea {
    open: Option<AccessList>,
    /// The choice being asked about.
    asked: Option<RoomEdit>,
}

impl AccessArea {
    /// Take `message`; the change to save now, if it decides one.
    pub fn update(&mut self, message: AccessMsg) -> Option<RoomEdit> {
        match message {
            AccessMsg::Toggle(list) => {
                self.asked = None;
                self.open = (self.open != Some(list)).then_some(list);
                None
            }
            AccessMsg::Pick(edit) if edit.warning().is_some() => {
                self.asked = Some(edit);
                None
            }
            // More than one space can be let in, so the list stays for the next.
            AccessMsg::Pick(edit @ RoomEdit::JoinsFrom(_)) => {
                self.asked = None;
                Some(edit)
            }
            AccessMsg::Pick(edit) => {
                *self = Self::default();
                Some(edit)
            }
            AccessMsg::Confirm => std::mem::take(self).asked,
            AccessMsg::Cancel => {
                self.asked = None;
                None
            }
        }
    }

    /// The lines, and the open list; nothing until the room is read. A space has no messages to
    /// read, so it has only the first.
    #[must_use]
    pub fn view<'a>(&'a self, panel: &'a RoomInfoVm, space: bool) -> Vec<Element<'a, Message>> {
        let Some(access) = panel.access else {
            return Vec::new();
        };
        let mut lines = self.list(
            AccessList::Joins,
            tr!("Who can join: {who}", who = access.joins.label()),
            panel.may.joins,
            || joins(access),
        );
        if panel.may.joins && self.open == Some(AccessList::Joins) {
            lines.extend(spaces(panel));
        }
        if space {
            return lines;
        }
        let reads = access.reads.map_or_else(|| tr!("Not known"), |reads| reads.label());
        lines.extend(self.list(
            AccessList::Reads,
            tr!("Who can read messages: {reads}", reads = reads),
            panel.may.reads,
            || {
                let choices = access.read_choices(panel.encrypted).map(|who| {
                    let now = access.reads == Some(who);
                    (who.label(), RoomEdit::Reads(who), now)
                });
                (
                    choices.collect(),
                    Some(tr!("A change applies to messages sent from now on.")),
                )
            },
        ));
        // While nothing is deleted there is only the button beside the people.
        let keeping = access.keeps.filter(|keeping| {
            keeping.real.is_some() || self.open == Some(AccessList::Keeps)
        });
        if let Some(keeping) = keeping {
            lines.extend(self.list(AccessList::Keeps, keeping.line(), panel.may.keeps, || {
                let choices = KeepFor::ALL.into_iter().map(|keep| {
                    let now = keeping.asked == keep.age();
                    (keep.label(), RoomEdit::Keeps(keep), now)
                });
                (choices.collect(), keeping.note())
            }));
        }
        lines
    }

    /// The button that asks how long messages last, where none are deleted yet and this account
    /// may have them be.
    #[must_use]
    pub fn delete_opener(&self, panel: &RoomInfoVm) -> Option<Element<'static, Message>> {
        let keeping = panel.access?.keeps?;
        let closed = self.open != Some(AccessList::Keeps);
        (closed && panel.may.keeps && keeping.real.is_none()).then(|| {
            let ask = send(AccessMsg::Toggle(AccessList::Keeps));
            opening_row(Icon::Hourglass, tr!("Delete old messages…"), false, ask)
        })
    }

    /// `line` as words, or as the button that opens the choices for an account that may choose.
    fn list(
        &self,
        list: AccessList,
        line: String,
        may: bool,
        choices: impl FnOnce() -> (Vec<Choice>, Option<&'static str>),
    ) -> Vec<Element<'_, Message>> {
        if !may {
            return vec![small(line)];
        }
        let icon = match list {
            AccessList::Joins => Icon::Lock,
            AccessList::Reads => Icon::Eye,
            AccessList::Keeps => Icon::Hourglass,
        };
        let open = self.open == Some(list);
        let mut lines = vec![opening_row(icon, line, open, send(AccessMsg::Toggle(list)))];
        if !open {
            return lines;
        }
        let (choices, note) = choices();
        // A question takes the place of the other choices, so that its answers stay in view.
        let shown = choices
            .into_iter()
            .filter(|(_, edit, _)| self.asked.as_ref().is_none_or(|asked| asked == edit));
        let rows = shown.map(|(label, edit, now)| {
            let chosen = self.asked.as_ref().map_or(now, |asked| *asked == edit);
            focusable_button(
                text(label).size(look::size::BODY),
                send(AccessMsg::Pick(edit)),
            )
            .width(Fill)
            .padding([5, 10])
            .style(if chosen {
                look::selected_row
            } else {
                look::plain_row
            })
            .boxed()
        });
        lines.push(Column::with_children(rows).spacing(2).boxed());
        lines.extend(note.map(small));
        if let Some(warning) = self.asked.as_ref().and_then(RoomEdit::warning) {
            let go = match list {
                AccessList::Joins => tr!("Let anyone join"),
                AccessList::Reads => tr!("Let anyone read"),
                AccessList::Keeps => tr!("Delete old messages"),
            };
            lines.push(small(warning));
            lines.push(
                row![
                    focusable_button(text(go).size(look::size::SMALL), send(AccessMsg::Confirm))
                        .style(look::danger),
                    focusable_button(
                        text(tr!("Keep as it is")).size(look::size::SMALL),
                        send(AccessMsg::Cancel),
                    )
                        .style(look::ghost),
                ]
                .spacing(8)
                .boxed(),
            );
        }
        lines
    }
}

/// The spaces whose members can be let join as well, each lit while they are.
fn spaces(panel: &RoomInfoVm) -> Vec<Element<'_, Message>> {
    if panel.spaces.is_empty() {
        return Vec::new();
    }
    let rows = panel.spaces.iter().map(|space| {
        let name = space.name.as_deref().unwrap_or_else(|| tr!("A space you are not in"));
        let edit = RoomEdit::JoinsFrom(toggled(&panel.spaces, &space.space));
        focusable_button(
            text(name).size(look::size::BODY),
            send(AccessMsg::Pick(edit)),
        )
        .width(Fill)
        .padding([5, 10])
        .style(if space.let_in {
            look::selected_row
        } else {
            look::plain_row
        })
        .boxed()
    });
    vec![
        small(tr!("Members of these spaces can join without an invite:")),
        Column::with_children(rows).spacing(2).boxed(),
    ]
}

/// A choice's words, the change it makes, and whether the room is like that now.
type Choice = (&'static str, RoomEdit, bool);

fn joins(access: RoomAccess) -> (Vec<Choice>, Option<&'static str>) {
    let choices = access.join_choices().map(|choice| {
        let now = access.joins == WhoJoins::Chosen(choice);
        (choice.label(), RoomEdit::Joins(choice), now)
    });
    let note = access
        .joins
        .names_spaces()
        .then_some(tr!("Choosing one of these forgets which spaces are let in."));
    (choices.collect(), note)
}

const fn send(message: AccessMsg) -> Message {
    Message::RoomInfo(RoomInfoMsg::Access(message))
}

fn small<'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words).size(look::size::SMALL).width(Fill).boxed()
}

#[cfg(test)]
mod tests {
    use photon_api::room_access::JoinChoice;
    use photon_api::room_access::WhoReads;

    use super::*;

    #[test]
    fn a_choice_that_lets_strangers_in_is_saved_only_once_confirmed() {
        let mut area = AccessArea::default();
        let anyone = RoomEdit::Joins(JoinChoice::Anyone);
        area.update(AccessMsg::Toggle(AccessList::Joins));
        assert_eq!(area.update(AccessMsg::Pick(anyone.clone())), None);
        assert_eq!(area.update(AccessMsg::Cancel), None);
        assert_eq!(
            area.update(AccessMsg::Confirm),
            None,
            "saved after being called off"
        );
        area.update(AccessMsg::Pick(anyone.clone()));
        assert_eq!(area.update(AccessMsg::Confirm), Some(anyone));
        assert_eq!(area.open, None);
    }

    #[test]
    fn any_other_choice_is_saved_at_once_and_closes_the_list() {
        let mut area = AccessArea::default();
        let members = RoomEdit::Reads(WhoReads::Members);
        area.update(AccessMsg::Toggle(AccessList::Reads));
        assert_eq!(area.update(AccessMsg::Pick(members.clone())), Some(members));
        assert_eq!(area.open, None);
    }

    #[test]
    fn opening_the_other_list_drops_the_question() {
        let mut area = AccessArea::default();
        area.update(AccessMsg::Toggle(AccessList::Joins));
        area.update(AccessMsg::Pick(RoomEdit::Joins(JoinChoice::Anyone)));
        area.update(AccessMsg::Toggle(AccessList::Reads));
        assert_eq!(area.open, Some(AccessList::Reads));
        assert_eq!(area.update(AccessMsg::Confirm), None);
    }
}
