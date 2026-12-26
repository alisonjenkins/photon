//! The room panel: the open room's picture, name, topic, encryption and size.
//!
//! It opens in the side panel ([`crate::side`]) from the timeline's Room info button, and
//! leads to the member list.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use iced::widget::text_editor;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::edit_room::RoomEdit;
use photon_api::invite::INVITE_MESSAGE_CHARS;
use photon_api::join_requests::Answer;
use photon_api::navigation::RailEntry;
use photon_api::navigation::RailItem;
use photon_api::people::PeopleVm;
use photon_api::room_info::RoomInfoVm;
use photon_api::room_notify::AlertSound;
use photon_api::room_notify::NotifyMode;
use photon_api::room_notify::RoomAlerts;
use photon_text::tr;
use photon_text::tr_in;

use crate::addresses::AddressesArea;
use crate::addresses::AddressesMsg;
use crate::attach::Chosen;
use crate::export::ExportArea;
use crate::field::marked;
use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::leave::LeaveArea;
use crate::look;
use crate::media::Pictures;
use crate::media::avatar_key;
use crate::media::Wanted;
use crate::people::PeoplePicker;
use crate::people::Sends;
use crate::room_access::AccessArea;
use crate::room_access::AccessMsg;
use crate::room_list::disc;
use crate::pack_editor::PackEditorArea;
use crate::room_rules::RulesArea;
use crate::room_rules::RulesMsg;
use crate::shell::Message;
use crate::side;
use crate::space_rooms::SpaceRoomsArea;

/// The name's field, which takes focus when editing starts.
pub const NAME_FIELD: &str = "room-info-name";

/// The invite search's field, which takes focus when it opens.
pub const INVITE_FIELD: &str = "room-info-invite";
/// The field over it for a message with the invite.
pub const INVITE_MESSAGE_FIELD: &str = "room-info-invite-message";

/// What stands in that field. The invite is not part of the encrypted chat.
const INVITE_MESSAGE_HINT: &str = "Message (optional, not encrypted)";

/// Shows how this device tells about the room.
pub const ON_THIS_COMPUTER: &str = "On this computer…";

/// Its choices for pop-ups.
pub const POP_UPS: &str = "Show";
pub const NO_POP_UPS: &str = "Don't show";

/// How big a space's panel is as a card.
const CARD: iced::Size = iced::Size::new(440.0, 560.0);

/// The room's picture across.
const PICTURE: f32 = 72.0;

/// Something about the room panel.
#[derive(Debug, Clone, PartialEq)]
pub enum RoomInfoMsg {
    /// The Room info button: open the open room's panel, or close it.
    Toggle,
    /// Open the panel of this space, as a card.
    Space(RoomId),
    /// The panel's Close.
    Close,
    /// A read of the room ended; `true` when the panel goes on following it.
    Read(bool),
    /// Tell about its messages like this on this device.
    Alerts(RoomAlerts),
    /// Show those choices, or put them away.
    ShowAlerts,
    /// Start changing the name and topic.
    Edit,
    /// Text typed into the name.
    Name(String),
    /// Something done in the topic.
    Topic(text_editor::Action),
    /// Save the name and topic.
    Save,
    /// Stop changing them.
    CancelEdit,
    /// Choose a new picture.
    ChoosePicture,
    /// The file chooser opened for this room answered.
    Chosen(RoomId, Chosen),
    RemovePicture,
    /// A save of the name and topic ended; `true` when it was saved.
    Saved(bool),
    /// Something about who may join and read.
    Access(AccessMsg),
    /// Something about what each role may do.
    Rules(RulesMsg),
    /// Something about the room's addresses.
    Addresses(AddressesMsg),
    /// Open the search for someone to invite, or close it.
    Invite,
    /// Text typed into the message that goes with an invite.
    InviteMessage(String),
    /// Text typed into that search.
    Person(String),
    /// Enter in that search.
    SubmitPerson,
    /// Invite this person.
    PickPerson(UserId),
    /// Answer someone who asks to join.
    Answer(UserId, Answer),
    /// An invite ended; `true` when it was sent.
    Invited(bool),
    /// Make the room notify as this, or as the account's default.
    Notify(Option<NotifyMode>),
    /// That was saved, or not; the panel says which.
    NotifySaved,
    /// A save of the picture or of who gets in ended; the panel says how.
    PanelSaved,
}

