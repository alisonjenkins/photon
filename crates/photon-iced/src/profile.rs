//! A person's profile card (spec 018).
//!
//! It shows who they are, their status, about text, time zone and the rooms the viewer shares
//! with them. It opens on the cards layer when a sender's name is clicked and fills in as their
//! server answers. What it says of the person can be selected with the mouse and copied.

use std::sync::Arc;

use iced::Element;
use iced::Widget as _;
use iced::widget::{column, row, scrollable, text};
use photon_api::frontend::ProfileView;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::ring_in::RingIn;
use photon_api::profiles::MyPresenceVm;
use photon_api::profiles::PresenceChoice;
use photon_api::profiles::{
    ProfileCardVm, ProfileDraft, ProfileDraftField, ProfileEdit, ProfileSaveFailure, StatusVm,
};

use photon_api::status_end::StatusEnd;
use photon_api::status_end::StatusEndVm;
use photon_api::streamer::HIDDEN;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::friends::FriendsArea;
use crate::ignore::IgnoreArea;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::groups::GroupsArea;
use crate::moderation::ModerationArea;
use crate::muted::MutedArea;
use crate::own_picture::OwnPictureArea;
use crate::room_list::disc;
use crate::shell::Message;
use crate::status_end;

/// The person's picture across.
const PICTURE: f32 = 72.0;

/// The open card as the iced GUI draws it, and the editor over one's own card.
#[derive(Debug, Default)]
pub struct ProfileArea {
    card: Option<ProfileCardVm>,
    draft: Option<Draft>,
    /// Their place in the room the card was opened from.
    pub(crate) moderation: ModerationArea,
    pub(crate) groups: GroupsArea,
    /// The friends, for the card to say and change, and their list.
    pub(crate) friends: FriendsArea,
    /// Who is ignored, for the card to say and change.
    pub(crate) ignore: IgnoreArea,
    /// Who is muted, for the card to say and change.
    pub(crate) muted: MutedArea,
    /// One's own presence, which one's own card offers to change.
    mine: MyPresenceVm,
    /// Changing one's own picture, which one's own card offers.
    pub(crate) own_picture: OwnPictureArea,
    /// Streamer mode hides one's own address.
    pub(crate) hidden: bool,
    /// One's own status that goes away, and when.
    status_end: Option<StatusEndVm>,
    /// Whether the open card's person can be rung into the call, or rings already.
    ring_in: Option<RingIn>,
}

/// Something on the profile editor, or a save it started that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileMsg {
    /// Open the editor over one's own card.
    Edit,
    Field(ProfileDraftField, String),
    /// When the status goes away.
    StatusEnds(StatusEnd),
    Save,
    Cancel,
    Saved(Result<(), ProfileSaveFailure>),
}

#[derive(Debug, Clone, Default)]
struct Draft {
    typed: ProfileDraft,
    shown: ProfileDraft,
    /// When the status goes away; [`StatusEnd::Kept`] until picked.
    end: StatusEnd,
    /// What it was when the editor opened.
    end_shown: StatusEnd,
    saving: bool,
    failure: Option<String>,
}

impl ProfileView for ProfileArea {
    fn show_profile(&mut self, card: Option<&ProfileCardVm>) {
        if card.is_none() {
            self.draft = None;
            self.own_picture.forget_failure();
        }
        self.card = card.cloned();
    }
}

impl ProfileArea {
    /// Show one's own presence, as one's own card's picker offers it.
    pub fn show_my_presence(&mut self, mine: &MyPresenceVm) {
        self.mine = mine.clone();
    }

    /// Show when one's own status goes away.
    pub fn show_status_end(&mut self, end: &Option<StatusEndVm>) {
        self.status_end.clone_from(end);
    }

    /// When the status on one's own card goes away, in words.
    fn status_clears(&self) -> Option<&str> {
        let card = self.card.as_ref().filter(|card| card.is_me)?;
        self.status_end.as_ref()?.when_of(card.status.as_ref())
    }

    /// When the status in the editor is to go away.
    #[must_use]
    pub fn picked_status_end(&self) -> StatusEnd {
        self.draft
            .as_ref()
            .map(|draft| draft.end.clone())
            .unwrap_or_default()
    }

    /// Offer to ring the open card's person into the call, or say that they ring.
    pub const fn show_ring_in(&mut self, offer: Option<RingIn>) {
        self.ring_in = offer;
    }

