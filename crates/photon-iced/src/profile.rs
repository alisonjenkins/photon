//! A person's profile card (spec 018).
//!
//! It shows who they are, their status, about text, time zone and the rooms the viewer shares
//! with them. It opens on the cards layer when a sender's name is clicked and fills in as their
//! server answers.

use iced::Element;
use iced::Widget as _;
use iced::widget::{column, row, scrollable, text, text_input};
use photon_api::frontend::ProfileView;
use photon_api::profiles::{ProfileCardVm, ProfileEdit, ProfileSaveFailure, StatusVm};

use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// The open card as the iced GUI draws it, and the editor over one's own card.
#[derive(Debug, Default)]
pub struct ProfileArea {
    card: Option<ProfileCardVm>,
    draft: Option<Draft>,
}

/// A field of the profile editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditField {
    Name,
    TimeZone,
    About,
    StatusEmoji,
    StatusText,
}

/// Something on the profile editor, or a save it started that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileMsg {
    /// Open the editor over one's own card.
    Edit,
    Field(EditField, String),
    Save,
    Cancel,
    Saved(Result<(), ProfileSaveFailure>),
}

/// The editor's fields as typed, and what they started from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Fields {
    name: String,
    time_zone: String,
    about: String,
    emoji: String,
    status: String,
}

#[derive(Debug, Clone, Default)]
struct Draft {
    typed: Fields,
    shown: Fields,
    saving: bool,
    failure: Option<String>,
}

impl Fields {
    fn of(card: &ProfileCardVm) -> Self {
        let own = |value: Option<&std::sync::Arc<str>>| {
            value.map(ToString::to_string).unwrap_or_default()
        };
        // The global name: under a room nickname when one hides it, else the title unless
        // that is only the user id.
        let title = (card.title.as_ref() != card.user.as_str()).then_some(&card.title);
        let name = own(card.also_known_as.as_ref().or(title));
        let status = card.status.as_ref();
        Self {
            name,
            time_zone: own(card.time_zone.as_ref()),
            about: own(card.about.as_ref()),
            emoji: own(status.and_then(|status| status.emoji.as_ref())),
            status: own(status.and_then(|status| status.text.as_ref())),
        }
    }

    const fn field(&mut self, field: EditField) -> &mut String {
        match field {
            EditField::Name => &mut self.name,
            EditField::TimeZone => &mut self.time_zone,
            EditField::About => &mut self.about,
            EditField::StatusEmoji => &mut self.emoji,
            EditField::StatusText => &mut self.status,
        }
    }

    /// The edits that turn `shown` into these fields, one per changed field.
    fn edits_from(&self, shown: &Self) -> Vec<ProfileEdit> {
        let some = |text: &str| Some(text.to_owned());
        let mut edits = Vec::new();
        if self.name != shown.name {
            edits.push(ProfileEdit::DisplayName(some(&self.name)));
        }
        if self.time_zone != shown.time_zone {
            edits.push(ProfileEdit::TimeZone(some(&self.time_zone)));
        }
        if self.about != shown.about {
            edits.push(ProfileEdit::About(some(&self.about)));
        }
        if self.emoji != shown.emoji || self.status != shown.status {
            edits.push(ProfileEdit::Status {
                emoji: some(&self.emoji),
                text: some(&self.status),
            });
        }
        edits
    }
}

impl ProfileView for ProfileArea {
    fn show_profile(&mut self, card: Option<&ProfileCardVm>) {
        if card.is_none() {
            self.draft = None;
        }
        self.card = card.cloned();
    }
}

impl ProfileArea {
    /// A card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// Apply an editor message; returns the edits a Save asks the core to make, in order.
    pub fn update(&mut self, message: ProfileMsg) -> Vec<ProfileEdit> {
        match message {
            ProfileMsg::Edit => {
                if let Some(card) = self.card.as_ref().filter(|card| card.is_me) {
                    let shown = Fields::of(card);
                    self.draft = Some(Draft {
                        typed: shown.clone(),
                        shown,
                        ..Draft::default()
                    });
                }
            }
            ProfileMsg::Field(field, value) => {
                if let Some(draft) = self.draft.as_mut() {
                    *draft.typed.field(field) = value;
                }
            }
            ProfileMsg::Cancel | ProfileMsg::Saved(Ok(())) => self.draft = None,
            ProfileMsg::Saved(Err(failure)) => {
                if let Some(draft) = self.draft.as_mut() {
                    draft.saving = false;
                    draft.failure = Some(failure.to_string());
                }
            }
            ProfileMsg::Save => {
                let Some(draft) = self.draft.as_mut().filter(|draft| !draft.saving) else {
                    return Vec::new();
                };
                let edits = draft.typed.edits_from(&draft.shown);
                if edits.is_empty() {
                    self.draft = None;
                } else {
                    draft.saving = true;
                    draft.failure = None;
                }
                return edits;
            }
        }
        Vec::new()
    }