const fn send(message: RoomInfoMsg) -> Message {
    Message::RoomInfo(message)
}

/// The name and topic as they are being changed.
#[derive(Debug)]
struct Form {
    name: String,
    topic: text_editor::Content,
}

/// The open panel as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct RoomInfoArea {
    panel: Option<RoomInfoVm>,
    /// The panel is a space's, shown as a card: no chat stands beside it.
    space: bool,
    form: Option<Form>,
    /// The search for someone to invite, while it is open.
    invite: Option<PeoplePicker>,
    /// The message that goes with the invites.
    invite_message: String,
    /// The choices for this device are shown.
    alerts: bool,
    /// Why no picture was chosen.
    choose_failure: Option<String>,
    /// The spaces the room is in, and the entry the room list shows.
    spaces: (Vec<RailItem>, RailEntry),
    /// The lists of who may join and read.
    access: AccessArea,
    /// The list of what each role may do.
    rules: RulesArea,
    /// The room's addresses.
    addresses: AddressesArea,
}

impl RoomInfoArea {
    /// Keep the open panel, or nothing once it closes.
    pub fn show(&mut self, panel: Option<&RoomInfoVm>) {
        let room = |panel: Option<&RoomInfoVm>| panel.map(|panel| panel.room.clone());
        if room(panel) != room(self.panel.as_ref()) {
            self.form = None;
            self.stop_inviting();
            self.alerts = false;
            self.choose_failure = None;
            self.access = AccessArea::default();
            self.rules = RulesArea::default();
            self.addresses = AddressesArea::default();
        }
        self.panel = panel.cloned();
    }

    /// Show the choices for this device, or put them away.
    pub const fn toggle_alerts(&mut self) {
        self.alerts = !self.alerts;
    }

    /// Whether the panel about to open is a space's.
    pub const fn set_space(&mut self, space: bool) {
        self.space = space;
    }

    /// A space's panel is open.
    #[must_use]
    pub const fn is_space(&self) -> bool {
        self.space && self.panel.is_some()
    }

    /// Take the spaces the panel's room is in, and the entry the room list shows.
    pub fn show_spaces(&mut self, spaces: Vec<RailItem>, shown: RailEntry) {
        self.spaces = (spaces, shown);
    }

    /// The name and topic are being changed.
    #[must_use]
    pub const fn is_editing(&self) -> bool {
        self.form.is_some()
    }

    /// Start changing the name and topic, from what they are now.
    pub fn edit(&mut self) {
        self.form = self.panel.as_ref().map(|panel| Form {
            name: panel.name.to_string(),
            topic: text_editor::Content::with_text(panel.topic.as_deref().unwrap_or_default()),
        });
    }

    /// Stop changing them.
    pub fn stop_editing(&mut self) {
        self.form = None;
    }

    pub fn type_name(&mut self, name: String) {
        if let Some(form) = &mut self.form {
            form.name = name;
        }
    }

    pub fn type_topic(&mut self, action: text_editor::Action) {
        if let Some(form) = &mut self.form {
            form.topic.perform(action);
        }
    }

    /// The search for someone to invite is open.
    #[must_use]
    pub const fn is_inviting(&self) -> bool {
        self.invite.is_some()
    }

    /// Open that search, empty. The message stays, for the next person.
    pub fn start_inviting(&mut self) {
        self.invite = Some(PeoplePicker::default());
    }

    pub fn stop_inviting(&mut self) {
        self.invite = None;
        self.invite_message.clear();
    }

    /// Take the message for the invites, as far as it is not too long.
    pub fn type_invite_message(&mut self, typed: &str) {
        self.invite_message = typed.chars().take(INVITE_MESSAGE_CHARS).collect();
    }

    #[must_use]
    pub fn invite_message(&self) -> &str {
        &self.invite_message
    }

    /// Take the core's people search.
    pub fn show_people(&mut self, people: &PeopleVm) {
        if let Some(picker) = &mut self.invite {
            picker.show(people);
        }
    }

