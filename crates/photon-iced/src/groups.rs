//! The groups someone is in, on their profile card (spec 021 B111): who is mentioned with
//! `@Raiders`, and for a moderator the way to put them in a group or take them out.

use std::sync::Arc;

use iced::Element;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::row;
use iced::widget::text;
use iced::widget::text_input;
use photon_api::UserId;
use photon_api::groups::GroupsVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// What someone's groups react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupsMsg {
    /// Offer the groups to put them in, or put the offer away.
    Offer(bool),
    /// The core has read or changed the groups, and published them.
    Done,
    /// Put them in this group, or take them out.
    Set { name: Arc<str>, within: bool },
    /// The name of a new group was edited.
    Typed(String),
}

pub const ADD: &str = "Add to a group";
pub const CANCEL: &str = "Cancel";
pub const NEW: &str = "New group, such as Raiders";
pub const START: &str = "Start group";
pub const TITLE: &str = "Groups";
/// What a group is for, said where one is started.
pub const HINT: &str = "Writing @ and a group's name notifies everyone in it.";
const WORKING: &str = "Asking the server…";

/// The person's groups as the core last published them, and the name typed so far.
#[derive(Debug, Default)]
pub struct GroupsArea {
    vm: Option<GroupsVm>,
    offering: bool,
    typed: String,
}

impl GroupsArea {
    /// Take the core's groups. The offer closes once they changed, and with the card.
    pub fn show(&mut self, vm: Option<&GroupsVm>) {
        let within = |vm: Option<&GroupsVm>| vm.map(|vm| (vm.user.clone(), Arc::clone(&vm.within)));
        if within(self.vm.as_ref()) != within(vm) {
            self.offering = false;
            self.typed.clear();
        }
        self.vm = vm.cloned();
    }

    /// Show the groups to put them in, or put those away.
    pub fn offer(&mut self, offering: bool) {
        self.offering = offering;
        self.typed.clear();
    }

    pub fn type_name(&mut self, typed: String) {
        self.typed = typed;
    }

    /// `user`'s groups, for their profile card. `None` until they are read, and for someone in
    /// none whom this user may not put in one.
    #[must_use]
    pub fn section(&self, user: &UserId) -> Option<Element<'_, Message>> {
        let vm = self.vm.as_ref().filter(|vm| vm.user == *user)?;
        if vm.within.is_empty() && !vm.may_change {
            return None;
        }
        let mut lines = column![text(tr(TITLE)).size(14)].spacing(4);
        let within = vm.within.iter().fold(row![].spacing(6), |row, name| {
            row.push(if vm.may_change && !vm.busy {
                press(format!("@{name} ×"), set(name, false)).boxed()
            } else {
                text(format!("@{name}")).size(12).boxed()
            })
        });
        let may_add = vm.may_change && !vm.busy && !self.offering;
        let add = may_add.then(|| press(tr(ADD).to_owned(), GroupsMsg::Offer(true)).boxed());
        lines = lines.push(within.extend(add).wrap().boxed());
        if vm.busy {
            lines = lines.push(text(tr(WORKING)).size(12).boxed());
        } else if self.offering {
            lines = lines.push(self.offers(vm));
        }
        if let Some(failure) = &vm.failure {
            let failure = text(failure.to_string()).size(12);
            lines = lines.push(failure.style(look::alarm_text).boxed());
        }
        Some(lines.boxed())
    }

    /// The groups they are not in, and a field to start one.
    fn offers(&self, vm: &GroupsVm) -> Element<'_, Message> {
        let others = vm.others.iter().fold(row![].spacing(6), |row, name| {
            row.push(press(format!("@{name}"), set(name, true)))
        });
        let others = (!vm.others.is_empty()).then(|| others.wrap().boxed());
        let start = set(self.typed.as_str(), true);
        column![]
            .extend(others)
            .push(
                text_input(tr(NEW), &self.typed)
                    .on_input(|typed| Message::Groups(GroupsMsg::Typed(typed)))
                    .on_submit(Message::Groups(start.clone()))
                    .boxed(),
            )
            .push(text(tr(HINT)).size(12).style(look::quiet_text).boxed())
            .push(
                row![
                    press(tr(START).to_owned(), start),
                    press(tr(CANCEL).to_owned(), GroupsMsg::Offer(false)),
                ]
                .spacing(6)
                .boxed(),
            )
            .spacing(6)
            .boxed()
    }
}

fn set(name: impl AsRef<str>, within: bool) -> GroupsMsg {
    GroupsMsg::Set {
        name: name.as_ref().into(),
        within,
    }
}

fn press(
    label: String,
    message: GroupsMsg,
) -> crate::focusable_button::FocusableButton<'static, Message> {
    focusable_button(text(label).size(12), Message::Groups(message)).style(look::secondary)
}