    /// The editor is open.
    #[must_use]
    pub const fn is_editing(&self) -> bool {
        self.draft.is_some()
    }

    /// The open card, or the editor over it, or nothing when no card is open.
    #[must_use]
    pub fn view(&self) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        if let Some(draft) = &self.draft {
            return Some(editor(draft));
        }
        let mut lines = column![text(card.title.as_ref()).size(22)].spacing(6);
        if card.title.as_ref() != card.user.as_str() {
            lines = lines.push(text(card.user.as_str()).size(12).boxed());
        }
        if let Some(pronouns) = &card.pronouns {
            lines = lines.push(text(pronouns.as_ref()).size(12).boxed());
        }
        if let Some(name) = &card.also_known_as {
            lines = lines.push(text(format!("Also known as {name}")).size(12).boxed());
        }
        if card.is_me {
            lines = lines.push(text("This is you").size(12).boxed());
        }
        if let Some(status) = card.status.as_ref().and_then(status_line) {
            lines = lines.push(text(status).boxed());
        }
        if let Some(about) = &card.about {
            lines = lines.push(
                column![text("About me").size(14), text(about.as_ref())]
                    .spacing(2)
                    .boxed(),
            );
        }
        if let Some(zone) = &card.time_zone {
            lines = lines.push(text(format!("Time zone: {zone}")).size(12).boxed());
        }
        if !card.mutual_rooms.is_empty() {
            let rooms = card.mutual_rooms.iter().fold(
                column![text("Rooms in common").size(14)].spacing(2),
                |rooms, room| rooms.push(text(room.name.as_ref()).size(12).boxed()),
            );
            lines = lines.push(rooms.boxed());
        }
        if card.loading {
            lines = lines.push(text("Loading profile…").size(12).boxed());
        }
        let close = focusable_button(text("Close profile"), Message::CloseProfile);
        let buttons = if card.is_me {
            row![
                focusable_button(text("Edit profile"), Message::Profile(ProfileMsg::Edit)),
                close
            ]
            .spacing(8)
        } else {
            row![close]
        };
        Some(scrollable(column![lines, buttons].spacing(12).padding(16).width(360)).boxed())
    }
}

/// The editor: each field, and Save and Cancel.
fn editor(draft: &Draft) -> Element<'_, Message> {
    fn field<'a>(
        label: &'static str,
        hint: &'static str,
        field: EditField,
        value: &'a str,
    ) -> Element<'a, Message> {
        column![
            text(label).size(14),
            text_input(hint, value)
                .on_input(move |value| Message::Profile(ProfileMsg::Field(field, value)))
                .on_submit(Message::Profile(ProfileMsg::Save)),
        ]
        .spacing(2)
        .boxed()
    }
    let typed = &draft.typed;
    let mut form = column![
        text("Edit profile").size(20),
        field("Name", "Your name", EditField::Name, &typed.name),
        field("Status emoji", "🎮", EditField::StatusEmoji, &typed.emoji),
        field(
            "Status",
            "What you're up to",
            EditField::StatusText,
            &typed.status
        ),
        field(
            "About me",
            "A line about you",
            EditField::About,
            &typed.about
        ),
        field(
            "Time zone",
            "Europe/London",
            EditField::TimeZone,
            &typed.time_zone
        ),
        row![
            focusable_button(text("Save"), Message::Profile(ProfileMsg::Save)),
            focusable_button(text("Cancel"), Message::Profile(ProfileMsg::Cancel)),
        ]
        .spacing(8),
    ]
    .spacing(8);
    if draft.saving {
        form = form.push(text("Saving…").size(12).boxed());
    }
    if let Some(failure) = &draft.failure {
        form = form.push(text(failure.as_str()).size(12).boxed());
    }
    scrollable(form.padding(16).width(360)).boxed()
}