    pub fn type_person(&mut self, typed: String) {
        if let Some(picker) = &mut self.invite {
            picker.edit(typed);
        }
    }

    /// Whom Enter in the search means, if that is one person.
    pub fn submitted_person(&mut self) -> Option<UserId> {
        let picked = self.invite.as_mut()?.submit()?;
        (!picked.is_empty()).then(|| UserId::new(picked))
    }

    /// Say why no picture was chosen; `None` once one is.
    pub fn choosing_ended(&mut self, failure: Option<String>) {
        self.choose_failure = failure;
    }

    /// The lists of who may join and read.
    pub const fn access_mut(&mut self) -> &mut AccessArea {
        &mut self.access
    }

    /// The list of what each role may do.
    pub const fn rules_mut(&mut self) -> &mut RulesArea {
        &mut self.rules
    }

    /// The room's addresses.
    pub const fn addresses_mut(&mut self) -> &mut AddressesArea {
        &mut self.addresses
    }

    /// The name and topic as typed, each only if this account may change it.
    #[must_use]
    pub fn edits(&self) -> Vec<RoomEdit> {
        let (Some(panel), Some(form)) = (&self.panel, &self.form) else {
            return Vec::new();
        };
        [
            RoomEdit::Name(form.name.clone()),
            RoomEdit::Topic(form.topic.text()),
        ]
        .into_iter()
        .filter(|edit| panel.may.allows(edit))
        .collect()
    }

    /// The room whose panel is open.
    #[must_use]
    pub fn room(&self) -> Option<&RoomId> {
        self.panel.as_ref().map(|panel| &panel.room)
    }

