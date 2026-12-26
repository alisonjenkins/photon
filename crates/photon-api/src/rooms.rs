//! Room list, invites, create room and direct messages (spec 016 step 6).
//!
//! The core owns the list, its order and the one-request-at-a-time rule of each action; a
//! GUI draws what [`RoomsApi::room_list`] and [`RoomsApi::rooms`] hold and asks through the
//! methods. Ids come from the core: a GUI that holds only text asks [`RoomsApi::parse_room_id`].

use std::fmt;
use std::sync::Arc;

use photon_text::tr;

use crate::capabilities::{CanEditRoom, CanModerate};
use crate::ids::{RoomId, UserId};
use crate::observable::{Observable, ObservableList};
use crate::ringing::CallKind;
use crate::room_menu::Place;
use crate::room_menu::RoomTag;
use crate::session::{BoxFuture, Session, SignedIn};

/// How the user relates to a room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Membership {
    Joined,
    Invited,
    Left,
}

/// What a room is for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RoomKind {
    #[default]
    Room,
    /// A one-to-one chat.
    Direct,
    /// A space grouping other rooms, by the ids of its current children.
    Space { children: Arc<[RoomId]> },
}

/// The unread marker a row draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UnreadBadge {
    #[default]
    None,
    /// Something is new, but nothing that notifies.
    Dot,
    /// This many messages notify.
    Count(u32),
}

/// The most an unread pill counts to before it shows "99+".
const BADGE_MAX: u64 = 99;

/// The text of an unread pill, or `None` with nothing unread. Every GUI caps it the same way.
#[must_use]
pub fn badge_text(unread: u64) -> Option<String> {
    match unread {
        0 => None,
        n if n > BADGE_MAX => Some(format!("{BADGE_MAX}+")),
        n => Some(n.to_string()),
    }
}

impl UnreadBadge {
    /// The pill's text for a row with this badge and `mentions`: the notifying messages, or
    /// the mentions when that is more. `None` when nothing notifies.
    #[must_use]
    pub fn pill(self, mentions: u32) -> Option<String> {
        let notifying = match self {
            Self::Count(count) => count,
            Self::None | Self::Dot => 0,
        };
        badge_text(u64::from(notifying.max(mentions)))
    }
}

/// One row of the room list, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is a separate fact about the room"
)]
pub struct RoomRow {
    pub id: RoomId,
    pub name: Arc<str>,
    pub membership: Membership,
    pub kind: RoomKind,
    pub unread: UnreadBadge,
    pub mentions: u32,
    /// How many threads of the room have replies the user has not read, of those they took part
    /// in. With any, `unread` is at least a dot.
    pub unread_threads: u32,
    /// Where the user keeps the room in the list. The list is already in that order.
    pub tag: RoomTag,
    /// Put away until something new is said in it: only the archived filter lists it.
    pub archived: bool,
    /// The heading of the user's own that they put the room under.
    pub own_section: Option<Arc<str>>,
    /// Where the user put the room by hand under its heading, if they did.
    pub place: Option<Place>,
    /// What the user's order sorts this space by among the others.
    pub space_order: Option<Arc<str>>,
    /// The room's picture's `mxc://` URI, if it has one.
    pub avatar: Option<Arc<str>>,
    /// The people in the room's call, each once, this account included. Empty when no call is
    /// going.
    pub call: Arc<[CallPerson]>,
    /// What that call is for, as the people in it say; `None` when they do not agree, do not
    /// say, or no call is going.
    pub call_kind: Option<CallKind>,
    /// A call rang here and was not taken, and the room has not been opened since.
    pub missed_call: bool,
    /// The room was upgraded and the account is in the one that took its place. Lists leave it
    /// out; the new room's first notice links to it.
    pub replaced: bool,
    /// The row's place in the list, from 0. The list is already in this order.
    pub order_key: u32,
    /// Present when the user may kick and ban people in the room.
    pub moderate: Option<CanModerate>,
    /// Present when the user may change the room's name and topic.
    pub edit_room: Option<CanEditRoom>,
    /// Anyone can join it.
    pub public: bool,
}

impl RoomRow {
    /// A plain joined room: [`RoomKind::Room`], nothing unread, no mentions, no picture, no
    /// call, first in the list, and no capability granted. Struct update from it keeps a
    /// hand-built row, such as a test's, from naming every field.
    #[must_use]
    pub fn new(id: RoomId, name: impl Into<Arc<str>>) -> Self {
        Self {
            id,
            name: name.into(),
            membership: Membership::Joined,
            kind: RoomKind::Room,
            unread: UnreadBadge::None,
            mentions: 0,
            unread_threads: 0,
            tag: RoomTag::None,
            archived: false,
            own_section: None,
            place: None,
            space_order: None,
            avatar: None,
            call: Arc::from([]),
            call_kind: None,
            missed_call: false,
            replaced: false,
            order_key: 0,
            moderate: None,
            edit_room: None,
            public: false,
        }
    }

