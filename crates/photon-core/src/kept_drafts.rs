//! Drafts kept between launches, served through `KeptDraftsApi`: what is written down, and
//! which rooms hold a draft.
//!
//! Drafts are the user's messages, so nothing here logs them.

use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::DraftId;
use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::drafts::MentionCandidate;
use photon_api::drafts::MentionTarget;
use photon_api::drafts::ReplyVm;
use photon_api::emoji::PickedEmoji;
use photon_api::kept_drafts::DraftedRooms;
use photon_api::media::MediaKey;
use photon_api::timeline::OutgoingMessage;
use serde::Deserialize;
use serde::Serialize;

use crate::commands;
use crate::drafts;
use crate::mentions::mentions_in;
use crate::request_ui_wake;

/// One draft as it is written down.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptDraft {
    room: String,
    /// The root of the thread it is in, unless it is the room's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reply: Option<KeptReply>,
    /// Whom the names picked into it mean.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    people: Vec<KeptPerson>,
}

// What the user wrote stays out of logs.
impl std::fmt::Debug for KeptDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeptDraft")
            .field("room", &self.room)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KeptReply {
    event: String,
    label: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KeptPerson {
    /// Nobody for a name that means the whole room, or another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    user: Option<String>,
    /// The other room it links to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    other: Option<String>,
    /// The people of the group it means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<Vec<String>>,
    /// The custom emoji it stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    emoji: Option<KeptEmoji>,
    name: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KeptEmoji {
    picture: String,
    name: String,
    says: String,
}

impl KeptEmoji {
    fn picked(&self) -> PickedEmoji {
        PickedEmoji {
            picture: MediaKey::new(self.picture.as_str()),
            name: self.name.as_str().into(),
            says: self.says.as_str().into(),
        }
    }
}

impl KeptDraft {
    /// Draft `id` holding `text`; `None` for a field that is not a message's.
    pub fn new(
        id: &DraftId,
        text: &str,
        reply: Option<ReplyVm>,
        people: Vec<MentionCandidate>,
    ) -> Option<Self> {
        let (room, thread) = match id {
            DraftId::Composer(room) => (room, None),
            DraftId::Thread { room, root } => (room, Some(root.to_string())),
            _ => return None,
        };
        Some(Self {
            room: room.to_string(),
            thread,
            text: text.to_owned(),
            reply: reply.map(|reply| KeptReply {
                event: reply.event.to_string(),
                label: reply.label.to_string(),
            }),
            people: people
                .into_iter()
                .map(|person| {
                    let mut emoji = None;
                    let (user, other, group) = match person.target {
                        MentionTarget::User(user) => (Some(user.to_string()), None, None),
                        MentionTarget::Room => (None, None, None),
                        MentionTarget::Group(members) => {
                            let members = members.iter().map(ToString::to_string).collect();
                            (None, None, Some(members))
                        }
                        MentionTarget::OtherRoom(other) => (None, Some(other.to_string()), None),
                        MentionTarget::Emoji(picked) => {
                            emoji = Some(KeptEmoji {
                                picture: picked.picture.as_str().to_owned(),
                                name: picked.name.to_string(),
                                says: picked.says.to_string(),
                            });
                            // An older Photon takes this for a group of nobody.
                            (None, None, Some(Vec::new()))
                        }
                    };
                    KeptPerson {
                        user,
                        other,
                        group,
                        emoji,
                        name: person.name.to_string(),
                    }
                })
                .collect(),
        })
    }

    /// The message to send for it; `None` when it holds no text.
    pub fn outgoing(&self) -> Option<OutgoingMessage> {
        let mentions = mentions_in(&self.text, &self.people());
        let mut message = commands::written(drafts::outgoing(&self.id(), &self.text, mentions)?);
        message.in_reply_to = self.reply().map(|reply| reply.event);
        Some(message)
    }

    pub fn id(&self) -> DraftId {
        let room = RoomId::new(self.room.as_str());
        match &self.thread {
            Some(event) => DraftId::Thread {
                room,
                root: EventId::new(event.as_str()),
            },
            None => DraftId::Composer(room),
        }
    }

    pub fn reply(&self) -> Option<ReplyVm> {
        self.reply.as_ref().map(|reply| ReplyVm {
            event: EventId::new(reply.event.as_str()),
            label: reply.label.as_str().into(),
        })
    }

    pub fn people(&self) -> Vec<MentionCandidate> {
        self.people
            .iter()
            .map(|person| MentionCandidate {
                target: match (&person.user, &person.other, &person.group) {
                    _ if let Some(emoji) = &person.emoji => MentionTarget::Emoji(emoji.picked()),
                    (Some(user), _, _) => MentionTarget::User(UserId::new(user.as_str())),
                    (None, Some(other), _) => MentionTarget::OtherRoom(RoomId::new(other.as_str())),
                    (None, None, Some(members)) => MentionTarget::Group(
                        members.iter().map(|id| UserId::new(id.as_str())).collect(),
                    ),
                    (None, None, None) => MentionTarget::Room,
                },
                name: person.name.as_str().into(),
                avatar: None,
            })
            .collect()
    }
}

/// `drafts` as they are written down, always the same for the same drafts; `None` for none.
pub fn written(mut drafts: Vec<KeptDraft>) -> Option<String> {
    if drafts.is_empty() {
        return None;
    }
    drafts.sort_by(|a, b| (&a.room, &a.thread).cmp(&(&b.room, &b.thread)));
    serde_json::to_string(&drafts)
        .inspect_err(|error| tracing::warn!(%error, "the drafts could not be written down"))
        .ok()
}

/// The drafts `text` holds; none when it is not what [`written`] writes.
pub fn read(text: &str) -> Vec<KeptDraft> {
    serde_json::from_str(text).unwrap_or_else(|error: serde_json::Error| {
        // Its words could quote a draft, so only what kind of error it was is logged.
        tracing::warn!(kind = ?error.classify(), "the kept drafts could not be read");
        Vec::new()
    })
}

/// Which rooms hold a draft, and what was last kept.
#[derive(Debug)]
pub struct KeptDraftsShared {
    rooms: Observable<DraftedRooms>,
    state: Mutex<State>,
    /// Held through each write, so that two never end in the wrong order.
    pub writing: futures_util::lock::Mutex<()>,
}

#[derive(Default)]
struct State {
    /// Goes up with each write and when the account signs out, so that work begun before is
    /// known.
    turn: u64,
    /// The drafts kept before have been read, so that writing loses none.
    ready: bool,
    /// What was last kept.
    kept: Option<String>,
}

// What was kept is the user's drafts.
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("turn", &self.turn)
            .field("ready", &self.ready)
            .finish_non_exhaustive()
    }
}