    /// A panel is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.panel.is_some()
    }

    /// The room's picture, at avatar size, while the panel is open.
    #[must_use]
    pub fn wanted_picture(&self) -> Option<Wanted> {
        avatar_key(self.panel.as_ref()?.avatar.as_ref())
    }

    /// Every picture the panel shows.
    pub fn wanted_pictures(&self) -> impl Iterator<Item = Wanted> + '_ {
        let found = self.invite.iter().flat_map(PeoplePicker::wanted_pictures);
        let asking = self.panel.iter().flat_map(|panel| panel.requests.people.iter());
        let asking = asking.filter_map(|person| avatar_key(person.avatar.as_ref()));
        self.wanted_picture().into_iter().chain(found).chain(asking)
    }

    /// The button that opens the search, and the search. An account that may not invite gets
    /// neither.
    fn invite_lines(
        &self,
        panel: &RoomInfoVm,
        pictures: &Pictures,
    ) -> Vec<Element<'_, Message>> {
        if !panel.may_invite {
            return Vec::new();
        }
        let label = if self.is_inviting() {
            tr!("Done inviting")
        } else {
            tr!("Invite")
        };
        let button = focusable_button(text(label).size(look::size::BODY), send(RoomInfoMsg::Invite))
            .style(look::secondary)
            .boxed();
        let mut lines = vec![button];
        if let Some(picker) = &self.invite {
            let with_message = !self.invite_message.trim().is_empty();
            let sends = Sends {
                typed: |typed| send(RoomInfoMsg::Person(typed)),
                submit: || send(RoomInfoMsg::SubmitPerson),
                picked: |user| send(RoomInfoMsg::PickPerson(user)),
                add: None,
            };
            lines.push(
                text_input(tr(INVITE_MESSAGE_HINT), &self.invite_message)
                    .id(INVITE_MESSAGE_FIELD)
                    .on_input(|typed| send(RoomInfoMsg::InviteMessage(typed)))
                    .style(look::field)
                    .boxed(),
            );
            lines.push(picker.view_among(INVITE_FIELD, sends, pictures, &panel.there));
            lines.extend(panel.invite_note(with_message).map(|note| {
                text(note)
                    .size(look::size::SMALL)
                    .style(look::quiet_text)
                    .width(Fill)
                    .boxed()
            }));
            lines.extend(
                panel
                    .invite
                    .line()
                    .map(|line| text(line).size(look::size::SMALL).width(Fill).boxed()),
            );
        }
        lines
    }

    /// The open panel beside the chat, or nothing when none is open there. `forum` offers to
    /// make the room a forum, or a chat again, while it is edited.
    #[must_use]
    pub fn view<'a>(
        &'a self,
        pictures: &Pictures,
        forum: Option<Element<'a, Message>>,
    ) -> Option<Element<'a, Message>> {
        (!self.space)
            .then(|| self.page(pictures, Vec::new(), forum))
            .flatten()
    }

    /// A space's panel with its `rooms`, as a card.
    #[must_use]
    pub fn card<'a>(
        &'a self,
        pictures: &Pictures,
        rooms: &'a SpaceRoomsArea,
    ) -> Option<Element<'a, Message>> {
        let lines = || self.page(pictures, rooms.lines(pictures), None);
        let page = self.space.then(lines).flatten()?;
        let card = container(page).width(CARD.width).height(CARD.height);
        Some(card.boxed())
    }

    /// The panel, with `rooms` under the people of a space and `forum` under
    /// what is edited.
    fn page<'a>(
        &'a self,
        pictures: &Pictures,
        rooms: Vec<Element<'a, Message>>,
        forum: Option<Element<'a, Message>>,
    ) -> Option<Element<'a, Message>> {
        let panel = self.panel.as_ref()?;
        let picture = self
            .wanted_picture()
            .and_then(|(key, size)| pictures.get(&key, size));
        let quiet = |words: String| {
            text(words)
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .width(Fill)
                .boxed()
        };
        let mut lines = Column::<Element<'_, Message>>::new()
            .push(disc(panel.room.as_str(), &panel.name, picture, PICTURE))
            .extend(picture_buttons(panel))
            .extend(self.form.as_ref().map_or_else(
                || about_lines(panel),
                |form| form_lines(form, panel),
            ))
            // With the rest of what a room is, and out of the way of leaving it.
            .extend(forum.filter(|_| self.form.is_some()))
            .spacing(10);
        if panel.saving {
            lines = lines.push(quiet(tr!("Saving…").to_owned()));
        }
        let failure = panel.save_failure.map(|failure| failure.to_string());
        if let Some(why) = self.choose_failure.clone().or(failure) {
            lines = lines.push(text(why).size(look::size::SMALL).width(Fill).boxed());
        }
        if panel.loading {
            lines = lines.push(quiet(tr!("Loading the room…").to_owned()));
        } else if panel.failed {
            lines = lines.push(quiet(tr!("The room's details could not be loaded.").to_owned()));
        } else if !self.space {
            lines = lines.push(quiet(panel.encryption_line().to_owned()));
        }
        lines = lines.extend(self.access.view(panel, self.space));
        if panel.access.is_some() {
            let openers = row![RulesArea::opener(), AddressesArea::opener()].spacing(8);
            lines = lines.push(openers.wrap().boxed());
        }
        lines = lines.extend(self.rules.view(panel, self.space));
        lines = lines.extend(self.addresses.view(panel));
        if let Some(people) = panel.people_line().filter(|_| self.space) {
            lines = lines.push(quiet(people));
        } else if let Some(people) = panel.people_line() {
            let people =
                focusable_button(text(people).size(look::size::BODY), Message::OpenMembers)
                    .style(look::secondary)
                    .boxed();
            // Beside it, so that leaving stays in view in a low window.
            let people = row![people].extend(self.access.delete_opener(panel));
            lines = lines.push(people.spacing(8).align_y(Center).boxed());
        }
        lines = lines.extend(crate::join_requests::lines(panel, pictures));
        lines = lines.extend(space_lines(&self.spaces.0, &self.spaces.1));
        lines = lines.extend(self.invite_lines(panel, pictures));
        lines = lines.extend(rooms);
        // Nobody writes in a space, so nothing in it notifies and there is no chat to export.
        if !self.space {
            lines = lines.extend(notify_lines(panel));
            lines = lines.extend(alert_lines(panel, self.alerts));
        }
        let (title, close, leave) = if self.space {
            (tr!("Space settings"), tr!("Close"), tr!("Leave space"))
        } else {
            (tr!("Room info"), tr!("Close room info"), tr!("Leave room"))
        };
        // Beside each other, so that leaving stays in view in a low window.
        let export = (!self.space).then(|| ExportArea::opener(panel.room.clone()));
        let leave = LeaveArea::opener(leave, panel.room.clone());
        lines = lines.push(row![].extend(export).push(leave).spacing(8).boxed());
        Some(side::page(
            title.to_owned(),
            close,
            Message::RoomInfo(RoomInfoMsg::Close),
            lines.boxed(),
        ))
    }
}

