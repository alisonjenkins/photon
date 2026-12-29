//! A person's profile card (spec 018).
//!
//! Clicking a person's name or picture asks the core to open their card. The card opens at
//! once with whatever the core holds and fills in as their server answers, so a GUI simply
//! redraws [`ProfilesApi::profile_card`] whenever it changes. One card is open at a time.

use std::fmt;
use std::sync::Arc;

use photon_text::tr;

use crate::session::{BoxFuture, Session, SignedIn};
use crate::{Observable, RoomId, UserId};

/// A custom status: an emoji, a line of text, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusVm {
    pub emoji: Option<Arc<str>>,
    pub text: Option<Arc<str>>,
}

/// Someone's presence, as their server reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Presence {
    Online,
    /// Away, or idle.
    Away,
    DoNotDisturb,
    /// Offline, or invisible.
    Offline,
}

impl Presence {
    /// The presence's name.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => tr!("Online"),
            Self::Away => tr!("Away"),
            Self::DoNotDisturb => tr!("Do not disturb"),
            Self::Offline => tr!("Offline"),
        }
    }

    /// The presence as a card shows it: a dot, then its name.
    #[must_use]
    pub fn line(self) -> &'static str {
        match self {
            Self::Online => tr!("● Online"),
            Self::Away => tr!("● Away"),
            Self::DoNotDisturb => tr!("● Do not disturb"),
            Self::Offline => tr!("● Offline"),
        }
    }
}

/// A room the viewer and the person have both joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutualRoom {
    pub id: RoomId,
    pub name: Arc<str>,
}

/// An account someone says they have on a game service. Nobody checks that it is theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameAccount {
    /// Such as `Steam`.
    pub service: Arc<str>,
    /// What they are called there.
    pub name: Arc<str>,
}

impl GameAccount {
    /// The account as a card shows it and the editor takes it: `Steam: Ada`.
    #[must_use]
    pub fn line(&self) -> String {
        format!("{}: {}", self.service, self.name)
    }
}

/// The open profile card. Fields the person has not set are `None`; a GUI leaves no space
/// for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileCardVm {
    pub user: UserId,
    /// The room the card was opened from, if any.
    pub room: Option<RoomId>,
    /// The big name: their name, or their user id when they have none.
    pub title: Arc<str>,
    /// Their global name, when a name set for this room is the title.
    pub also_known_as: Option<Arc<str>>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
    /// An `mxc://` URI.
    pub banner: Option<Arc<str>>,
    pub status: Option<StatusVm>,
    /// Their presence; `None` until their server answers, or when it will not say.
    pub presence: Option<Presence>,
    /// Whether the user is waiting to be told that this person came online; `None` when there
    /// is nothing to wait for, as when they are online or their server will not say.
    pub tell_when_online: Option<bool>,
    pub about: Option<Arc<str>>,
    /// The game accounts they list, in their order.
    pub game_accounts: Arc<[GameAccount]>,
    /// Plain text such as `she/her`.
    pub pronouns: Option<Arc<str>>,
    /// An IANA zone name such as `Europe/London`.
    pub time_zone: Option<Arc<str>>,
    /// The time where they are, such as `14:32`, when `time_zone` names a zone the core
    /// knows. Kept to the minute while the card is open.
    pub local_time: Option<Arc<str>>,
    /// Rooms in common, in room-list order.
    pub mutual_rooms: Arc<[MutualRoom]>,
    /// The card is the signed-in user's own.
    pub is_me: bool,
    /// The server has not answered yet; what is shown may be filled in or change.
    pub loading: bool,
}

impl ProfileCardVm {
    /// A card that knows only who it is for, as it is the moment it opens.
    #[must_use]
    pub fn opening(user: UserId, room: Option<RoomId>, is_me: bool) -> Self {
        Self {
            title: Arc::from(user.as_str()),
            user,
            room,
            also_known_as: None,
            avatar: None,
            banner: None,
            status: None,
            presence: None,
            tell_when_online: None,
            about: None,
            game_accounts: Arc::new([]),
            pronouns: None,
            time_zone: None,
            local_time: None,
            mutual_rooms: Arc::new([]),
            is_me,
            loading: true,
        }
    }