    /// Somebody is in the room's call.
    #[must_use]
    pub fn in_call(&self) -> bool {
        !self.call.is_empty()
    }

    /// What joining the call going on here is for: a voice call is joined with the camera off.
    #[must_use]
    pub fn joins_as(&self) -> CallKind {
        self.call_kind.unwrap_or(CallKind::Video)
    }
}

/// One person in a room's call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallPerson {
    pub user: UserId,
    /// Their display name, or their id's local part when they have none.
    pub name: Arc<str>,
    /// Their picture's `mxc://` URI, if they set one.
    pub avatar: Option<Arc<str>>,
}

/// Who can find and join a new room.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RoomPrivacy {
    /// Invite only, end-to-end encrypted.
    #[default]
    Private,
    /// Anyone can join; not encrypted.
    Public,
}

/// The room a user asked for. Text the user typed; the core validates it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewRoom {
    pub name: String,
    /// Blank for none.
    pub topic: String,
    pub privacy: RoomPrivacy,
    /// Matrix user ids to invite, such as `@alice:example.org`.
    pub invite: Vec<String>,
}

/// Why a rooms request did not go through. The `Display` text is what the user reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomsFailure {
    InvalidUserId {
        user_id: String,
    },
    OwnUserId,
    /// The create-room dialog's name was blank. Never sent to the homeserver.
    MissingName,
    /// The direct-message dialog's user id was blank. Never sent to the homeserver.
    MissingUserId,
    UnknownRoom {
        room_id: String,
    },
    NotSignedIn,
    SessionEnded,
    /// A newer request of the same kind replaced this one. Not shown.
    Superseded,
    /// An earlier request of the same kind is still with the homeserver. Not shown.
    Busy,
    Unsupported {
        operation: &'static str,
    },
    Failed {
        operation: &'static str,
    },
}

impl std::error::Error for RoomsFailure {}

impl fmt::Display for RoomsFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUserId { user_id } => write!(
                f,
                "{}", tr!("{user_id} is not a Matrix user id. It looks like @name:server.", user_id = user_id)
            ),
            Self::OwnUserId => {
                f.write_str(tr!("A direct message needs someone other than you. Enter their user id."))
            }
            Self::MissingName => f.write_str(tr!("Give it a name.")),
            Self::MissingUserId => {
                f.write_str(tr!("Enter the user id of the person to chat with, like @name:example.org."))
            }
            Self::UnknownRoom { room_id } => write!(f, "{}", tr!("There is no room {room_id}.", room_id = room_id)),
            Self::NotSignedIn => f.write_str(tr!("Sign in first.")),
            Self::SessionEnded => f.write_str(tr!("Your session has ended. Sign in again.")),
            Self::Superseded => f.write_str(tr!("A newer request replaced this one.")),
            Self::Busy => f.write_str(tr!("An earlier request is still running.")),
            Self::Unsupported { operation } => {
                write!(
                    f,
                    "{}",
                    tr!("{operation} is not available in this build yet.", operation = tr(operation))
                )
            }
            Self::Failed { operation } => write!(
                f,
                "{}",
                tr!("{operation} failed. The log has details.", operation = tr(operation))
            ),
        }
    }
}

/// Where one action of the user stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Activity {
    /// A request is with the homeserver; further requests are ignored until it finishes.
    pub busy: bool,
    pub failure: Option<RoomsFailure>,
    /// The room the last request made or opened.
    pub done: Option<RoomId>,
}

/// Where answering an invite stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InviteActivity {
    pub busy: bool,
    /// The answer in flight joins the room.
    pub accepting: bool,
    pub failure: Option<RoomsFailure>,
}

/// Who sent the open invite, and how the account knows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviterVm {
    pub user: UserId,
    /// The name they gave themselves. Anyone can take any name, so [`Self::from_line`] always
    /// has their user id too.
    pub name: Option<Arc<str>>,
    /// What they wrote with the invite, on one line.
    pub message: Option<Arc<str>>,
    /// The account has a direct chat with them.
    pub chat: bool,
    /// The names of the other rooms both have joined, in room-list order.
    pub shared: Arc<[Arc<str>]>,
}

/// The most shared rooms named; the rest are counted.
const SHARED_NAMED: usize = 3;