fn small(label: &'static str, message: RoomInfoMsg) -> Element<'static, Message> {
    focusable_button(text(label).size(look::size::SMALL), send(message))
        .style(look::ghost)
        .boxed()
}

/// The spaces the room is in. Pressing one shows its rooms in the room list.
fn space_lines<'a>(spaces: &'a [RailItem], shown: &RailEntry) -> Option<Element<'a, Message>> {
    if spaces.is_empty() {
        return None;
    }
    let rows = spaces.iter().map(|space| {
        focusable_button(
            text(space.title.to_string()).size(look::size::BODY),
            Message::ShowRailEntry(space.entry.clone()),
        )
        .width(Fill)
        .padding([5, 10])
        .style(if space.entry == *shown {
            look::selected_row
        } else {
            look::plain_row
        })
        .boxed()
    });
    let label = if spaces.len() == 1 { tr_in("a room", "Space") } else { tr!("Spaces") };
    let heading = text(label).size(look::size::SMALL).width(Fill).boxed();
    Some(
        Column::with_children(std::iter::once(heading).chain(rows))
            .spacing(2)
            .boxed(),
    )
}

/// Which messages notify, once the room is read.
fn notify_lines(panel: &RoomInfoVm) -> Vec<Element<'_, Message>> {
    let Some(notify) = panel.notify else {
        return Vec::new();
    };
    let words = |words| text(words).size(look::size::SMALL).width(Fill).boxed();
    // The button is beside the heading, so that leaving stays in view in a low window.
    let mut heading = row![words(tr!("Notifications"))].align_y(Center);
    if notify.mode() != NotifyMode::Mute {
        let words = text(tr(ON_THIS_COMPUTER)).size(look::size::SMALL);
        heading = heading.push(
            focusable_button(words, send(RoomInfoMsg::ShowAlerts))
                .padding([0, 6])
                .style(look::ghost)
                .boxed(),
        );
    }
    let mut lines = vec![heading.boxed()];
    let choices = std::iter::once((None, notify.default_label()))
        .chain(NotifyMode::ALL.map(|mode| (Some(mode), mode.label())));
    let rows = choices.map(|(choice, label)| {
        choice_row(label, notify.chosen == choice, RoomInfoMsg::Notify(choice))
    });
    lines.push(Column::with_children(rows).spacing(2).boxed());
    if panel.notify_failed {
        lines.push(words(
            tr!("The notification choice could not be saved. The log has details."),
        ));
    }
    lines
}

/// Whether this device pops up and sounds for them, once asked for; nothing for a room that
/// never notifies.
fn alert_lines(panel: &RoomInfoVm, open: bool) -> Vec<Element<'_, Message>> {
    if !open || panel.notify.is_none_or(|notify| notify.mode() == NotifyMode::Mute) {
        return Vec::new();
    }
    let alerts = panel.alerts;
    let words = |words| text(words).size(look::size::SMALL).width(Fill).boxed();
    let pop_ups = [(true, tr(POP_UPS)), (false, tr(NO_POP_UPS))].map(|(pop_ups, label)| {
        let choice = RoomInfoMsg::Alerts(RoomAlerts { pop_ups, ..alerts });
        choice_row(label, alerts.pop_ups == pop_ups, choice)
    });
    let sounds = AlertSound::ALL.map(|sound| {
        let choice = RoomInfoMsg::Alerts(RoomAlerts { sound, ..alerts });
        choice_row(sound.label(), alerts.sound == sound, choice)
    });
    vec![
        words(tr!("Pop-ups")),
        Column::with_children(pop_ups).spacing(2).boxed(),
        words(tr!("Sound")),
        Column::with_children(sounds).spacing(2).boxed(),
    ]
}