impl KeptDraftsShared {
    pub fn new() -> Self {
        Self {
            rooms: Observable::new(DraftedRooms::default(), request_ui_wake),
            state: Mutex::default(),
            writing: futures_util::lock::Mutex::default(),
        }
    }

    pub const fn rooms(&self) -> &Observable<DraftedRooms> {
        &self.rooms
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// These rooms hold a draft now.
    pub fn mark(&self, rooms: DraftedRooms) {
        if *self.rooms.snapshot() != rooms {
            self.rooms.publish(rooms);
        }
    }

    /// The turn a read belongs to.
    pub fn turn(&self) -> u64 {
        self.state().turn
    }

    /// The drafts kept before were `kept`. `false` when their account has signed out since.
    pub fn was_read(&self, turn: u64, kept: Option<String>) -> bool {
        let mut state = self.state();
        if state.turn != turn {
            return false;
        }
        state.ready = true;
        state.kept = kept;
        true
    }

    /// The turn to write `drafts` in, when they need writing; they count as kept from now on.
    pub fn take(&self, drafts: Option<&String>) -> Option<u64> {
        let mut state = self.state();
        if !state.ready || state.kept.as_ref() == drafts {
            return None;
        }
        state.kept = drafts.cloned();
        state.turn = state.turn.wrapping_add(1);
        Some(state.turn)
    }

    /// The write of `turn` failed: whatever the drafts are at the next look, they need writing.
    pub fn not_kept(&self, turn: u64) {
        let mut state = self.state();
        if state.turn == turn {
            // Nothing is written like this, so it differs from any drafts.
            state.kept = Some(String::new());
        }
    }

    /// The account signed out, and its store went with it.
    pub fn forget(&self) {
        let mut state = self.state();
        *state = State {
            turn: state.turn.wrapping_add(1),
            ..State::default()
        };
        drop(state);
        self.mark(DraftedRooms::default());
    }
}