impl InviterVm {
    /// Who they are: `From Bob (@bob:example.org)`.
    #[must_use]
    pub fn from_line(&self) -> String {
        self.name.as_ref().map_or_else(
            || tr!("From {person}", person = self.user),
            |name| tr!("From {name} ({person})", name = name, person = self.user),
        )
    }

    /// How the account knows them. This device may not know everyone in a big room, so finding
    /// nothing is not said to be certain.
    #[must_use]
    pub fn known_line(&self) -> String {
        let named = self
            .shared
            .iter()
            .take(SHARED_NAMED)
            .map(AsRef::as_ref)
            .collect::<Vec<&str>>();
        let mut rooms = named.join(", ");
        let more = self.shared.len().saturating_sub(named.len());
        if more > 0 {
            rooms = tr!("{rooms} and {more} more", rooms = rooms, more = more);
        }
        match (self.chat, rooms.is_empty()) {
            (true, true) => tr!("You have a direct chat with them.").to_owned(),
            (true, false) => tr!("You have a direct chat with them, and are both in: {rooms}", rooms = rooms),
            (false, false) => tr!("You are both in: {rooms}", rooms = rooms),
            (false, true) => {
                tr!("No rooms you share with them were found. They may be a stranger.").to_owned()
            }
        }
    }
}

/// Where opening a room stands. The core owns it; a GUI shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RoomOpenState {
    /// No room has been asked for since sign-in.
    #[default]
    Idle,
    /// The newest request is with the port.
    Opening {
        room: RoomId,
    },
    Open {
        room: RoomId,
    },
    /// The newest request did not open `room`.
    Failed {
        room: RoomId,
        failure: RoomsFailure,
    },
    /// The account is invited to `room` and has not answered: it has no timeline to show.
    Invited {
        room: RoomId,
    },
}

/// The state of the rooms area besides the list itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomsVm {
    /// The room the newest [`RoomsApi::open_room`] asked for.
    pub open: RoomOpenState,
    /// The list is open and has delivered its first batch.
    pub loaded: bool,
    /// Why the list could not open or update.
    pub list_failure: Option<RoomsFailure>,
    pub create: Activity,
    pub start_dm: Activity,
    pub invite: InviteActivity,
    /// Who sent the open invite, once read.
    pub inviter: Option<InviterVm>,
}

/// What the core offers for rooms.
pub trait RoomsApi: Sized {
    /// The room list, in the order to draw it.
    fn room_list(&self) -> &ObservableList<RoomRow>;

    /// Whether the list is loaded, and where each action stands.
    fn rooms(&self) -> &Observable<RoomsVm>;

    /// Turn text (from a link or a test) into a room id, or say why it is not one.
    ///
    /// # Errors
    ///
    /// [`RoomsFailure::UnknownRoom`] when `text` is not a room id.
    fn parse_room_id(&self, text: &str) -> Result<RoomId, RoomsFailure>;

    /// Clear what the last create-room and direct-message requests produced. A dialog calls
    /// it when it opens.
    fn forget_dialog_results(&self);

    /// Clear the failure of the last invite answer, once another room is open.
    fn forget_invite_failure(&self);

    /// Open the live room list. Rows arrive through [`Self::poll_room_list`].
    fn start_room_list(&self, session: &Session<SignedIn>) -> BoxFuture<Result<(), RoomsFailure>>;

    /// Move what the homeserver reported since the last call into the list. Never blocks.
    fn poll_room_list(&self, session: &Session<SignedIn>);