    /// The card's line for where they are: `Local time: 14:32 (Europe/London)`, or only the
    /// zone when its time is not known.
    #[must_use]
    pub fn time_line(&self) -> Option<String> {
        let zone = self.time_zone.as_deref()?;
        Some(self.local_time.as_deref().map_or_else(
            || tr!("Time zone: {zone}", zone = zone),
            |time| tr!("Local time: {time} ({zone})", time = time, zone = zone),
        ))
    }
}

/// A change to the signed-in user's own profile. `None`, or text that is only spaces,
/// removes the field.
#[derive(Clone, PartialEq, Eq)]
pub enum ProfileEdit {
    DisplayName(Option<String>),
    /// An IANA zone name such as `Europe/London`.
    TimeZone(Option<String>),
    About(Option<String>),
    /// One or more of `Steam: Ada`, with commas between them.
    GameAccounts(Option<String>),
    /// Plain text such as `she/her`, at most 40 characters.
    Pronouns(Option<String>),
    /// Both parts unset removes the status.
    Status {
        emoji: Option<String>,
        text: Option<String>,
    },
    /// The bytes of a PNG, JPEG, GIF or WebP file.
    Picture(Vec<u8>),
    NoPicture,
}

// What someone writes about themselves, and their picture, stay out of logs.
impl fmt::Debug for ProfileEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::DisplayName(_) => "DisplayName",
            Self::TimeZone(_) => "TimeZone",
            Self::About(_) => "About",
            Self::GameAccounts(_) => "GameAccounts",
            Self::Pronouns(_) => tr!("Pronouns"),
            Self::Status { .. } => tr!("Status"),
            Self::Picture(_) => tr!("Picture"),
            Self::NoPicture => "NoPicture",
        })
    }
}

/// A field of the profile editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileDraftField {
    Name,
    Pronouns,
    StatusEmoji,
    StatusText,
    About,
    GameAccounts,
    TimeZone,
}

impl ProfileDraftField {
    /// The fields in the order the editor lists them.
    pub const ALL: [Self; 7] = [
        Self::Name,
        Self::Pronouns,
        Self::StatusEmoji,
        Self::StatusText,
        Self::About,
        Self::GameAccounts,
        Self::TimeZone,
    ];

    /// The field's label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => tr!("Name"),
            Self::Pronouns => tr!("Pronouns"),
            Self::StatusEmoji => tr!("Status emoji"),
            Self::StatusText => tr!("Status"),
            Self::About => tr!("About me"),
            Self::GameAccounts => tr!("Game accounts"),
            Self::TimeZone => tr!("Time zone"),
        }
    }

    /// The field's hint while it is empty.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Name => tr!("Your display name"),
            Self::Pronouns => "they/them",
            Self::StatusEmoji => "🌴",
            Self::StatusText => tr!("What are you up to?"),
            Self::About => tr!("A little about you"),
            Self::GameAccounts => tr!("Steam: Ada, Xbox: Ada99"),
            Self::TimeZone => "Europe/London",
        }
    }
}

/// The profile editor's text, one string per [`ProfileDraftField`]. A GUI keeps the draft it
/// opened with and the one being typed, and saves [`ProfileDraft::edits_from`] the first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileDraft {
    pub name: String,
    pub pronouns: String,
    pub status_emoji: String,
    pub status_text: String,
    pub about: String,
    pub game_accounts: String,
    pub time_zone: String,
}

impl ProfileDraft {
    /// The draft one's own `card` starts from. The name is the global name: the one a room
    /// nickname hides when there is one, else the title unless that is only the user id.
    #[must_use]
    pub fn of(card: &ProfileCardVm) -> Self {
        let own = |value: Option<&Arc<str>>| value.map(ToString::to_string).unwrap_or_default();
        let title = (card.title.as_ref() != card.user.as_str()).then_some(&card.title);
        let status = card.status.as_ref();
        Self {
            name: own(card.also_known_as.as_ref().or(title)),
            pronouns: own(card.pronouns.as_ref()),
            status_emoji: own(status.and_then(|status| status.emoji.as_ref())),
            status_text: own(status.and_then(|status| status.text.as_ref())),
            about: own(card.about.as_ref()),
            game_accounts: card
                .game_accounts
                .iter()
                .map(GameAccount::line)
                .collect::<Vec<_>>()
                .join(", "),
            time_zone: own(card.time_zone.as_ref()),
        }
    }

