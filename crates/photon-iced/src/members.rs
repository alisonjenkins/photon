//! A room's member list (spec 018 US2).
//!
//! It opens in the side panel ([`crate::side`]) from the timeline's Members button, groups the members by
//! role, and opens a member's profile card when their name is clicked.

use iced::Element;
use iced::Widget as _;
use iced::widget::{Column, column, row, text};
use photon_api::frontend::MembersView;
use photon_api::members::MembersVm;

use crate::focusable_button::focusable_button;
use crate::leave::LeaveArea;
use crate::look;
use crate::shell::Message;
use crate::side;

/// The open list as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct MembersArea {
    list: Option<MembersVm>,
}

impl MembersView for MembersArea {
    fn show_members(&mut self, members: Option<&MembersVm>) {
        self.list = members.cloned();
    }
}

impl MembersArea {
    /// A list is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.list.is_some()
    }

    /// The open list, or nothing when none is open.
    #[must_use]
    pub fn view(&self) -> Option<Element<'_, Message>> {
        let list = self.list.as_ref()?;
        let mut lines = Column::<Element<'_, Message>>::new().spacing(6);
        if list.loading {
            lines = lines.push(text("Loading members…").size(12).boxed());
        }
        if list.failed {
            lines = lines.push(text("The members could not be loaded.").size(12).boxed());
        }
        for group in list.groups.iter() {
            let mut rows = column![
                text(format!("{} — {}", group.group.label(), group.members.len()))
                    .size(look::size::SMALL)
            ]
            .spacing(2);
            for member in group.members.iter() {
                let name = member.label();
                let button =
                    focusable_button(
                        text(name).size(look::size::BODY),
                        Message::OpenProfile(member.user.clone()),
                    )
                        .style(look::plain_row)
                        .width(iced::Fill);
                rows = rows.push(match member.presence {
                    Some(presence) => row![button, text(presence.line()).size(11)]
                        .spacing(6)
                        .align_y(iced::Center)
                        .boxed(),
                    None => button.boxed(),
                });
            }
            lines = lines.push(rows.boxed());
        }
        lines = lines.push(LeaveArea::opener(list.room.clone()));
        Some(side::page(
            format!("Members — {}", list.count),
            "Close members",
            Message::CloseMembers,
            lines.boxed(),
        ))
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use std::sync::Arc;

    use iced_test::simulator;
    use photon_api::members::{MemberGroup, MemberGroupVm, MemberRow};
    use photon_api::{RoomId, UserId};

    use super::*;

    fn shows(area: &MembersArea, words: &str) -> bool {
        area.view()
            .is_some_and(|view| simulator(view).find(words).is_ok())
    }

    fn row(user: &str, name: &str, is_me: bool) -> MemberRow {
        MemberRow {
            user: UserId::new(user),
            name: Arc::from(name),
            avatar: None,
            is_me,
            presence: None,
        }
    }

    #[test]
    fn no_list_is_drawn_until_one_is_shown() {
        let area = MembersArea::default();
        assert!(!area.is_open());
        assert!(area.view().is_none());
    }

    #[test]
    fn an_open_list_shows_each_group_and_member() {
        let mut area = MembersArea::default();
        area.show_members(Some(&MembersVm {
            groups: Arc::from([
                MemberGroupVm {
                    group: MemberGroup::Admins,
                    members: Arc::from([row("@a:example.org", "Alice", true)]),
                },
                MemberGroupVm {
                    group: MemberGroup::Members,
                    members: Arc::from([row("@b:example.org", "Bob", false)]),
                },
            ]),
            count: 2,
            loading: false,
            ..MembersVm::opening(RoomId::new("!r:example.org"))
        }));
        for words in [
            "Members — 2",
            "Admins — 1",
            "Alice (you)",
            "Members — 1",
            "Bob",
            "Close members",
        ] {
            assert!(shows(&area, words), "the list does not show {words:?}");
        }
        assert!(!shows(&area, "Loading members…"));
    }

    #[test]
    fn clicking_a_member_asks_for_their_profile() {
        let mut area = MembersArea::default();
        area.show_members(Some(&MembersVm {
            groups: Arc::from([MemberGroupVm {
                group: MemberGroup::Members,
                members: Arc::from([row("@b:example.org", "Bob", false)]),
            }]),
            count: 1,
            loading: false,
            ..MembersVm::opening(RoomId::new("!r:example.org"))
        }));
        let view = area.view().unwrap_or_else(|| panic!("a list"));
        let mut ui = simulator(view);
        assert!(ui.click("Bob").is_ok());
        let sent: Vec<Message> = ui.into_messages().collect();
        assert_eq!(sent, [Message::OpenProfile(UserId::new("@b:example.org"))]);
    }
}
