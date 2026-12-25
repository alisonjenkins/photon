//! The create-room and start-chat dialogs (spec 017, T033, rows 18 and 19), drawn as cards.
//!
//! The area keeps only what is being typed and which dialog is open. The core owns the rest:
//! it checks the text, runs one request of each kind at a time, and reports busy and refusals
//! in `RoomsVm`, which the card shows under its buttons. A made room or chat closes the card
//! and opens; a refused one leaves the card and its text as they were.

use iced::Widget as _;
use iced::widget::{column, container, row, text, text_input};
use iced::{Element, Fit};
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::keymap::Action;
use photon_api::keymap::KeymapVm;
use photon_api::people::PeopleVm;
use photon_api::rooms::{Activity, NewRoom, RoomPrivacy, RoomsFailure, RoomsVm};
use photon_text::tr;

use crate::chat_with::ChatWith;
use crate::explore::ExploreMsg;
use crate::focusable_button::focusable_button;
use crate::focusable_controls::focusable_radio;
use crate::icons::Icon;
use crate::join::JoinMsg;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::saved::SAVED_MESSAGES;
use crate::saved::SavedMsg;
use crate::shell::Message;
use crate::shortcuts::with_keys;

/// The first field of each dialog, which takes focus when it opens.
pub const NAME_FIELD: &str = "create-room-name";
pub const USER_FIELD: &str = "start-dm-user";

/// What the dialogs react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogMsg {
    /// Open the create-room dialog.
    OpenCreateRoom,
    /// Open the create-room dialog for a space.
    OpenCreateSpace,
    /// Open the start-chat dialog.
    OpenStartDm,
    /// Text typed into the room name.
    Name(String),
    /// Text typed into the room topic.
    Topic(String),
    Privacy(RoomPrivacy),
    /// Text typed into the field for the other person: a name to look for, or a user id.
    User(String),
    /// Start a chat with this person, picked from those the field found.
    PickPerson(UserId),
    /// Add this person, one of those the field found, to the people to chat with together.
    AddPerson(UserId),
    /// Take this person out of them again.
    RemovePerson(UserId),
    /// Send the open dialog: its button, or Enter in a field.
    Submit,
    /// The space asked for was made, or not.
    SpaceMade(Result<RoomId, RoomsFailure>),
    /// Close the open dialog without sending it.
    Cancel,
}

/// The create-room form as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct RoomForm {
    name: String,
    topic: String,
    privacy: RoomPrivacy,
}

impl RoomForm {
    fn request(&self) -> NewRoom {
        NewRoom {
            name: self.name.clone(),
            topic: self.topic.clone(),
            privacy: self.privacy,
            invite: Vec::new(),
        }
    }
}

/// What the create card says for a room, or for a space.
struct Words {
    title: &'static str,
    name: &'static str,
    topic: &'static str,
    private: &'static str,
    public: &'static str,
    submit: &'static str,
    busy: &'static str,
}

const ROOM: Words = Words {
    title: "Create a room",
    name: "Room name",
    topic: "What the room is about",
    private: tr!("Private: invite only, end-to-end encrypted"),
    public: tr!("Public: anyone can join; not encrypted"),
    submit: tr!("Create room"),
    busy: tr!("Creating the room..."),
};

const SPACE: Words = Words {
    title: "Create a space",
    name: "Space name",
    topic: tr!("What the space is for"),
    private: tr!("Private: invite only"),
    public: tr!("Public: anyone can find and join it"),
    submit: "Create space",
    busy: tr!("Creating the space..."),
};

/// The dialog that is open, with what was typed into it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Open {
    CreateRoom(RoomForm),
    /// The same form, for a space.
    CreateSpace(RoomForm),
    StartDm(ChatWith),
}

/// What the shell sends to the core for the open dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    CreateRoom(NewRoom),
    CreateSpace(NewRoom),
    StartDm(String),
    /// A chat with all of these people.
    StartGroup(Vec<String>),
}

/// The two dialogs as the iced GUI draws them.
#[derive(Debug, Default)]
pub struct DialogsArea {
    open: Option<Open>,
}

