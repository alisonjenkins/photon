//! The friends list (backlog B109), opened from the room list.
//!
//! Who is around comes first, then the others, each with a button that opens the chat with
//! them. Someone is added, or taken off, from their profile card.
//!
//! The friends are the core's ([`photon_api::friends::FriendsApi`]); this area mirrors them.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::friends::Friend;
use photon_api::friends::FriendsVm;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::rooms::Activity;
use photon_api::rooms::RoomsFailure;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;

/// What the friends list and the button on a profile react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FriendsMsg {
    Open,
    Close,
    Add(UserId),
    /// Take someone off the list.
    Remove(UserId),
    /// Open the chat with a friend.
    Chat(UserId),
    /// That chat is ready, or could not be.
    ChatReady(Result<RoomId, RoomsFailure>),
    /// The homeserver answered; the core has published what.
    Done,
    /// The presences were asked for again.
    Refreshed,
}

/// The row of the room list that opens the list, and its title.
pub const TITLE: &str = "Friends";
pub const ADD: &str = "Add friend";
pub const REMOVE: &str = "Remove friend";
const CHAT: &str = "Chat";
const NOBODY: &str = "No friends here yet. Open someone's profile and choose \"Add friend\". They are not told.";
const READING: &str = "Reading your friends…";
const WORKING: &str = "Asking the server…";

/// A friend's picture across.
const PICTURE: f32 = 28.0;

/// The friends as the core last published them.
#[derive(Debug, Default)]
pub struct FriendsArea {
    vm: FriendsVm,
}

impl FriendsArea {
    /// Take the core's list.
    pub fn show(&mut self, vm: &FriendsVm) {
        self.vm = vm.clone();
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.vm.open
    }

    /// The pictures of the friends listed, at avatar size.
    pub fn wanted_pictures(&self) -> impl Iterator<Item = Wanted> + '_ {
        let people = self.vm.people.iter().filter(|_| self.vm.open);
        people
            .flat_map(|people| people.iter())
            .filter_map(|friend| friend.avatar.as_ref())
            .map(|key| (MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
    }

    /// The button on `user`'s profile that makes them a friend, or no longer one. `None` until
    /// it is known whether they are.
    #[must_use]
    pub fn section(&self, user: &UserId) -> Option<Element<'_, Message>> {
        let friend = self.vm.has(user)?;
        let button = if self.vm.changing.as_ref() == Some(user) {
            text(tr(WORKING)).size(12).boxed()
        } else {
            let (label, message) = if friend {
                (tr(REMOVE), FriendsMsg::Remove(user.clone()))
            } else {
                (tr(ADD), FriendsMsg::Add(user.clone()))
            };
            focusable_button(text(label).size(12), Message::Friends(message)).boxed()
        };
        let failure = self.vm.failure.as_ref();
        let failure = failure.map(|failure| text(failure.to_string()).size(12).boxed());
        Some(column![button].extend(failure).spacing(4).boxed())
    }

    /// The card, or `None` while it is closed. `chat` is how opening a chat goes.
    #[must_use]
    pub fn card(&self, chat: &Activity, pictures: &Pictures) -> Option<Element<'_, Message>> {
        if !self.vm.open {
            return None;
        }
        let mut lines = column![text(tr(TITLE)).size(18)].spacing(12).width(360);
        match self.vm.people.as_deref() {
            None if self.vm.failure.is_none() => lines = lines.push(text(tr(READING)).boxed()),
            None => {}
            Some([]) => lines = lines.push(text(tr(NOBODY)).boxed()),
            Some(_) => lines = lines.push(self.groups(pictures)),
        }
        for failure in self.vm.failure.iter().chain(&chat.failure) {
            lines = lines.push(text(failure.to_string()).boxed());
        }
        let close = focusable_button(text(tr!("Close")), Message::Friends(FriendsMsg::Close))
            .style(look::secondary);
        Some(lines.push(close.boxed()).boxed())
    }

    /// Who is around, then the others, each group under its count.
    fn groups(&self, pictures: &Pictures) -> Element<'_, Message> {
        let mut groups = Column::<Element<'_, Message>>::new().spacing(4);
        for around in [true, false] {
            let friends: Vec<_> = self
                .vm
                .who(around)
                .map(|friend| line(friend, pictures))
                .collect();
            if !friends.is_empty() {
                let heading = if around {
                    tr!("Online — {count}", count = friends.len())
                } else {
                    tr!("Offline — {count}", count = friends.len())
                };
                groups = groups
                    .push(text(heading).size(look::size::SMALL).boxed())
                    .extend(friends);
            }
        }
        scrollable(groups).spacing(look::space::BESIDE_BAR).boxed()
    }
}