    /// One field's text.
    #[must_use]
    pub fn field(&self, field: ProfileDraftField) -> &str {
        match field {
            ProfileDraftField::Name => &self.name,
            ProfileDraftField::Pronouns => &self.pronouns,
            ProfileDraftField::StatusEmoji => &self.status_emoji,
            ProfileDraftField::StatusText => &self.status_text,
            ProfileDraftField::About => &self.about,
            ProfileDraftField::GameAccounts => &self.game_accounts,
            ProfileDraftField::TimeZone => &self.time_zone,
        }
    }

    /// One field's text, to change.
    pub const fn field_mut(&mut self, field: ProfileDraftField) -> &mut String {
        match field {
            ProfileDraftField::Name => &mut self.name,
            ProfileDraftField::Pronouns => &mut self.pronouns,
            ProfileDraftField::StatusEmoji => &mut self.status_emoji,
            ProfileDraftField::StatusText => &mut self.status_text,
            ProfileDraftField::About => &mut self.about,
            ProfileDraftField::GameAccounts => &mut self.game_accounts,
            ProfileDraftField::TimeZone => &mut self.time_zone,
        }
    }

    /// The edits that turn `shown` into this draft, one per changed field, in editor order.
    /// The status is sent whole when either part changed.
    #[must_use]
    pub fn edits_from(&self, shown: &Self) -> Vec<ProfileEdit> {
        let some = |text: &str| Some(text.to_owned());
        let mut edits = Vec::new();
        if self.name != shown.name {
            edits.push(ProfileEdit::DisplayName(some(&self.name)));
        }
        if self.pronouns != shown.pronouns {
            edits.push(ProfileEdit::Pronouns(some(&self.pronouns)));
        }
        if self.status_emoji != shown.status_emoji || self.status_text != shown.status_text {
            edits.push(ProfileEdit::Status {
                emoji: some(&self.status_emoji),
                text: some(&self.status_text),
            });
        }
        if self.about != shown.about {
            edits.push(ProfileEdit::About(some(&self.about)));
        }
        if self.game_accounts != shown.game_accounts {
            edits.push(ProfileEdit::GameAccounts(some(&self.game_accounts)));
        }
        if self.time_zone != shown.time_zone {
            edits.push(ProfileEdit::TimeZone(some(&self.time_zone)));
        }
        edits
    }

    /// Have `edits` save the status even where its words did not change, as when only its end
    /// did. One without words is left out: there is nothing to end.
    pub fn add_status_to(&self, edits: &mut Vec<ProfileEdit>) {
        let blank = self.status_emoji.trim().is_empty() && self.status_text.trim().is_empty();
        let there = edits
            .iter()
            .any(|edit| matches!(edit, ProfileEdit::Status { .. }));
        if !blank && !there {
            edits.push(ProfileEdit::Status {
                emoji: Some(self.status_emoji.clone()),
                text: Some(self.status_text.clone()),
            });
        }
    }
}

/// Why a profile edit was not saved. The `Display` text is what the user reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileSaveFailure {
    /// The text is longer than the field holds. Never sent.
    TooLong {
        field: &'static str,
        max: usize,
    },
    /// The time zone is not a zone name. Never sent.
    NotATimeZone,
    /// A game account is not a service and a name. Never sent.
    NotGameAccounts,
    /// The day a status is to end is not a day ahead. Never sent.
    NotADayAhead,
    /// The file is not a picture other clients show. Never sent.
    NotAPicture,
    /// The place the picture was taken could not be removed from it. Never sent.
    DetailsNotRemoved,
    NotSignedIn,
    /// This build cannot save profiles.
    Unsupported,
    /// The server refused, or could not be reached.
    Failed {
        reason: String,
    },
}