impl DialogsArea {
    /// Whether a dialog is open, so the cards layer draws it.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Take `message`. Returns the request to send when it asks to submit the open dialog.
    pub fn update(&mut self, message: DialogMsg) -> Option<Request> {
        match (message, &mut self.open) {
            (DialogMsg::OpenCreateRoom, _) => {
                self.open = Some(Open::CreateRoom(RoomForm::default()));
            }
            (DialogMsg::OpenCreateSpace, _) => {
                self.open = Some(Open::CreateSpace(RoomForm::default()));
            }
            (DialogMsg::OpenStartDm, _) => self.open = Some(Open::StartDm(ChatWith::default())),
            (DialogMsg::Cancel, _) => self.open = None,
            (
                DialogMsg::Name(value),
                Some(Open::CreateRoom(form) | Open::CreateSpace(form)),
            ) => form.name = value,
            (
                DialogMsg::Topic(value),
                Some(Open::CreateRoom(form) | Open::CreateSpace(form)),
            ) => form.topic = value,
            (
                DialogMsg::Privacy(value),
                Some(Open::CreateRoom(form) | Open::CreateSpace(form)),
            ) => form.privacy = value,
            (DialogMsg::User(value), Some(Open::StartDm(person))) => person.edit(value),
            (DialogMsg::PickPerson(user), Some(Open::StartDm(chat))) => return chat.pick(&user),
            (DialogMsg::AddPerson(user), Some(Open::StartDm(chat))) => chat.add(&user),
            (DialogMsg::RemovePerson(user), Some(Open::StartDm(chat))) => chat.remove(&user),
            (DialogMsg::Submit, Some(Open::CreateRoom(_))) => {
                return self.create_request().map(Request::CreateRoom);
            }
            (DialogMsg::Submit, Some(Open::CreateSpace(form))) => {
                return Some(Request::CreateSpace(form.request()));
            }
            (DialogMsg::Submit, Some(Open::StartDm(chat))) => return chat.submit(),
            (
                DialogMsg::Name(_)
                | DialogMsg::Topic(_)
                | DialogMsg::Privacy(_)
                | DialogMsg::User(_)
                | DialogMsg::PickPerson(_)
                | DialogMsg::AddPerson(_)
                | DialogMsg::RemovePerson(_)
                | DialogMsg::Submit
                | DialogMsg::SpaceMade(_),
                _,
            ) => {}
        }
        None
    }

    /// Take the core's people search.
    pub fn show_people(&mut self, people: &PeopleVm) {
        if let Some(Open::StartDm(person)) = &mut self.open {
            person.show(people);
        }
    }

    /// The pictures of the people the open dialog lists.
    #[must_use]
    pub fn wanted_pictures(&self) -> Vec<Wanted> {
        match &self.open {
            Some(Open::StartDm(person)) => person.wanted_pictures().collect(),
            _ => Vec::new(),
        }
    }

    /// Close whichever dialog is open.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// The create-room dialog's form as a request, while that dialog is open. The core trims
    /// the text and refuses a blank name.
    #[must_use]
    pub fn create_request(&self) -> Option<NewRoom> {
        let Some(Open::CreateRoom(form)) = &self.open else {
            return None;
        };
        Some(form.request())
    }

    /// The start-chat dialog's text as typed, while that dialog is open.
    #[must_use]
    pub fn user_id(&self) -> Option<&str> {
        match &self.open {
            Some(Open::StartDm(person)) => Some(person.typed()),
            _ => None,
        }
    }

    /// The open dialog's card, with where its request stands in `rooms`.
    #[must_use]
    pub fn card<'a>(
        &'a self,
        rooms: &'a RoomsVm,
        pictures: &Pictures,
    ) -> Option<Element<'a, Message>> {
        let card = match self.open.as_ref()? {
            Open::CreateRoom(form) => create_card(form, &ROOM, &rooms.create),
            Open::CreateSpace(form) => create_card(form, &SPACE, &rooms.create),
            Open::StartDm(person) => start_dm_card(person, &rooms.start_dm, pictures),
        };
        Some(
            container(card)
                .padding(16)
                .width(Fit.max(420))
                .style(container::bordered_box)
                .boxed(),
        )
    }

    /// The room list's buttons that open the dialogs and the cards that find rooms, with one
    /// for the rooms of `space` while its rooms are listed.
    #[must_use]
    pub fn openers(space: Option<&RoomId>, keys: &KeymapVm) -> Element<'static, Message> {
        let explore = |space: &RoomId| {
            let message = Message::Explore(ExploreMsg::Space(space.clone()));
            opener(tr!("More rooms in this space"), message)
        };
        let new_room = opener(tr!("New room"), dialog(DialogMsg::OpenCreateRoom));
        let start_chat = opener(tr!("Start chat"), dialog(DialogMsg::OpenStartDm));
        column![]
            .extend(space.map(explore))
            .push(with_keys(new_room, keys, Action::CreateRoom))
            .push(opener(tr!("Public rooms"), Message::Explore(ExploreMsg::Open)))
            .push(opener(tr!("Join room"), Message::Join(JoinMsg::Open)))
            .push(with_keys(start_chat, keys, Action::StartChat))
            .push(line(Icon::Star, SAVED_MESSAGES, Message::Saved(SavedMsg::Open)))
            .spacing(2)
            .boxed()
    }
}