    /// A card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// The open card's picture, at avatar size.
    #[must_use]
    pub fn wanted_picture(&self) -> Option<Wanted> {
        let key = self.card.as_ref()?.avatar.as_ref()?;
        Some((MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
    }

    /// Apply an editor message; returns the edits a Save asks the core to make, in order.
    pub fn update(&mut self, message: ProfileMsg) -> Vec<ProfileEdit> {
        match message {
            ProfileMsg::Edit => {
                let end = if self.status_clears().is_some() {
                    StatusEnd::Kept
                } else {
                    StatusEnd::Never
                };
                if let Some(card) = self.card.as_ref().filter(|card| card.is_me) {
                    let shown = ProfileDraft::of(card);
                    self.draft = Some(Draft {
                        typed: shown.clone(),
                        shown,
                        end: end.clone(),
                        end_shown: end,
                        ..Draft::default()
                    });
                }
            }
            ProfileMsg::Field(field, value) => {
                if let Some(draft) = self.draft.as_mut() {
                    *draft.typed.field_mut(field) = value;
                }
            }
            ProfileMsg::StatusEnds(end) => {
                if let Some(draft) = self.draft.as_mut() {
                    draft.end = end;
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
                let mut edits = draft.typed.edits_from(&draft.shown);
                if draft.end != draft.end_shown {
                    draft.typed.add_status_to(&mut edits);
                }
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
    pub fn view(&self, pictures: &Pictures) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        if let Some(draft) = &self.draft {
            return Some(editor(draft, self.status_clears()));
        }
        if let Some(question) = self.moderation.question(&card.user, &card.title) {
            return Some(question);
        }
        let named = card.title.as_ref() != card.user.as_str();
        let address = if self.hidden && card.is_me {
            tr(HIDDEN)
        } else {
            card.user.as_str()
        };
        let title = if named { card.title.as_ref() } else { address };
        let picture = self
            .wanted_picture()
            .and_then(|(key, size)| pictures.get(&key, size));
        let mut lines = column![disc(card.user.as_str(), title, picture, PICTURE)]
            .extend(card.is_me.then(|| self.own_picture.view(card.avatar.is_some())))
            .push(text(title).size(22).selectable(true).boxed())
            .spacing(6);
        if named {
            lines = lines.push(text(address).size(12).selectable(true).boxed());
        }
        if let Some(pronouns) = &card.pronouns {
            lines = lines.push(text(pronouns.as_ref()).size(12).selectable(true).boxed());
        }
        if let Some(presence) = card.presence {
            lines = lines.push(text(presence.line()).size(12).boxed());
        }
        if !card.is_me
            && let Some(friend) = self.friends.section(&card.user)
        {
            lines = lines.push(friend);
        }
        if let Some(waiting) = card.tell_when_online {
            lines = lines.push(tell_when_online(card, waiting));
        }
        if let Some(ring) = self.ring_in {
            lines = lines.push(ring_in(card, ring));
        }
        if let Some(name) = &card.also_known_as {
            let line = tr!("Also known as {name}", name = name);
            lines = lines.push(text(line).size(12).selectable(true).boxed());
        }
        if card.is_me {
            lines = lines.push(text(tr!("This is you")).size(12).boxed());
        }
        if let Some(status) = card.status.as_ref().and_then(status_line) {
            lines = lines.push(text(status).selectable(true).boxed());
        }
        if let Some(when) = self.status_clears() {
            lines = lines.push(text(status_end::line(when)).size(12).boxed());
        }
        lines = lines.extend(about(card)).extend(game_accounts(card));
        if let Some(time) = card.time_line() {
            lines = lines.push(text(time).size(12).selectable(true).boxed());
        }
        if !card.mutual_rooms.is_empty() {
            let rooms = card.mutual_rooms.iter().fold(
                column![text(tr!("Rooms in common")).size(14)].spacing(2),
                |rooms, room| rooms.push(text(room.name.as_ref()).size(12).selectable(true).boxed()),
            );
            lines = lines.push(rooms.boxed());
        }
        lines = lines
            .extend(self.moderation.section(&card.user))
            .extend(self.groups.section(&card.user));
        if !card.is_me
            && let Some(muted) = self.muted.section(&card.user)
        {
            lines = lines.push(muted);
        }
        if !card.is_me
            && let Some(ignore) = self.ignore.section(&card.user)
        {
            lines = lines.push(ignore);
        }
        if card.loading {
            lines = lines.push(text(tr!("Loading profile…")).size(12).boxed());
        }
        if card.is_me {
            lines = lines.push(presence_picker(&self.mine));
        }
        let close = focusable_button(text(tr!("Close profile")), Message::CloseProfile);
        let buttons = if card.is_me {
            row![
                focusable_button(text(tr!("Edit profile")), Message::Profile(ProfileMsg::Edit)),
                close
            ]
            .spacing(8)
        } else {
            row![close]
        };
        Some(scrollable(column![lines, buttons].spacing(12).padding(16).width(360)).boxed())
    }
}

/// What `card`'s person says about themselves.
fn about(card: &ProfileCardVm) -> Option<Element<'_, Message>> {
    let about = card.about.as_deref()?;
    let lines = column![text(tr!("About me")).size(14), text(about).selectable(true)];
    Some(lines.spacing(2).boxed())
}

/// The game accounts `card`'s person lists, each with a button to copy the name.
fn game_accounts(card: &ProfileCardVm) -> Option<Element<'_, Message>> {
    if card.game_accounts.is_empty() {
        return None;
    }
    let heading = column![text(tr!("Game accounts")).size(14)].spacing(2);
    let accounts = card.game_accounts.iter().fold(heading, |accounts, account| {
        let copy = Message::CopyGameName(Arc::clone(&account.name));
        accounts.push(
            row![
                text(account.line()).size(12).selectable(true),
                focusable_button(text(tr!("Copy name")).size(12), copy),
            ]
            .spacing(8)
            .align_y(iced::Center)
            .wrap()
            .boxed(),
        )
    });
    Some(accounts.boxed())
}

/// The editor: each field, and Save and Cancel.
fn editor<'a>(draft: &'a Draft, clears: Option<&'a str>) -> Element<'a, Message> {
    let typed = &draft.typed;
    let fields = ProfileDraftField::ALL.into_iter().map(|field| {
        let input = column![
            text(field.label()).size(14),
            text_input(field.hint(), typed.field(field))
                .on_input(move |value| Message::Profile(ProfileMsg::Field(field, value)))
                .on_submit(Message::Profile(ProfileMsg::Save)),
        ]
        .spacing(2);
        if field == ProfileDraftField::StatusText {
            input
                .push(status_end::picker(&draft.end, clears))
                .spacing(6)
                .boxed()
        } else {
            input.boxed()
        }
    });
    let mut form = column![text(tr!("Edit profile")).size(20)]
        .extend(fields)
        .push(
            row![
                focusable_button(text(tr!("Save")), Message::Profile(ProfileMsg::Save)),
                focusable_button(text(tr!("Cancel")), Message::Profile(ProfileMsg::Cancel)),
            ]
            .spacing(8)
            .boxed(),
        )
        .spacing(8);
    if draft.saving {
        form = form.push(text(tr!("Saving…")).size(12).boxed());
    }
    if let Some(failure) = &draft.failure {
        form = form.push(text(failure.as_str()).size(12).boxed());
    }
    scrollable(form.padding(16).width(360)).boxed()
}

/// One's own card's presence picker: a button per choice, the chosen one marked, and the
/// picker's note when it has one.
fn presence_picker(mine: &MyPresenceVm) -> Element<'_, Message> {
    let buttons = PresenceChoice::ALL
        .into_iter()
        .fold(row![].spacing(6), |buttons, choice| {
            buttons.push(focusable_button(
                text(choice.picker_label(choice == mine.choice)).size(12),
                Message::SetPresence(choice),
            ))
        });
    let mut picker = column![text(tr!("Your presence")).size(14), buttons.wrap()].spacing(4);
    if let Some(note) = mine.note() {
        picker = picker.push(text(note).size(12).boxed());
    }
    picker.boxed()
}

/// The button that waits for `card`'s person to come online, or stops while `waiting`.
fn tell_when_online(card: &ProfileCardVm, waiting: bool) -> Element<'_, Message> {
    let label = if waiting {
        tr!("Waiting for them to come online. Stop?")
    } else {
        tr!("Tell me when they come online")
    };
    let press = Message::TellWhenOnline {
        user: card.user.clone(),
        on: !waiting,
    };
    focusable_button(text(label).size(12), press).boxed()
}

/// The button that rings `card`'s person into the call, and what came of the last press.
fn ring_in(card: &ProfileCardVm, ring: RingIn) -> Element<'_, Message> {
    let words = text(ring.label()).size(12);
    if ring.can_ring() {
        focusable_button(words, Message::RingPerson(card.user.clone())).boxed()
    } else {
        words.boxed()
    }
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
    use iced_test::simulator;
    use photon_api::profiles::GameAccount;
    use photon_api::profiles::{MutualRoom, Presence};
    use photon_api::{RoomId, UserId};