/// One choice of several, lit while `chosen`.
fn choice_row<'a>(label: &'static str, chosen: bool, choice: RoomInfoMsg) -> Element<'a, Message> {
    focusable_button(text(label).size(look::size::BODY), send(choice))
        .width(Fill)
        .padding([5, 10])
        .style(if chosen {
            look::selected_row
        } else {
            look::plain_row
        })
        .boxed()
}

/// Change and Remove under the picture, for an account that may.
fn picture_buttons(panel: &RoomInfoVm) -> Option<Element<'_, Message>> {
    if !panel.may.picture || panel.saving {
        return None;
    }
    let mut buttons = row![small(tr!("Change picture"), RoomInfoMsg::ChoosePicture)].spacing(4);
    if panel.avatar.is_some() {
        buttons = buttons.push(small(tr!("Remove picture"), RoomInfoMsg::RemovePicture));
    }
    Some(buttons.boxed())
}

/// The name and topic as they are, and Edit for an account that may change either.
fn about_lines(panel: &RoomInfoVm) -> Vec<Element<'_, Message>> {
    let mut lines = vec![
        text(panel.name.to_string())
            .size(look::size::TITLE)
            .width(Fill)
            .boxed(),
    ];
    if let Some(topic) = &panel.topic {
        lines.push(
            text(topic.to_string())
                .size(look::size::BODY)
                .width(Fill)
                .boxed(),
        );
    }
    let edit =
        (panel.may.name || panel.may.topic).then(|| small(tr!("Edit"), RoomInfoMsg::Edit).boxed());
    // Beside each other, so that leaving stays in view in a low window.
    let packs = PackEditorArea::opener(panel.room.clone());
    lines.push(row![].extend(edit).push(packs).spacing(8).boxed());
    lines
}

