//! The people picker (spec 021 T042): a field that finds people as you type, and who it found,
//! with their pictures. Start chat uses it, and a room's Invite can.
//!
//! The core searches ([`photon_api::people::PeopleApi`]) and says whom Enter means; what is
//! kept here is the text in the field.

use std::sync::Arc;

use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::UserId;
use photon_api::invite::WhoIsThere;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::people::FoundPerson;
use photon_api::people::PeopleVm;
use photon_text::tr;

use crate::field::text_input;
use crate::fling::fling;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;

/// Said when Enter could mean more than one person.
pub const PICK_ONE: &str = "Pick someone from the list.";

/// How tall the list grows before it scrolls.
const LIST_HEIGHT: f32 = 240.0;

/// The messages one picker sends.
#[derive(Debug, Clone, Copy)]
pub struct Sends {
    /// The field's text changed.
    pub typed: fn(String) -> Message,
    /// Enter was pressed in the field.
    pub submit: fn() -> Message,
    /// A person in the list was chosen.
    pub picked: fn(UserId) -> Message,
    /// "Add" beside a person was chosen; without it there is no such button.
    pub add: Option<fn(UserId) -> Message>,
}

/// The button beside a person that adds them to those already chosen.
pub const ADD: &str = "Add";

/// The field's text, and the core's people as last shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeoplePicker {
    typed: String,
    people: PeopleVm,
    /// Enter was pressed with no single person to mean, and nothing was typed since.
    unclear: bool,
}

impl PeoplePicker {
    /// Take the core's search.
    pub fn show(&mut self, people: &PeopleVm) {
        self.people = people.clone();
    }

    /// Take the field's new text.
    pub fn edit(&mut self, typed: String) {
        self.typed = typed;
        self.unclear = false;
    }

    #[must_use]
    pub fn typed(&self) -> &str {
        &self.typed
    }

    /// `user`, if the search found them.
    #[must_use]
    pub fn found(&self, user: &UserId) -> Option<&FoundPerson> {
        self.people.people.iter().find(|person| person.user == *user)
    }

    /// Whom Enter means. Blank text is handed on, for the core to say what is missing; text
    /// that is not one person asks the user to pick.
    pub fn submit(&mut self) -> Option<String> {
        let typed = self.typed.trim();
        if typed.is_empty() {
            return Some(String::new());
        }
        let only = self
            .people
            .only_match()
            .filter(|_| *self.people.query == *typed)
            .map(ToString::to_string);
        self.unclear = only.is_none();
        only
    }

    /// The pictures of the people listed.
    pub fn wanted_pictures(&self) -> impl Iterator<Item = Wanted> + '_ {
        self.people
            .people
            .iter()
            .filter_map(|person| person.avatar.as_ref())
            .map(|key| (MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
    }

    /// The field, named `id`, over the people it found.
    #[must_use]
    pub fn view<'a>(
        &'a self,
        id: &'static str,
        sends: Sends,
        pictures: &Pictures,
    ) -> Element<'a, Message> {
        self.view_among(id, sends, pictures, &WhoIsThere::new())
    }

    /// [`Self::view`], where nobody in `there` can be picked, and the list says why.
    #[must_use]
    pub fn view_among<'a>(
        &'a self,
        id: &'static str,
        sends: Sends,
        pictures: &Pictures,
        there: &WhoIsThere,
    ) -> Element<'a, Message> {
        let field = text_input(tr!("Name or @name:example.org"), &self.typed)
            .id(id)
            .on_input(sends.typed)
            .on_submit((sends.submit)());
        let mut lines = column![field].spacing(6);
        if !self.people.people.is_empty() {
            let rows = column(
                self.people
                    .people
                    .iter()
                    .map(|person| person_row(person, sends, pictures, there)),
            )
            .spacing(2);
            lines = lines.push(fling(scrollable(rows).height(Fit.max(LIST_HEIGHT)).spacing(look::space::BESIDE_BAR).boxed()));
        }
        let status = if self.unclear && !self.people.people.is_empty() {
            Some(tr(PICK_ONE))
        } else {
            self.people.status()
        };
        if let Some(status) = status {
            lines = lines.push(
                text(status)
                    .size(look::size::SMALL)
                    .style(look::quiet_text)
                    .boxed(),
            );
        }
        lines.boxed()
    }
}