/// A quiet row under the room list that opens a card: a plus sign and its `label`.
fn opener(label: &'static str, message: Message) -> Element<'static, Message> {
    line(Icon::Plus, label, message)
}

/// A quiet row of the room list that is not a room: an icon and its `label`.
pub fn line(icon: Icon, label: &'static str, message: Message) -> Element<'static, Message> {
    let line = iced::widget::row![
        crate::icons::tinted(icon, 14.0, crate::look::faint),
        text(label).size(crate::look::size::BODY),
    ]
    .spacing(10)
    .height(crate::look::space::ROW)
    .align_y(iced::Alignment::Center);
    focusable_button(line, message)
        .width(iced::Fill)
        .padding([0, 10])
        .style(crate::look::ghost)
        .boxed()
}

const fn dialog(message: DialogMsg) -> Message {
    Message::Dialog(message)
}

fn create_card<'a>(
    form: &'a RoomForm,
    words: &'static Words,
    activity: &'a Activity,
) -> Element<'a, Message> {
    let selected = Some(form.privacy);
    let privacy = |label, value| {
        focusable_radio(label, value, selected, |value| {
            dialog(DialogMsg::Privacy(value))
        })
    };
    column![
        text(tr(words.title)).size(20),
        text(tr!("Name")),
        text_input(tr(words.name), &form.name)
            .id(NAME_FIELD)
            .on_input(|value| dialog(DialogMsg::Name(value)))
            .on_submit(dialog(DialogMsg::Submit)),
        text(tr!("Topic (optional)")),
        text_input(tr(words.topic), &form.topic)
            .on_input(|value| dialog(DialogMsg::Topic(value)))
            .on_submit(dialog(DialogMsg::Submit)),
        privacy(tr(words.private), RoomPrivacy::Private),
        privacy(tr(words.public), RoomPrivacy::Public),
        buttons(tr(words.submit)),
        status(activity, tr(words.busy)),
    ]
    .spacing(8)
    .boxed()
}

fn start_dm_card<'a>(
    chat: &'a ChatWith,
    activity: &'a Activity,
    pictures: &Pictures,
) -> Element<'a, Message> {
    column![
        text(tr!("Start a chat")).size(20),
        text(tr!("Who with?")),
        chat.view(USER_FIELD, pictures),
        buttons(tr!("Start")),
        status(activity, tr!("Starting the chat...")),
    ]
    .spacing(8)
    .boxed()
}