impl std::fmt::Display for ProfileSaveFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLong { field, max } => write!(f, "{}", tr!("{field} is longer than {max} allows", field = field, max = max)),
            Self::NotATimeZone => f.write_str(tr!("That is not a time zone, such as Europe/London")),
            Self::NotGameAccounts => {
                f.write_str(tr!("Write each game account as Steam: Ada, with a comma between them"))
            }
            Self::NotADayAhead => {
                f.write_str(tr!("Write the day you are back as 2027-01-04, and after today"))
            }
            Self::NotAPicture => f.write_str(tr!("Choose a PNG, JPEG, GIF or WebP picture.")),
            Self::DetailsNotRemoved => f.write_str(crate::timeline::DETAILS_NOT_REMOVED),
            Self::NotSignedIn => f.write_str(tr!("Sign in to change your profile")),
            Self::Unsupported => f.write_str(tr!("This version cannot change your profile")),
            Self::Failed { reason } => write!(f, "{}", tr!("Your profile was not saved: {reason}", reason = reason)),
        }
    }
}

impl std::error::Error for ProfileSaveFailure {}

/// The signed-in user, as others see them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MeVm {
    /// `None` while nobody is signed in.
    pub user: Option<UserId>,
    /// Their name, or the first part of their user id until it is read, or when they set none.
    pub name: Arc<str>,
    /// Their picture's `mxc://` URI, if they set one.
    pub avatar: Option<Arc<str>>,
}

/// The presence one picks for oneself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PresenceChoice {
    /// Online, and idle by itself after a while without input or with the window hidden.
    #[default]
    Online,
    /// Away until changed.
    Away,
    /// Busy: Photon's sounds and pop-ups are silenced, and others see Do Not Disturb where
    /// their server and client know it.
    DoNotDisturb,
    /// Others see offline.
    Invisible,
}

impl PresenceChoice {
    /// The choices in the order a picker lists them.
    pub const ALL: [Self; 4] = [
        Self::Online,
        Self::Away,
        Self::DoNotDisturb,
        Self::Invisible,
    ];

    /// The choice's name.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => tr!("Online"),
            Self::Away => tr!("Away"),
            Self::DoNotDisturb => tr!("Do not disturb"),
            Self::Invisible => tr!("Invisible"),
        }
    }

    /// The choice as a picker's button shows it: marked when it is the one chosen.
    #[must_use]
    pub fn picker_label(self, chosen: bool) -> &'static str {
        match (self, chosen) {
            (Self::Online, false) => tr!("Online"),
            (Self::Online, true) => tr!("✓ Online"),
            (Self::Away, false) => tr!("Away"),
            (Self::Away, true) => tr!("✓ Away"),
            (Self::DoNotDisturb, false) => tr!("Do not disturb"),
            (Self::DoNotDisturb, true) => tr!("✓ Do not disturb"),
            (Self::Invisible, false) => tr!("Invisible"),
            (Self::Invisible, true) => tr!("✓ Invisible"),
        }
    }
}

/// One's own presence as the core holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MyPresenceVm {
    pub choice: PresenceChoice,
    /// No input for a while, or the window is hidden; shows as away while online.
    pub idle: bool,
    /// The server has no Do Not Disturb, so others see online; Photon is still silenced.
    pub busy_unsupported: bool,
    /// A change is on its way to the server.
    pub saving: bool,
    /// Why the last change did not reach the server.
    pub failure: Option<String>,
}

impl MyPresenceVm {
    /// Photon's sounds and pop-ups are silenced.
    #[must_use]
    pub const fn do_not_disturb(&self) -> bool {
        matches!(self.choice, PresenceChoice::DoNotDisturb)
    }

    /// The line a presence picker shows under its buttons, if any: why the last change did
    /// not reach the server, that one is on its way, or that others still see online.
    #[must_use]
    pub fn note(&self) -> Option<String> {
        if let Some(failure) = &self.failure {
            return Some(tr!("Your presence was not sent: {failure}", failure = failure));
        }
        if self.saving {
            return Some(tr!("Sending your presence…").to_owned());
        }
        (self.busy_unsupported && self.do_not_disturb()).then(|| {
            tr!("Your server has no Do Not Disturb, so others see you online. Photon stays quiet.")
                .to_owned()
        })
    }
}

/// What the core offers for profile cards.
pub trait ProfilesApi: Sized {
    /// The open card; `None` while no card is open.
    fn profile_card(&self) -> &Observable<Option<ProfileCardVm>>;

