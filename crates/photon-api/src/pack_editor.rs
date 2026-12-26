//! Making and changing a room's packs of custom emoji and stickers (spec 021 M21).

use std::fmt;
use std::sync::Arc;

use photon_text::tr;

use crate::RoomId;
use crate::image_packs::PackUse;
use crate::media::MediaKey;
use crate::observable::Observable;
use crate::rooms::RoomsFailure;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// The packs of one room, open to be changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomPacksVm {
    pub room: RoomId,
    pub packs: Arc<[RoomPackVm]>,
    /// This user may change them.
    pub may_change: bool,
    /// The pack being changed.
    pub draft: Option<PackDraftVm>,
    /// Something is with the homeserver, and nothing can be changed until it answers.
    pub busy: bool,
    pub failure: Option<PackFailure>,
}

/// One pack of the room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomPackVm {
    /// Its key in the room.
    pub key: Arc<str>,
    pub name: Arc<str>,
    pub pictures: usize,
}

/// A pack as it is being changed. Nobody else sees it before it is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackDraftVm {
    pub name: Arc<str>,
    pub pictures: Arc<[PackPictureVm]>,
    /// It is not in the room yet.
    pub new: bool,
    /// There is something to save.
    pub changed: bool,
}

/// One picture of a pack being changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackPictureVm {
    pub picture: MediaKey,
    /// What is typed between colons for it.
    pub name: Arc<str>,
    pub emoji: bool,
    pub sticker: bool,
    /// It can be an emoji. A large one can only be a sticker.
    pub may_be_emoji: bool,
}

/// A change to the open pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackEdit {
    /// Call the pack this.
    Name(String),
    /// Call this picture that. Only what can be typed between colons is kept.
    PictureName { at: usize, name: String },
    /// Use this picture as an emoji or a sticker, or not. It is always one of them.
    Use { at: usize, kind: PackUse, on: bool },
    /// Take this picture out.
    Remove { at: usize },
}

/// A picture file for a pack.
#[derive(Clone, PartialEq, Eq)]
pub struct PackFile {
    /// What the file is called, which names the picture at first.
    pub name: String,
    pub bytes: Vec<u8>,
}

// A file's name and bytes stay out of logs.
impl fmt::Debug for PackFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PackFile")
            .field("bytes", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

/// Why the packs are not as this user wanted them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackFailure {
    Server(RoomsFailure),
    /// Somebody else changed the pack since it was opened.
    ChangedMeanwhile,
    /// It has more pictures than a room can keep in one pack.
    Full,
    /// Two pictures have one name, or one has none.
    Names,
    /// These files are no pictures that can be in a pack, or too large ones.
    Refused(Arc<[Arc<str>]>),
}

impl fmt::Display for PackFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Server(failure) => failure.fmt(f),
            Self::ChangedMeanwhile => f.write_str(tr!(
                "Somebody else changed this pack in the meantime. Go back and open it again."
            )),
            Self::Full => f.write_str(tr!(
                "This pack is full. Take some pictures out, or start another pack."
            )),
            Self::Names => f.write_str(tr!("Each picture needs a name of its own.")),
            Self::Refused(files) => f.write_str(&tr!(
                "Not added: {files}. A picture is a PNG, JPEG, GIF or WebP file of up to 2 MiB, no larger than 2,048 by 2,048.",
                files = files.join(", ")
            )),
        }
    }
}

/// Making and changing a room's packs.
pub trait PackEditorApi {
    /// The packs of the room that was opened, once they are read. `None` while none is open.
    fn room_packs(&self) -> &Observable<Option<RoomPacksVm>>;

    /// Read the packs of `room`, to change them.
    fn open_room_packs(&self, s: &Session<SignedIn>, room: &RoomId) -> BoxFuture<()>;

    fn close_room_packs(&self);

    /// Start a pack.
    fn new_pack(&self);

    /// Open the pack `key` of the room, to change it.
    fn edit_pack(&self, key: &str);

    /// Change the open pack. Nothing is sent before [`Self::save_pack`].
    fn change_pack(&self, edit: PackEdit);

    /// Upload `files` and put them in the open pack. `None` when no pack can be changed now.
    /// The place and device a photo was taken with are taken out first.
    fn add_to_pack(&self, s: &Session<SignedIn>, files: Vec<PackFile>) -> Option<BoxFuture<()>>;

    /// Go back to the list, without the changes to the open pack.
    fn leave_pack(&self);

    /// Save the open pack in the room, for everybody in it. `None` when it cannot be saved now;
    /// [`Self::room_packs`] says why.
    fn save_pack(&self, s: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Take the pack `key` out of the room. Messages keep its pictures.
    fn delete_pack(&self, s: &Session<SignedIn>, key: &str) -> Option<BoxFuture<()>>;
}