    use super::*;

    fn shows(area: &ProfileArea, words: &str) -> bool {
        area.view(&Pictures::default())
            .is_some_and(|view| simulator(view).find(words).is_ok())
    }

    fn bob() -> ProfileCardVm {
        ProfileCardVm::opening(UserId::new("@bob:example.org"), None, false)
    }

    #[test]
    fn no_card_is_drawn_until_one_is_shown() {
        let area = ProfileArea::default();
        assert!(!area.is_open());
        assert!(area.view(&Pictures::default()).is_none());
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
    fn streamer_mode_hides_ones_own_address_and_nobody_elses() {
        let mut area = ProfileArea {
            hidden: true,
            ..ProfileArea::default()
        };
        area.show_profile(Some(&bob()));
        assert!(shows(&area, "@bob:example.org"));
        let mut mine = ProfileCardVm {
            is_me: true,
            ..bob()
        };
        area.show_profile(Some(&mine));
        assert!(!shows(&area, "@bob:example.org"));
        mine.title = Arc::from("Bobby");
        area.show_profile(Some(&mine));
        assert!(shows(&area, "Bobby"));
        assert!(shows(&area, HIDDEN));
        assert!(!shows(&area, "@bob:example.org"));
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
            presence: Some(Presence::Away),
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
            "● Away",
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
    fn a_game_account_shows_and_its_name_can_be_copied() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&bob()));
        assert!(!shows(&area, "Game accounts"));
        area.show_profile(Some(&ProfileCardVm {
            game_accounts: Arc::new([GameAccount {
                service: Arc::from("Steam"),
                name: Arc::from("Bobby99"),
            }]),
            ..bob()
        }));
        assert!(shows(&area, "Game accounts"));
        assert!(shows(&area, "Steam: Bobby99"));
        let copied = area.view(&Pictures::default()).and_then(|view| {
            let mut ui = simulator(view);
            ui.click("Copy name").ok()?;
            ui.into_messages().next()
        });
        assert_eq!(copied, Some(Message::CopyGameName(Arc::from("Bobby99"))));
    }

    #[test]
    fn a_card_offers_to_wait_for_someone_only_when_the_core_says_so() {
        let mut area = ProfileArea::default();
        let mut pressed = |tell_when_online, label: &str| {
            area.show_profile(Some(&ProfileCardVm {
                tell_when_online,
                ..bob()
            }));
            let mut ui = simulator(area.view(&Pictures::default())?);
            ui.click(label).ok()?;
            ui.into_messages().next()
        };
        let ask = |on| Message::TellWhenOnline {
            user: bob().user,
            on,
        };
        let offer = "Tell me when they come online";
        assert_eq!(pressed(Some(false), offer), Some(ask(true)));
        assert_eq!(pressed(None, offer), None);
        let waiting = "Waiting for them to come online. Stop?";
        assert_eq!(pressed(Some(true), waiting), Some(ask(false)));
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

    #[test]
    fn a_cards_picture_is_wanted_while_it_is_open() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&bob()));
        assert_eq!(area.wanted_picture(), None);
        area.show_profile(Some(&ProfileCardVm {
            avatar: Some(Arc::from("mxc://example.org/bob")),
            ..bob()
        }));
        assert!(area.wanted_picture().is_some());
        area.show_profile(None);
        assert_eq!(area.wanted_picture(), None);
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
        let _ = area.update(ProfileMsg::Field(
            ProfileDraftField::StatusText,
            "Gaming".into(),
        ));
        let _ = area.update(ProfileMsg::Field(ProfileDraftField::Name, "Alice".into()));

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
        let _ = area.update(ProfileMsg::Field(
            ProfileDraftField::TimeZone,
            "not a zone".into(),
        ));
        let _ = area.update(ProfileMsg::Save);
        let _ = area.update(ProfileMsg::Saved(Err(ProfileSaveFailure::NotATimeZone)));
        assert!(area.is_editing());
        assert!(shows(&area, &ProfileSaveFailure::NotATimeZone.to_string()));
    }
}