/// A field for each of the name and topic this account may change, then Save and Cancel.
fn form_lines<'a>(form: &'a Form, panel: &'a RoomInfoVm) -> Vec<Element<'a, Message>> {
    let label = |words| text(words).size(look::size::SMALL).boxed();
    let mut lines = Vec::new();
    if panel.may.name {
        lines.push(label(tr!("Name")));
        lines.push(
            text_input(tr!("Room name"), &form.name)
                .id(NAME_FIELD)
                .on_input(|name| send(RoomInfoMsg::Name(name)))
                .on_submit(send(RoomInfoMsg::Save))
                .boxed(),
        );
    }
    if panel.may.topic {
        lines.push(label(tr!("Topic")));
        lines.push(
            marked(
                text_editor(&form.topic)
                    .placeholder(tr!("What the room is about"))
                    .on_action(|action| send(RoomInfoMsg::Topic(action))),
                tr!("Topic"),
                form.topic.text(),
            )
            .boxed(),
        );
    }
    if !panel.saving {
        lines.push(
            row![
                focusable_button(text(tr!("Save")), send(RoomInfoMsg::Save)).style(look::primary),
                small(tr!("Cancel"), RoomInfoMsg::CancelEdit),
            ]
            .spacing(8)
            .boxed(),
        );
    }
    lines
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photon_api::addresses::AddressesVm;
    use photon_api::edit_room::RoomEditPowers;
    use photon_api::invite::InviteState;
    use photon_api::join_requests::JoinRequestsVm;
    use photon_api::media::MediaKey;

    use iced_test::simulator;

    use super::*;

    fn panel() -> RoomInfoVm {
        RoomInfoVm {
            room: RoomId::new("!room:example.org"),
            name: Arc::from("General"),
            topic: Some(Arc::from("Plans and lunch")),
            avatar: Some(Arc::from("mxc://example.org/room")),
            encrypted: Some(true),
            access: None,
            spaces: Arc::default(),
            rules: Arc::default(),
            addresses: AddressesVm::default(),
            people: Some(3),
            bots: 0,
            direct: false,
            loading: false,
            failed: false,
            may: RoomEditPowers::default(),
            saving: false,
            save_failure: None,
            may_invite: false,
            invite: InviteState::Idle,
            there: Arc::default(),
            requests: JoinRequestsVm::default(),
            notify: None,
            notify_saving: false,
            notify_failed: false,
            alerts: RoomAlerts::default(),
        }
    }

    #[test]
    fn pop_ups_and_sound_are_offered_unless_the_room_is_muted() {
        let notifies = |chosen| RoomInfoVm {
            notify: Some(photon_api::room_notify::RoomNotify {
                chosen,
                usual: NotifyMode::All,
            }),
            ..panel()
        };
        let pressed = |panel: &RoomInfoVm, words: &str| {
            let mut area = RoomInfoArea::default();
            area.show(Some(panel));
            area.toggle_alerts();
            let pictures = Pictures::default();
            let mut ui = iced_test::Simulator::with_size(
                iced::Settings::default(),
                (270.0, 2000.0),
                area.view(&pictures, None)?,
            );
            ui.click(words).ok()?;
            ui.into_messages().find_map(|message| match message {
                Message::RoomInfo(RoomInfoMsg::Alerts(alerts)) => Some(alerts),
                _ => None,
            })
        };
        let usual = RoomAlerts::default();
        let all = notifies(None);
        assert_eq!(
            pressed(&all, NO_POP_UPS),
            Some(RoomAlerts {
                pop_ups: false,
                ..usual
            })
        );
        assert_eq!(
            pressed(&all, AlertSound::Never.label()),
            Some(RoomAlerts {
                sound: AlertSound::Never,
                ..usual
            })
        );
        assert_eq!(pressed(&notifies(Some(NotifyMode::Mute)), NO_POP_UPS), None);
    }

    fn shows(panel: &RoomInfoVm, words: &str) -> bool {
        let mut area = RoomInfoArea::default();
        area.show(Some(panel));
        area.view(&Pictures::default(), None)
            .is_some_and(|view| simulator(view).find(words).is_ok())
    }

    #[test]
    fn an_open_panel_shows_what_the_room_is() {
        for words in [
            "General",
            "Plans and lunch",
            "3 people",
            panel().encryption_line(),
        ] {
            assert!(shows(&panel(), words), "the panel does not show {words:?}");
        }
    }

    #[test]
    fn a_panel_still_loading_says_nothing_about_encryption() {
        let loading = RoomInfoVm {
            encrypted: None,
            people: None,
            loading: true,
            ..panel()
        };
        assert!(shows(&loading, "Loading the room…"));
        assert!(!shows(&loading, loading.encryption_line()));
    }

    #[test]
    fn only_what_the_account_may_change_is_offered() {
        for button in ["Edit", "Change picture", "Remove picture"] {
            assert!(!shows(&panel(), button), "{button:?} without the power");
        }
        let may = |may| RoomInfoVm { may, ..panel() };
        let topic = may(RoomEditPowers {
            topic: true,
            ..RoomEditPowers::default()
        });
        assert!(shows(&topic, "Edit") && !shows(&topic, "Change picture"));
        let mut area = RoomInfoArea::default();
        area.show(Some(&topic));
        area.edit();
        assert_eq!(area.edits(), [RoomEdit::Topic("Plans and lunch".to_owned())]);

        let picture = may(RoomEditPowers {
            picture: true,
            ..RoomEditPowers::default()
        });
        assert!(shows(&picture, "Remove picture") && !shows(&picture, "Edit"));
    }

    #[test]
    fn another_rooms_panel_does_not_keep_what_was_typed() {
        let mut area = RoomInfoArea::default();
        area.show(Some(&panel()));
        area.edit();
        area.show(Some(&panel()));
        assert!(area.is_editing(), "a change to the same room ended the edit");
        area.show(Some(&RoomInfoVm {
            room: RoomId::new("!other:example.org"),
            ..panel()
        }));
        assert!(!area.is_editing());
    }

    #[test]
    fn a_failed_read_is_said() {
        let failed = RoomInfoVm {
            encrypted: None,
            people: None,
            failed: true,
            ..panel()
        };
        assert!(shows(&failed, "The room's details could not be loaded."));
    }

    #[test]
    fn the_picture_is_wanted_only_while_the_panel_is_open() {
        let mut area = RoomInfoArea::default();
        assert_eq!(area.wanted_picture(), None);
        area.show(Some(&panel()));
        assert_eq!(
            area.wanted_picture().map(|(key, _)| key),
            Some(MediaKey::new(Arc::from("mxc://example.org/room")))
        );
    }
}