/// A status as one line: its emoji, then its text, whichever are set.
fn status_line(status: &StatusVm) -> Option<String> {
    match (status.emoji.as_deref(), status.text.as_deref()) {
        (Some(emoji), Some(words)) => Some(format!("{emoji} {words}")),
        (Some(one), None) | (None, Some(one)) => Some(one.to_owned()),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use iced_test::simulator;
    use photon_api::profiles::MutualRoom;
    use photon_api::{RoomId, UserId};

    use super::*;

    fn shows(area: &ProfileArea, words: &str) -> bool {
        area.view()
            .is_some_and(|view| simulator(view).find(words).is_ok())
    }

    fn bob() -> ProfileCardVm {
        ProfileCardVm::opening(UserId::new("@bob:example.org"), None, false)
    }

    #[test]
    fn no_card_is_drawn_until_one_is_shown() {
        let area = ProfileArea::default();
        assert!(!area.is_open());
        assert!(area.view().is_none());
    }

    #[test]
    fn an_opening_card_shows_the_user_id_and_says_it_is_loading() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&bob()));
        assert!(area.is_open());
        assert!(shows(&area, "@bob:example.org"));
        assert!(shows(&area, "Loading profile…"));
        assert!(shows(&area, "Close profile"));
    }

    #[test]
    fn a_filled_card_shows_each_field_that_is_set() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&ProfileCardVm {
            title: Arc::from("Bobby"),
            also_known_as: Some(Arc::from("Bob")),
            status: Some(StatusVm {
                emoji: Some(Arc::from("🎮")),
                text: Some(Arc::from("Gaming")),
            }),
            about: Some(Arc::from("Likes trains")),
            pronouns: Some(Arc::from("he/him")),
            time_zone: Some(Arc::from("Europe/London")),
            mutual_rooms: Arc::from([MutualRoom {
                id: RoomId::new("!games:example.org"),
                name: Arc::from("Games"),
            }]),
            loading: false,
            ..bob()
        }));
        for words in [
            "Bobby",
            "@bob:example.org",
            "Also known as Bob",
            "🎮 Gaming",
            "Likes trains",
            "he/him",
            "Time zone: Europe/London",
            "Rooms in common",
            "Games",
        ] {
            assert!(shows(&area, words), "the card does not show {words:?}");
        }
        assert!(!shows(&area, "Loading profile…"));
        assert!(!shows(&area, "This is you"));
    }

    #[test]
    fn showing_none_closes_the_card() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&bob()));
        area.show_profile(None);
        assert!(!area.is_open());
    }

    #[test]
    fn a_status_with_only_text_or_only_an_emoji_shows_what_is_set() {
        let only = |emoji: Option<&str>, words: Option<&str>| {
            status_line(&StatusVm {
                emoji: emoji.map(Arc::from),
                text: words.map(Arc::from),
            })
        };
        assert_eq!(only(None, Some("Away")).as_deref(), Some("Away"));
        assert_eq!(only(Some("🌙"), None).as_deref(), Some("🌙"));
        assert_eq!(only(None, None), None);
    }

    fn me() -> ProfileCardVm {
        ProfileCardVm {
            title: Arc::from("Alice"),
            time_zone: Some(Arc::from("Europe/London")),
            loading: false,
            ..ProfileCardVm::opening(UserId::new("@alice:example.org"), None, true)
        }
    }

    #[test]
    fn only_my_own_card_offers_the_editor() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&bob()));
        assert!(!shows(&area, "Edit profile"));
        let _ = area.update(ProfileMsg::Edit);
        assert!(!area.is_editing(), "someone else's card opened the editor");

        area.show_profile(Some(&me()));
        assert!(shows(&area, "Edit profile"));
        let _ = area.update(ProfileMsg::Edit);
        assert!(area.is_editing());
        assert!(shows(&area, "Save"));
    }

    #[test]
    fn saving_asks_only_for_the_fields_that_changed() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&me()));
        let _ = area.update(ProfileMsg::Edit);
        let _ = area.update(ProfileMsg::Field(EditField::StatusText, "Gaming".into()));
        let _ = area.update(ProfileMsg::Field(EditField::Name, "Alice".into()));

        let edits = area.update(ProfileMsg::Save);
        assert_eq!(
            edits,
            [ProfileEdit::Status {
                emoji: Some(String::new()),
                text: Some("Gaming".into())
            }]
        );
        assert!(shows(&area, "Saving…"));
        assert!(
            area.update(ProfileMsg::Save).is_empty(),
            "a second save while one runs"
        );

        let _ = area.update(ProfileMsg::Saved(Ok(())));
        assert!(!area.is_editing());
    }

    #[test]
    fn a_save_with_nothing_changed_just_closes_the_editor() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&me()));
        let _ = area.update(ProfileMsg::Edit);
        assert!(area.update(ProfileMsg::Save).is_empty());
        assert!(!area.is_editing());
    }

    #[test]
    fn a_refused_save_keeps_the_editor_open_and_says_why() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&me()));
        let _ = area.update(ProfileMsg::Edit);
        let _ = area.update(ProfileMsg::Field(EditField::TimeZone, "not a zone".into()));
        let _ = area.update(ProfileMsg::Save);
        let _ = area.update(ProfileMsg::Saved(Err(ProfileSaveFailure::NotATimeZone)));
        assert!(area.is_editing());
        assert!(shows(&area, &ProfileSaveFailure::NotATimeZone.to_string()));
    }
}
