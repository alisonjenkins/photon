//! Whom the start-chat card starts a chat with: the person picked, or several people added one
//! by one and shown above the field until the chat starts.

use iced::Element;
use iced::Widget as _;
use iced::widget::Row;
use iced::widget::column;
use iced::widget::text;
use photon_api::UserId;
use photon_api::people::FoundPerson;
use photon_api::people::PeopleVm;
use photon_text::tr;

use crate::dialogs::DialogMsg;
use crate::dialogs::Request;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::people::PeoplePicker;
use crate::people::Sends;
use crate::shell::Message;

/// Said while nobody has been added.
pub const HINT: &str = "Add more than one person to chat with them together.";

/// The start-chat card's field, and the people added so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatWith {
    person: PeoplePicker,
    added: Vec<FoundPerson>,
}

impl ChatWith {
    /// Take the core's search.
    pub fn show(&mut self, people: &PeopleVm) {
        self.person.show(people);
    }

    /// Take the field's new text.
    pub fn edit(&mut self, typed: String) {
        self.person.edit(typed);
    }

    #[must_use]
    pub fn typed(&self) -> &str {
        self.person.typed()
    }

    /// The pictures of the people listed.
    pub fn wanted_pictures(&self) -> impl Iterator<Item = Wanted> + '_ {
        self.person.wanted_pictures()
    }

    /// Add `user`, whom the search found, and empty the field for the next one.
    pub fn add(&mut self, user: &UserId) {
        let Some(person) = self.person.found(user) else {
            return;
        };
        if !self.added.iter().any(|added| added.user == *user) {
            self.added.push(person.clone());
        }
        self.person.edit(String::new());
    }

    /// Take `user` out again.
    pub fn remove(&mut self, user: &UserId) {
        self.added.retain(|added| added.user != *user);
    }

    /// `user` was picked from the list: the one to chat with, or one more once some were added.
    pub fn pick(&mut self, user: &UserId) -> Option<Request> {
        if self.added.is_empty() {
            return Some(Request::StartDm(user.to_string()));
        }
        self.add(user);
        None
    }

    /// Enter, or the card's button: the chat to start. Text in the field with people added is
    /// one more to add first.
    pub fn submit(&mut self) -> Option<Request> {
        if !self.added.is_empty() && self.typed().trim().is_empty() {
            let mut users: Vec<String> =
                self.added.iter().map(|one| one.user.to_string()).collect();
            return Some(if users.len() == 1 {
                Request::StartDm(users.remove(0))
            } else {
                Request::StartGroup(users)
            });
        }
        let user = self.person.submit()?;
        if self.added.is_empty() {
            return Some(Request::StartDm(user));
        }
        self.add(&UserId::new(user.as_str()));
        None
    }

    /// The people added, each a button that takes them out again, over the field named `id`.
    #[must_use]
    pub fn view<'a>(&'a self, id: &'static str, pictures: &Pictures) -> Element<'a, Message> {
        let sends = Sends {
            typed: |value| Message::Dialog(DialogMsg::User(value)),
            submit: || Message::Dialog(DialogMsg::Submit),
            picked: |user| Message::Dialog(DialogMsg::PickPerson(user)),
            add: Some(|user| Message::Dialog(DialogMsg::AddPerson(user))),
        };
        let above: Element<'a, Message> = if self.added.is_empty() {
            text(tr(HINT))
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed()
        } else {
            let added = self.added.iter().map(|person| {
                focusable_button(
                    text(format!("{} ×", person.name)).size(look::size::SMALL),
                    Message::Dialog(DialogMsg::RemovePerson(person.user.clone())),
                )
                .padding([2, 8])
                .boxed()
            });
            Row::with_children(added)
                .spacing(4)
                .wrap()
                .vertical_spacing(4)
                .boxed()
        };
        column![above, self.person.view(id, sends, pictures)]
            .spacing(8)
            .boxed()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use iced_test::simulator;

    use super::*;

    fn finds(chat: &mut ChatWith, typed: &str, id: &str, name: &str) -> UserId {
        let user = UserId::new(id);
        chat.edit(typed.to_owned());
        chat.show(&PeopleVm {
            query: Arc::from(typed),
            people: Arc::from([FoundPerson {
                user: user.clone(),
                name: Arc::from(name),
                avatar: None,
            }]),
            ..PeopleVm::default()
        });
        user
    }

    fn with_bob() -> (ChatWith, UserId) {
        let mut chat = ChatWith::default();
        let bob = finds(&mut chat, "bo", "@bob:a.org", "Bob");
        chat.add(&bob);
        (chat, bob)
    }

    #[test]
    fn one_picked_person_is_chatted_with_at_once() {
        let mut chat = ChatWith::default();
        let bob = finds(&mut chat, "bo", "@bob:a.org", "Bob");
        let chat_with_bob = Some(Request::StartDm("@bob:a.org".to_owned()));
        assert_eq!(chat.submit(), chat_with_bob);
        assert_eq!(chat.pick(&bob), chat_with_bob);
    }

    #[test]
    fn people_are_added_one_by_one_and_chatted_with_together() {
        let (mut chat, bob) = with_bob();
        assert_eq!(
            chat.typed(),
            "",
            "the field is not emptied for the next one"
        );
        let dora = finds(&mut chat, "ca", "@dora:a.org", "Dora");
        assert_eq!(chat.pick(&dora), None, "a pick starts the chat without Bob");
        finds(&mut chat, "da", "@dan:a.org", "Dan");
        assert_eq!(chat.submit(), None, "Enter starts the chat without Dan");
        let ids = |ids: [&str; 3]| ids.map(ToOwned::to_owned).to_vec();
        assert_eq!(
            chat.submit(),
            Some(Request::StartGroup(ids([
                "@bob:a.org",
                "@dora:a.org",
                "@dan:a.org"
            ])))
        );
        chat.remove(&bob);
        chat.remove(&dora);
        assert_eq!(
            chat.submit(),
            Some(Request::StartDm("@dan:a.org".to_owned()))
        );
    }

    #[test]
    fn nobody_is_added_twice_or_unfound() {
        let (mut chat, bob) = with_bob();
        finds(&mut chat, "bo", "@bob:a.org", "Bob");
        chat.add(&bob);
        chat.add(&UserId::new("@gone:a.org"));
        assert_eq!(chat.added.len(), 1);
    }

    #[test]
    fn text_that_is_not_one_person_keeps_the_chat_from_starting_without_them() {
        let (mut chat, _) = with_bob();
        chat.edit("zed".to_owned());
        assert_eq!(chat.submit(), None);
        assert_eq!(chat.typed(), "zed");
    }

    #[test]
    fn the_people_added_are_shown_and_a_click_takes_one_out() {
        let pictures = Pictures::default();
        let none = ChatWith::default();
        assert!(simulator(none.view("field", &pictures)).find(HINT).is_ok());

        let (chat, bob) = with_bob();
        let mut ui = simulator(chat.view("field", &pictures));
        assert!(ui.click("Bob ×").is_ok());
        let sent: Vec<Message> = ui.into_messages().collect();
        assert_eq!(sent, [Message::Dialog(DialogMsg::RemovePerson(bob))]);
    }
}