    /// Open `room` and its timeline, replacing the room opened before, and report it through
    /// [`RoomsVm::open`]. Only the newest request writes there: an older one that finishes
    /// later, or that the port reports as [`RoomsFailure::Superseded`], leaves it alone. An
    /// invited room is not opened: the state reads [`RoomOpenState::Invited`] and the result
    /// is `Ok`.
    fn open_room(
        &self,
        session: &Session<SignedIn>,
        room: RoomId,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>>;

    /// Record that `room` could not be opened before the core was asked, for a GUI whose text
    /// is no room id or that has no signed-in session. Replaces any request still running.
    fn reject_open_room(&self, room: &str, failure: RoomsFailure);

    /// Create `room` and report it through [`RoomsVm::create`]. Ignored while one is running.
    fn create_room(
        &self,
        session: &Session<SignedIn>,
        room: NewRoom,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>>;

    /// Open a direct message with `user_id`, new or already there, and report it through
    /// [`RoomsVm::start_dm`]. Ignored while one is running.
    fn start_dm(
        &self,
        session: &Session<SignedIn>,
        user_id: String,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>>;

    /// Open the direct chat with all of `user_ids` together, new or already there, and report it
    /// through [`RoomsVm::start_dm`]. Ignored while one is running. With only one person it is
    /// [`Self::start_dm`].
    fn start_group_dm(
        &self,
        session: &Session<SignedIn>,
        user_ids: Vec<String>,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>>;

    /// Join (`accept`) or turn down the invite to `room`, reported through [`RoomsVm::invite`].
    /// Ignored while one is running.
    fn answer_invite(
        &self,
        session: &Session<SignedIn>,
        room: RoomId,
        accept: bool,
    ) -> BoxFuture<Result<(), RoomsFailure>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invite_always_has_the_senders_user_id() {
        let mut from = InviterVm {
            user: UserId::new("@mal:example.org"),
            name: Some(Arc::from("Bob")),
            message: None,
            chat: false,
            shared: Arc::new([]),
        };
        assert_eq!(from.from_line(), "From Bob (@mal:example.org)");
        from.name = None;
        assert_eq!(from.from_line(), "From @mal:example.org");
    }

    #[test]
    fn an_invite_says_how_the_sender_is_known() {
        let line = |chat, rooms: &[&str]| {
            InviterVm {
                user: UserId::new("@bob:example.org"),
                name: None,
                message: None,
                chat,
                shared: rooms.iter().map(|room| Arc::from(*room)).collect(),
            }
            .known_line()
        };
        assert!(line(false, &[]).contains("may be a stranger"));
        assert_eq!(line(true, &[]), "You have a direct chat with them.");
        assert_eq!(line(false, &["A", "B", "C"]), "You are both in: A, B, C");
        assert_eq!(
            line(true, &["A", "B", "C", "D", "E"]),
            "You have a direct chat with them, and are both in: A, B, C and 2 more"
        );
    }

    #[test]
    fn the_badge_counts_to_99_then_caps() {
        assert_eq!(badge_text(0), None);
        assert_eq!(badge_text(1).as_deref(), Some("1"));
        assert_eq!(badge_text(99).as_deref(), Some("99"));
        assert_eq!(badge_text(100).as_deref(), Some("99+"));
    }

    #[test]
    fn a_pill_shows_the_larger_of_its_counts() {
        assert_eq!(UnreadBadge::None.pill(0), None);
        assert_eq!(UnreadBadge::Dot.pill(0), None);
        assert_eq!(UnreadBadge::Count(3).pill(1).as_deref(), Some("3"));
        assert_eq!(UnreadBadge::Dot.pill(2).as_deref(), Some("2"));
        assert_eq!(UnreadBadge::Count(1).pill(4).as_deref(), Some("4"));
    }

    #[test]
    fn a_new_row_is_a_plain_joined_room_with_no_rights() {
        let row = RoomRow::new(RoomId::new("!a:example.org"), "General");
        assert_eq!(row.id, RoomId::new("!a:example.org"));
        assert_eq!(&*row.name, "General");
        assert_eq!(row.membership, Membership::Joined);
        assert_eq!(row.kind, RoomKind::Room);
        assert_eq!(row.unread, UnreadBadge::None);
        assert_eq!(row.mentions, 0);
        assert_eq!(row.avatar, None);
        assert!(!row.in_call());
        assert_eq!(row.order_key, 0);
        assert_eq!(row.moderate, None);
        assert_eq!(row.edit_room, None);
    }

    #[test]
    fn a_rooms_failure_names_its_cause() {
        let shown = [
            (
                RoomsFailure::InvalidUserId {
                    user_id: "nobody".to_owned(),
                },
                "nobody is not a Matrix user id",
            ),
            (RoomsFailure::OwnUserId, "someone other than you"),
            (RoomsFailure::MissingName, "Give it a name."),
            (
                RoomsFailure::MissingUserId,
                "Enter the user id of the person to chat with, like @name:example.org.",
            ),
            (
                RoomsFailure::UnknownRoom {
                    room_id: "!gone:example.org".to_owned(),
                },
                "!gone:example.org",
            ),
            (RoomsFailure::NotSignedIn, "Sign in first"),
            (RoomsFailure::SessionEnded, "session has ended"),
            (RoomsFailure::Superseded, "newer request"),
            (RoomsFailure::Busy, "earlier request"),
            (
                RoomsFailure::Unsupported { operation: "Knock" },
                "Knock is not available",
            ),
            (RoomsFailure::Failed { operation: "Join" }, "Join failed"),
        ];
        for (failure, cause) in shown {
            let text = failure.to_string();
            assert!(text.contains(cause), "{failure:?}: {text}");
        }
    }
}