/// One friend: their picture and name, which open their profile, how they are, and the chat.
fn line<'a>(friend: &'a Friend, pictures: &Pictures) -> Element<'a, Message> {
    let picture = friend
        .avatar
        .as_ref()
        .and_then(|key| pictures.get(&MediaKey::new(Arc::clone(key)), PictureSize::Avatar));
    let name = row![
        disc(friend.user.as_str(), &friend.name, picture, PICTURE),
        text(friend.name.as_ref()).size(look::size::BODY).width(Fill)
    ]
    .spacing(8)
    .align_y(Center);
    let open = focusable_button(name, Message::OpenProfile(friend.user.clone()))
        .width(Fill)
        .padding([2, 6])
        .style(look::plain_row);
    let presence = friend
        .presence
        .filter(|_| friend.is_around())
        .map(|presence| text(presence.line()).size(11).boxed());
    let chat = Message::Friends(FriendsMsg::Chat(friend.user.clone()));
    row![open]
        .extend(presence)
        .push(focusable_button(text(tr(CHAT)).size(12), chat).boxed())
        .spacing(8)
        .align_y(Center)
        .boxed()
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use iced_test::simulator;
    use photon_api::profiles::Presence;

    use super::*;

    fn friend(name: &str, presence: Option<Presence>) -> Friend {
        Friend {
            user: UserId::new(format!("@{name}:example.org")),
            name: name.into(),
            avatar: None,
            presence,
        }
    }

    fn area(people: Option<Vec<Friend>>) -> FriendsArea {
        let mut area = FriendsArea::default();
        area.show(&FriendsVm {
            people: people.map(Arc::from),
            open: true,
            ..FriendsVm::default()
        });
        area
    }

    fn shows(area: &FriendsArea, words: &str) -> bool {
        let pictures = Pictures::default();
        let card = area.card(&Activity::default(), &pictures);
        let card = card.unwrap_or_else(|| panic!("no card is drawn"));
        simulator(card).find(words).is_ok()
    }

    #[test]
    fn the_card_says_when_it_does_not_know_and_when_there_is_nobody() {
        assert!(shows(&area(None), READING));
        assert!(shows(&area(Some(Vec::new())), NOBODY));
    }

    #[test]
    fn who_is_around_stands_apart_from_the_others() {
        let area = area(Some(vec![
            friend("ann", Some(Presence::Online)),
            friend("bob", None),
            friend("cat", Some(Presence::DoNotDisturb)),
        ]));
        for words in ["Online — 2", "Offline — 1", "ann", "bob", "● Do not disturb"] {
            assert!(shows(&area, words), "{words}");
        }
    }

    #[test]
    fn a_profile_offers_nothing_until_it_is_known_who_is_a_friend() {
        let bob = UserId::new("@bob:example.org");
        assert!(area(None).section(&bob).is_none());
        let offers = |people, words: &str| {
            let area = area(Some(people));
            let section = area.section(&bob);
            section.is_some_and(|section| simulator(section).find(words).is_ok())
        };
        assert!(offers(Vec::new(), ADD));
        assert!(offers(vec![friend("bob", None)], REMOVE));
    }
}