fn person_row<'a>(
    person: &'a FoundPerson,
    sends: Sends,
    pictures: &Pictures,
    there: &WhoIsThere,
) -> Element<'a, Message> {
    let picture = person
        .avatar
        .as_ref()
        .and_then(|key| pictures.get(&MediaKey::new(Arc::clone(key)), PictureSize::Avatar));
    let mut names = column![text(person.name.as_ref()).size(look::size::BODY)];
    // Two people can share a name, so the id shows too, unless it is the name.
    if *person.name != *person.user.as_str() {
        names = names.push(
            text(person.user.as_str())
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed(),
        );
    }
    let line = row![
        disc(
            person.user.as_str(),
            &person.name,
            picture,
            look::space::LIST_AVATAR
        ),
        names,
    ]
    .spacing(10)
    .align_y(iced::Alignment::Center);
    if let Some(there) = there.get(&person.user) {
        let why = text(there.label())
            .size(look::size::SMALL)
            .style(look::quiet_text);
        return row![line.width(Fill), why]
            .spacing(10)
            .padding([4, 10])
            .align_y(iced::Alignment::Center)
            .boxed();
    }
    let pick = focusable_button(line, (sends.picked)(person.user.clone()))
        .width(Fill)
        .padding([4, 10])
        .style(look::ghost)
        .boxed();
    let Some(add) = sends.add else {
        return pick;
    };
    let add = focusable_button(text(tr(ADD)).size(look::size::SMALL), add(person.user.clone()));
    row![pick, add]
        .spacing(4)
        .align_y(iced::Alignment::Center)
        .boxed()
}

#[cfg(test)]
mod tests {
    use iced_test::simulator;

    use super::*;
    use crate::dialogs::DialogMsg;

    const SENDS: Sends = Sends {
        typed: |text| Message::Dialog(DialogMsg::User(text)),
        submit: || Message::Dialog(DialogMsg::Submit),
        picked: |user| Message::Dialog(DialogMsg::PickPerson(user)),
        add: None,
    };

    fn person(id: &str, name: &str) -> FoundPerson {
        FoundPerson {
            user: UserId::new(id),
            name: Arc::from(name),
            avatar: None,
        }
    }

    fn found(typed: &str, people: Vec<FoundPerson>) -> PeoplePicker {
        let mut picker = PeoplePicker::default();
        picker.edit(typed.to_owned());
        picker.show(&PeopleVm {
            query: Arc::from(typed.trim()),
            people: people.into(),
            ..PeopleVm::default()
        });
        picker
    }

    fn shows(picker: &PeoplePicker, words: &str) -> bool {
        let pictures = Pictures::default();
        simulator(picker.view("field", SENDS, &pictures))
            .find(words)
            .is_ok()
    }

    #[test]
    fn people_are_listed_by_name_and_id_and_a_click_picks_one() {
        let picker = found(
            "bo",
            vec![
                person("@bob:example.org", "Bob"),
                person("@bo:example.org", "@bo:example.org"),
            ],
        );
        for words in ["Bob", "@bob:example.org", "@bo:example.org"] {
            assert!(shows(&picker, words), "{words:?} is not shown");
        }
        let pictures = Pictures::default();
        let mut ui = simulator(picker.view("field", SENDS, &pictures));
        assert!(ui.click("Bob").is_ok());
        let sent: Vec<Message> = ui.into_messages().collect();
        assert_eq!(
            sent,
            [Message::Dialog(DialogMsg::PickPerson(UserId::new(
                "@bob:example.org"
            )))]
        );
    }

    #[test]
    fn enter_means_the_only_match_and_otherwise_asks_for_a_pick() {
        let bob = person("@bob:example.org", "Bob");
        let mut one = found(" bo ", vec![bob.clone()]);
        assert_eq!(one.submit().as_deref(), Some("@bob:example.org"));

        let mut two = found("bo", vec![bob, person("@bo:example.org", "Bo")]);
        assert_eq!(two.submit(), None);
        assert!(shows(&two, PICK_ONE));
        two.edit("bob".to_owned());
        assert!(!shows(&two, PICK_ONE), "typing on keeps the old complaint");
    }

    #[test]
    fn the_answer_to_older_text_is_not_what_enter_means() {
        let mut picker = found("bo", vec![person("@bob:example.org", "Bob")]);
        picker.edit("bob s".to_owned());
        assert_eq!(picker.submit(), None);
    }

    #[test]
    fn blank_text_is_handed_on_and_nobody_found_says_so() {
        assert_eq!(found("  ", Vec::new()).submit().as_deref(), Some(""));
        let mut nobody = found("zed", Vec::new());
        assert_eq!(nobody.submit(), None);
        assert!(shows(
            &nobody,
            "Nobody found. You can enter a whole user id, like @name:example.org."
        ));
    }

    #[test]
    fn the_listed_peoples_pictures_are_wanted() {
        let mut bob = person("@bob:example.org", "Bob");
        bob.avatar = Some(Arc::from("mxc://example.org/bob"));
        let picker = found("b", vec![bob, person("@bea:example.org", "Bea")]);
        let wanted: Vec<Wanted> = picker.wanted_pictures().collect();
        assert_eq!(
            wanted,
            [(MediaKey::new("mxc://example.org/bob"), PictureSize::Avatar)]
        );
    }
}
