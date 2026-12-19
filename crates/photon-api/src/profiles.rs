//! A person's profile card (spec 018).
//!
//! Clicking a person's name or picture asks the core to open their card. The card opens at
//! once with whatever the core holds and fills in as their server answers, so a GUI simply
//! redraws [`ProfilesApi::profile_card`] whenever it changes. One card is open at a time.

use std::sync::Arc;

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
    pub const fn label(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Away => "Away",
            Self::DoNotDisturb => "Do not disturb",
            Self::Offline => "Offline",
        }
    }
}

/// A room the viewer and the person have both joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutualRoom {
    pub id: RoomId,
    pub name: Arc<str>,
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
    pub about: Option<Arc<str>>,
    /// An IANA zone name such as `Europe/London`.
    pub time_zone: Option<Arc<str>>,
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
            about: None,
            time_zone: None,
            mutual_rooms: Arc::new([]),
            is_me,
            loading: true,
        }
    }
}

/// A change to the signed-in user's own profile. `None`, or text that is only spaces,
/// removes the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileEdit {
    DisplayName(Option<String>),
    /// An IANA zone name such as `Europe/London`.
    TimeZone(Option<String>),
    About(Option<String>),
    /// Both parts unset removes the status.
    Status {
        emoji: Option<String>,
        text: Option<String>,
    },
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
            Self::TooLong { field, max } => write!(f, "{field} is longer than {max} allows"),
            Self::NotATimeZone => f.write_str("That is not a time zone, such as Europe/London"),
            Self::NotSignedIn => f.write_str("Sign in to change your profile"),
            Self::Unsupported => f.write_str("This version cannot change your profile"),
            Self::Failed { reason } => write!(f, "Your profile was not saved: {reason}"),
        }
    }
}

impl std::error::Error for ProfileSaveFailure {}

/// What the core offers for profile cards.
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
    pub const fn label(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Away => "Away",
            Self::DoNotDisturb => "Do not disturb",
            Self::Invisible => "Invisible",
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
}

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

    /// One's own presence.
    fn my_presence(&self) -> &Observable<MyPresenceVm>;

    /// Pick one's own presence. Do Not Disturb silences Photon at once; the future sends the
    /// presence to the server and must be run by the GUI.
    fn set_presence(&self, session: &Session<SignedIn>, choice: PresenceChoice) -> BoxFuture<()>;

    /// The user went idle (no input for a while, or the window hidden), or came back. Only a
    /// change while online sends anything; the future, when there is one, sends it.
    fn notice_idle(&self, session: &Session<SignedIn>, idle: bool) -> Option<BoxFuture<()>>;
}
