//! A room's member list (spec 018 US2).
//!
//! It opens in the side panel ([`crate::side`]) from the timeline's Members button, groups the members by
//! role, and opens a member's profile card when they are clicked. Each has their picture, with
//! a dot for whether they are there; those who are not are quieter.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::text::Ellipsis;
use iced::widget::text::Wrapping;
use iced::widget::{Column, Space, row, text};
use photon_api::frontend::MembersView;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::members::MemberRow;
use photon_api::members::MembersVm;
use photon_api::profiles::Presence;
use photon_text::tr;

use crate::emoticon;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::near_rows::NearRows;
use crate::near_rows::Row;
use crate::near_rows::Versions;
use crate::near_rows::key;
use crate::presence_dot;
use crate::room_list::avatar;
use crate::room_list::disc;
use crate::shell::Message;
use crate::side;

/// A member's picture.
const PICTURE: f32 = 26.0;

/// The open list as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct MembersArea {
    list: Option<MembersVm>,
    /// Every group's heading and members, in the order drawn.
    lines: Vec<(Line, Row)>,
    versions: Versions,
}

/// One line of the list: the heading of a group, or a member of one, by their indices.
#[derive(Debug, Clone, Copy)]
enum Line {
    Heading(usize),
    Member(usize, usize),
}

impl MembersView for MembersArea {
    fn show_members(&mut self, members: Option<&MembersVm>) {
        let before = self.list.take();
        self.list = members.cloned();
        self.place_lines(before.as_ref());
    }
}

/// The members of `list`, all groups together.
fn everyone(list: Option<&MembersVm>) -> Vec<&MemberRow> {
    list.into_iter()
        .flat_map(|list| list.groups.iter())
        .flat_map(|group| group.members.iter())
        .collect()
}

impl MembersArea {
    /// Lay out the lines of the list now shown, which takes the place of `before`.
    fn place_lines(&mut self, before: Option<&MembersVm>) {
        let list = self.list.as_ref();
        let mut versions = self
            .versions
            .update(
                &everyone(before),
                &everyone(list),
                |member| key(&member.user),
                |old, new| old == new,
            )
            .into_iter();
        self.lines.clear();
        for (at, group) in list.iter().flat_map(|list| list.groups.iter()).enumerate() {
            // The page's title says it already.
            let named = list.is_some_and(|list| list.groups.len() > 1) || !group.group.is_joined();
            let heading = Row {
                key: key(("group", at)),
                version: key((group.group.label(), group.members.len())),
                gap: 6,
            };
            if named {
                self.lines.push((Line::Heading(at), heading));
            }
            for ((index, member), version) in group.members.iter().enumerate().zip(&mut versions) {
                let row = Row {
                    key: key(&member.user),
                    version,
                    gap: 2,
                };
                self.lines.push((Line::Member(at, index), row));
            }
        }
    }

    /// A list is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.list.is_some()
    }

    /// The open list, or nothing when none is open.
    #[must_use]
    pub fn view<'a>(&'a self, pictures: &'a Pictures) -> Option<Element<'a, Message>> {
        let list = self.list.as_ref()?;
        let mut lines = Column::<Element<'_, Message>>::new().spacing(6);
        if list.loading {
            lines = lines.push(text(tr!("Loading members…")).size(12).boxed());
        }
        if list.failed {
            lines = lines.push(text(tr!("The members could not be loaded.")).size(12).boxed());
        }
        if !self.lines.is_empty() {
            let rows = self.lines.iter().map(|&(_, row)| row).collect();
            let build =
                |at: usize| line_view(list, pictures, self.lines.get(at).map(|&(line, _)| line));
            lines = lines.push(NearRows::new(rows, build).boxed());
        }
        Some(side::page(
            tr!("Members — {count}", count = list.count),
            tr!("Close members"),
            Message::CloseMembers,
            lines.boxed(),
        ))
    }
}

/// The widget of one line of `list`.
fn line_view<'a>(
    list: &'a MembersVm,
    pictures: &'a Pictures,
    line: Option<Line>,
) -> Element<'a, Message> {
    let nothing = || Space::new().boxed();
    match line {
        Some(Line::Heading(group)) => list.groups.get(group).map_or_else(nothing, |group| {
            text(format!("{} — {}", group.group.label(), group.members.len()))
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed()
        }),
        Some(Line::Member(group, member)) => list
            .groups
            .get(group)
            .and_then(|group| group.members.get(member))
            .map_or_else(nothing, |member| member_view(member, pictures)),
        None => nothing(),
    }
}

/// How a screen reader names `member`: with their presence, which others see on the picture.
#[must_use]
pub fn spoken(member: &MemberRow) -> String {
    let presence = member.presence.map(Presence::line);
    let words = [Some(member.label()), presence.map(ToOwned::to_owned)];
    words.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// A member's picture and name, which open their profile.
fn member_view<'a>(member: &'a MemberRow, pictures: &Pictures) -> Element<'a, Message> {
    let key = member.avatar.as_ref().map(|key| MediaKey::new(Arc::clone(key)));
    let picture = key.as_ref().and_then(|key| avatar(pictures, key));
    let disc = disc(member.user.as_str(), &member.name, picture, PICTURE);
    let away = member.presence == Some(Presence::Offline);
    let name = text(member.label())
        .size(look::size::BODY)
        .style(if away { look::quiet_text } else { look::main_text })
        .wrapping(Wrapping::None)
        .ellipsis(Ellipsis::End)
        .width(Fill);
    let face = row![presence_dot::on(disc, PICTURE, member.presence), name]
        .spacing(8)
        .align_y(Center);
    let button = focusable_button(face, Message::OpenProfile(member.user.clone()))
        .named(spoken(member))
        .style(look::plain_row)
        .padding([3, 6])
        .width(Fill);
    let wanted: Arc<[Wanted]> = key.map(|key| (key, PictureSize::Avatar)).into_iter().collect();
    emoticon::asking(button.boxed(), wanted)
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use iced_test::simulator;
    use photon_api::members::{MemberGroup, MemberGroupVm};
    use photon_api::{RoomId, UserId};

    use super::*;

    fn shows(area: &MembersArea, words: &str) -> bool {
        area.view(&Pictures::default())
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
        assert!(area.view(&Pictures::default()).is_none());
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
    fn only_a_member_who_changed_is_measured_again() {
        let list = |presence| MembersVm {
            groups: Arc::from([MemberGroupVm {
                group: MemberGroup::Members,
                members: Arc::from([
                    row("@a:example.org", "Alice", true),
                    MemberRow {
                        presence,
                        ..row("@b:example.org", "Bob", false)
                    },
                ]),
            }]),
            count: 2,
            loading: false,
            ..MembersVm::opening(RoomId::new("!r:example.org"))
        };
        let mut area = MembersArea::default();
        let mut placed = |presence| -> Vec<Row> {
            area.show_members(Some(&list(presence)));
            area.lines.iter().map(|&(_, row)| row).collect()
        };
        let first = placed(None);
        assert_eq!(first.len(), 2, "two members, and the title says what they are");
        assert_eq!(placed(None), first, "nobody changed");
        let online = placed(Some(Presence::Online));
        assert_eq!(online.first(), first.first());
        assert_ne!(online.get(1), first.get(1), "Bob changed");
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
        let pictures = Pictures::default();
        let view = area.view(&pictures).unwrap_or_else(|| panic!("a list"));
        let mut ui = simulator(view);
        assert!(ui.click("Bob").is_ok());
        let sent: Vec<Message> = ui.into_messages().collect();
        assert_eq!(sent, [Message::OpenProfile(UserId::new("@b:example.org"))]);
    }
}