    /// Open `user`'s card, opened from `room` if a room's timeline, member list or call was
    /// where they were clicked. Replaces any open card. The card shows at once; the future,
    /// when there is one, fetches what is missing and must be run by the GUI.
    fn open_profile(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
        room: Option<RoomId>,
    ) -> Option<BoxFuture<()>>;

    /// Close the open card. Answers still on their way for it are dropped.
    fn close_profile(&self);

    /// Save one change to the signed-in user's own profile. The core checks it first, so a
    /// bad value never reaches the server. Once saved, an open card of their own shows it.
    fn save_profile(
        &self,
        session: &Session<SignedIn>,
        edit: ProfileEdit,
    ) -> BoxFuture<Result<(), ProfileSaveFailure>>;

    /// Ask again, after a minute, for the open card's presence. `None` when no card is open
    /// or a refresh for it is already on its way; a GUI runs each future it gets and asks
    /// again once it ends, so the card's presence stays fresh while it is open and nothing
    /// runs once it closes.
    fn presence_refresh(&self) -> Option<BoxFuture<()>>;

    /// Whether the user looks at the window the card, the member list and the friends are in. While
    /// they do not, nobody's presence is asked for again; it is as soon as they look, if it is due.
    /// True until a GUI says otherwise.
    fn looks_at_people(&self, looking: bool);

    /// Push a notice the next time `user`, whose card is open and offers it, comes online; or,
    /// with `on` false, no longer. It is said once. The future, when there is one, waits for
    /// them and must be run by the GUI; it ends when the wait does.
    fn tell_when_online(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
        on: bool,
    ) -> Option<BoxFuture<()>>;

    /// The signed-in user's own name and picture.
    fn me(&self) -> &Observable<MeVm>;

    /// Read the user's own name and picture, once signed in; the GUI must run the future. A
    /// change made here shows without asking again.
    fn read_me(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// One's own presence.
    fn my_presence(&self) -> &Observable<MyPresenceVm>;

    /// Pick one's own presence. Do Not Disturb silences Photon at once; the future sends the
    /// presence to the server and must be run by the GUI.
    fn set_presence(&self, session: &Session<SignedIn>, choice: PresenceChoice) -> BoxFuture<()>;

    /// The user went idle (no input for a while, or the window hidden), or came back. Only a
    /// change while online sends anything; the future, when there is one, sends it.
    fn notice_idle(&self, session: &Session<SignedIn>, idle: bool) -> Option<BoxFuture<()>>;
}

#[cfg(test)]
mod draft_tests {
    use super::*;

    fn me() -> ProfileCardVm {
        ProfileCardVm {
            title: "Ali".into(),
            status: Some(StatusVm {
                emoji: Some("🌴".into()),
                text: None,
            }),
            pronouns: Some("she/her".into()),
            time_zone: Some("Europe/London".into()),
            loading: false,
            ..ProfileCardVm::opening(UserId::new("@ali:example.org"), None, true)
        }
    }

    #[test]
    fn a_draft_starts_from_the_card() {
        let draft = ProfileDraft::of(&me());
        assert_eq!(draft.name, "Ali");
        assert_eq!(draft.pronouns, "she/her");
        assert_eq!(draft.status_emoji, "🌴");
        assert_eq!(draft.status_text, "");
        assert_eq!(draft.about, "");
        assert_eq!(draft.time_zone, "Europe/London");
    }

    #[test]
    fn the_name_is_the_global_one_and_never_the_user_id() {
        let nicknamed = ProfileCardVm {
            title: "Ali in this room".into(),
            also_known_as: Some("Ali".into()),
            ..me()
        };
        assert_eq!(ProfileDraft::of(&nicknamed).name, "Ali");
        let bare = ProfileCardVm {
            title: "@ali:example.org".into(),
            ..me()
        };
        assert_eq!(ProfileDraft::of(&bare).name, "");
    }