fn buttons(submit: &'static str) -> Element<'static, Message> {
    row![
        focusable_button(text(submit), dialog(DialogMsg::Submit)),
        focusable_button(text(tr!("Cancel")), dialog(DialogMsg::Cancel)),
    ]
    .spacing(8)
    .boxed()
}

/// The line under the buttons: progress, then why the core refused.
fn status(activity: &Activity, busy: &'static str) -> Element<'static, Message> {
    text(status_text(activity, busy)).boxed()
}

/// What [`status`] says: `busy` while a request runs, else the core's refusal, else nothing.
fn status_text(activity: &Activity, busy: &'static str) -> String {
    match &activity.failure {
        _ if activity.busy => busy.to_owned(),
        Some(failure) => failure.to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photon_api::UserId;
    use photon_api::people::{FoundPerson, PeopleVm};
    use photon_api::rooms::{NewRoom, RoomPrivacy};

    use photon_api::rooms::{Activity, RoomsFailure};

    use super::{DialogMsg, DialogsArea, Request, status_text};

    #[test]
    fn the_status_shows_progress_then_the_refusal() {
        assert_eq!(status_text(&Activity::default(), "Busy"), "");
        let refused = Activity {
            failure: Some(RoomsFailure::NotSignedIn),
            ..Activity::default()
        };
        assert_eq!(status_text(&refused, "Busy"), "Sign in first.");
        let busy = Activity {
            busy: true,
            ..refused
        };
        assert_eq!(status_text(&busy, "Busy"), "Busy");
    }

    #[test]
    fn the_user_id_is_what_was_typed_while_the_chat_dialog_is_open() {
        let mut area = DialogsArea::default();
        assert_eq!(area.user_id(), None);
        let _ = area.update(DialogMsg::OpenStartDm);
        let _ = area.update(DialogMsg::User("@a:b".to_owned()));
        assert_eq!(area.user_id(), Some("@a:b"));
        let _ = area.update(DialogMsg::OpenCreateRoom);
        assert_eq!(area.user_id(), None);
    }

    #[test]
    fn submitting_the_create_dialog_sends_what_was_typed() {
        let mut area = DialogsArea::default();
        let _ = area.update(DialogMsg::OpenCreateRoom);
        let _ = area.update(DialogMsg::Name("Plans".to_owned()));
        let _ = area.update(DialogMsg::Topic("Next".to_owned()));
        let _ = area.update(DialogMsg::Privacy(RoomPrivacy::Public));

        assert_eq!(
            area.update(DialogMsg::Submit),
            Some(Request::CreateRoom(NewRoom {
                name: "Plans".to_owned(),
                topic: "Next".to_owned(),
                privacy: RoomPrivacy::Public,
                invite: Vec::new(),
            }))
        );
        assert!(
            area.is_open(),
            "submitting closes the card before the core answers"
        );
    }

    #[test]
    fn submitting_the_chat_dialog_sends_the_user_id() {
        let mut area = DialogsArea::default();
        let _ = area.update(DialogMsg::OpenStartDm);
        let _ = area.update(DialogMsg::User("@a:b".to_owned()));
        area.show_people(&found("@a:b"));

        assert_eq!(
            area.update(DialogMsg::Submit),
            Some(Request::StartDm("@a:b".to_owned()))
        );
    }

    fn found(id: &str) -> PeopleVm {
        PeopleVm {
            query: Arc::from(id),
            people: Arc::from([FoundPerson {
                user: UserId::new(id),
                name: Arc::from(id),
                avatar: None,
            }]),
            ..PeopleVm::default()
        }
    }

    #[test]
    fn a_picked_person_is_chatted_with_whatever_was_typed() {
        let mut area = DialogsArea::default();
        let pick = DialogMsg::PickPerson(UserId::new("@a:b"));
        assert_eq!(area.update(pick.clone()), None, "no dialog is open");
        let _ = area.update(DialogMsg::OpenStartDm);
        let _ = area.update(DialogMsg::User("an".to_owned()));
        assert_eq!(
            area.update(pick),
            Some(Request::StartDm("@a:b".to_owned()))
        );
    }

    #[test]
    fn text_for_the_other_dialog_is_ignored() {
        let mut area = DialogsArea::default();
        let _ = area.update(DialogMsg::OpenStartDm);
        let _ = area.update(DialogMsg::Name("Plans".to_owned()));

        assert_eq!(area.user_id(), Some(""));
        assert_eq!(area.create_request(), None);
    }

    #[test]
    fn nothing_is_sent_with_no_dialog_open() {
        let mut area = DialogsArea::default();
        assert_eq!(area.update(DialogMsg::Submit), None);
        assert_eq!(area.update(DialogMsg::User("@a:b".to_owned())), None);
        assert!(!area.is_open());
    }

    #[test]
    fn opening_starts_empty_and_cancel_closes() {
        let mut area = DialogsArea::default();
        let _ = area.update(DialogMsg::OpenStartDm);
        let _ = area.update(DialogMsg::User("@a:b".to_owned()));
        let _ = area.update(DialogMsg::Cancel);
        assert!(!area.is_open());

        let _ = area.update(DialogMsg::OpenStartDm);
        assert_eq!(area.user_id(), Some(""));
    }
}