    #[test]
    fn only_changed_fields_are_edits_and_the_status_goes_whole() {
        let shown = ProfileDraft::of(&me());
        assert_eq!(shown.edits_from(&shown), []);
        let mut typed = shown.clone();
        typed
            .field_mut(ProfileDraftField::StatusText)
            .push_str("Away");
        typed.field_mut(ProfileDraftField::TimeZone).clear();
        typed
            .field_mut(ProfileDraftField::Pronouns)
            .push_str(", they/them");
        assert_eq!(typed.field(ProfileDraftField::StatusText), "Away");
        assert_eq!(
            typed.field(ProfileDraftField::Pronouns),
            "she/her, they/them"
        );
        assert_eq!(
            typed.edits_from(&shown),
            [
                ProfileEdit::Pronouns(Some("she/her, they/them".to_owned())),
                ProfileEdit::Status {
                    emoji: Some("🌴".to_owned()),
                    text: Some("Away".to_owned()),
                },
                ProfileEdit::TimeZone(Some(String::new())),
            ]
        );
    }

    #[test]
    fn game_accounts_are_edited_as_one_line() {
        let account = |service: &str, name: &str| GameAccount {
            service: service.into(),
            name: name.into(),
        };
        let card = ProfileCardVm {
            game_accounts: Arc::new([account("Steam", "Ali"), account("Xbox", "Ali99")]),
            ..me()
        };
        let shown = ProfileDraft::of(&card);
        assert_eq!(shown.game_accounts, "Steam: Ali, Xbox: Ali99");
        let mut typed = shown.clone();
        typed.field_mut(ProfileDraftField::GameAccounts).clear();
        assert_eq!(
            typed.edits_from(&shown),
            [ProfileEdit::GameAccounts(Some(String::new()))]
        );
    }

    #[test]
    fn an_edit_never_prints_what_it_holds() {
        let edits = [
            ProfileEdit::About(Some("secret".to_owned())),
            ProfileEdit::Picture(b"secret".to_vec()),
        ];
        assert_eq!(format!("{edits:?}"), "[About, Picture]");
    }

    #[test]
    fn the_time_line_gives_their_time_and_zone_or_only_the_zone() {
        let known = ProfileCardVm {
            local_time: Some("14:32".into()),
            ..me()
        };
        assert_eq!(
            known.time_line().as_deref(),
            Some("Local time: 14:32 (Europe/London)")
        );
        assert_eq!(
            me().time_line().as_deref(),
            Some("Time zone: Europe/London")
        );
        let nowhere = ProfileCardVm {
            time_zone: None,
            ..me()
        };
        assert_eq!(nowhere.time_line(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::{MyPresenceVm, Presence, PresenceChoice};

    #[test]
    fn only_the_chosen_presence_is_marked() {
        for choice in PresenceChoice::ALL {
            assert_eq!(choice.picker_label(false), choice.label());
            assert_eq!(choice.picker_label(true), format!("✓ {}", choice.label()));
        }
    }

    #[test]
    fn the_picker_note_says_what_went_wrong_first() {
        let busy = MyPresenceVm {
            choice: PresenceChoice::DoNotDisturb,
            ..MyPresenceVm::default()
        };
        assert_eq!(busy.note(), None);
        let unsupported = MyPresenceVm {
            busy_unsupported: true,
            ..busy
        };
        assert!(
            unsupported
                .note()
                .is_some_and(|note| note.contains("no Do Not Disturb"))
        );
        let online_anyway = MyPresenceVm {
            choice: PresenceChoice::Online,
            ..unsupported.clone()
        };
        assert_eq!(online_anyway.note(), None);
        let saving = MyPresenceVm {
            saving: true,
            ..unsupported
        };
        assert_eq!(saving.note().as_deref(), Some("Sending your presence…"));
        let failed = MyPresenceVm {
            failure: Some("offline".to_owned()),
            ..saving
        };
        assert_eq!(
            failed.note().as_deref(),
            Some("Your presence was not sent: offline")
        );
    }

    #[test]
    fn a_presence_line_is_a_dot_then_its_name() {
        for (presence, line) in [
            (Presence::Online, "● Online"),
            (Presence::Away, "● Away"),
            (Presence::DoNotDisturb, "● Do not disturb"),
            (Presence::Offline, "● Offline"),
        ] {
            assert_eq!(presence.line(), line);
            assert_eq!(presence.line(), format!("● {}", presence.label()));
        }
    }
}
