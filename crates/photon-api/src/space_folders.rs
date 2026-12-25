//! Folders that keep several spaces together on the rail.

use std::fmt;
use std::sync::Arc;

use crate::Observable;
use crate::ids::RoomId;
use crate::navigation::RailEntry;
use crate::navigation::RailItem;
use crate::navigation::RailUnread;
use crate::room_menu::RoomMove;
use crate::rooms::RoomsFailure;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// What a folder without a name is called.
pub const UNNAMED: &str = "Folder";

/// Names a folder for as long as it exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FolderId(pub u32);

/// One folder.
#[derive(Clone, PartialEq, Eq)]
pub struct SpaceFolder {
    pub id: FolderId,
    /// As typed, so it may be blank. [`Self::title`] is what to show.
    pub name: Arc<str>,
    /// Its spaces, also those that are not on the rail now. The rail's order counts, not this one.
    pub spaces: Vec<RoomId>,
    /// Its spaces are shown on the rail.
    pub open: bool,
}

// What people write stays out of logs.
impl fmt::Debug for SpaceFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpaceFolder")
            .field("id", &self.id)
            .field("spaces", &self.spaces)
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

impl SpaceFolder {
    /// The name to show.
    #[must_use]
    pub fn title(&self) -> &str {
        match self.name.trim() {
            "" => UNNAMED,
            name => name,
        }
    }
}

/// A change to the folders.
#[derive(Clone, PartialEq, Eq)]
pub enum FolderChange {
    /// Add an empty folder without a name, after the others.
    Add,
    Rename(FolderId, String),
    /// Remove the folder; its spaces stand on the rail by themselves again.
    Remove(FolderId),
    /// Put a space in this folder, out of the one it was in; `None` leaves it in none.
    Put(RoomId, Option<FolderId>),
    /// Show or fold the folder's spaces.
    SetOpen(FolderId, bool),
}

impl fmt::Debug for FolderChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Add => f.write_str("Add"),
            Self::Rename(id, _) => write!(f, "Rename({id:?})"),
            Self::Remove(id) => write!(f, "Remove({id:?})"),
            Self::Put(space, id) => write!(f, "Put({space:?}, {id:?})"),
            Self::SetOpen(id, open) => write!(f, "SetOpen({id:?}, {open})"),
        }
    }
}

/// What is moved on the rail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RailPart {
    Space(RoomId),
    /// The folder, with its spaces.
    Folder(FolderId),
}

/// Keeping spaces in folders, and in the user's order.
pub trait SpaceFoldersApi {
    /// The folders, in the order they were added.
    fn space_folders(&self) -> &Observable<Vec<SpaceFolder>>;

    /// Change the folders, and keep them for the next launch. A change to a folder that is gone
    /// does nothing.
    fn change_space_folders(&self, change: FolderChange);

    /// Move a space or a folder one step along the rail, on all of the user's devices. A space in
    /// a folder moves within it. `None` when [`moved`] says there is nowhere to go, and while
    /// another move is with the homeserver. The GUI must run the future.
    fn move_on_rail(
        &self,
        session: &Session<SignedIn>,
        part: &RailPart,
        step: RoomMove,
    ) -> Option<BoxFuture<Result<(), RoomsFailure>>>;
}

/// One row of the rail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RailRow<'a> {
    /// People, Home, or a space in no folder.
    Entry(&'a RailItem),
    Folder {
        folder: &'a SpaceFolder,
        /// Its spaces on the rail, in the rail's order; at least one.
        spaces: Vec<&'a RailItem>,
        /// What is new in all of them.
        unread: RailUnread,
    },
}

/// The rail's entries with `folders` in them. A folder stands where the first of its spaces
/// would; one with no space on the rail is left out.
#[must_use]
pub fn rail_rows<'a>(rail: &'a [RailItem], folders: &'a [SpaceFolder]) -> Vec<RailRow<'a>> {
    let mut rows = Vec::with_capacity(rail.len());
    for item in rail {
        let Some(home) = folder_of(&item.entry, folders) else {
            rows.push(RailRow::Entry(item));
            continue;
        };
        let begun = rows.iter_mut().find_map(|row| match row {
            RailRow::Folder {
                folder,
                spaces,
                unread,
            } if folder.id == home.id => Some((spaces, unread)),
            RailRow::Entry(_) | RailRow::Folder { .. } => None,
        });
        if let Some((spaces, unread)) = begun {
            spaces.push(item);
            *unread = both(*unread, item.unread);
        } else {
            rows.push(RailRow::Folder {
                folder: home,
                spaces: vec![item],
                unread: item.unread,
            });
        }
    }
    rows
}

/// The spaces of `rail` in the order they come in once `part` is moved one `step`, or `None` when
/// it is not there or already at that end. A space in a folder moves within it.
#[must_use]
pub fn moved(
    rail: &[RailItem],
    folders: &[SpaceFolder],
    part: &RailPart,
    step: RoomMove,
) -> Option<Vec<RoomId>> {
    // What moves as one: each folder's spaces, and each space by itself.
    let mut blocks: Vec<(Option<FolderId>, Vec<RoomId>)> = rail_rows(rail, folders)
        .into_iter()
        .filter_map(|row| match row {
            RailRow::Entry(item) => Some((None, vec![space_of(item)?])),
            RailRow::Folder { folder, spaces, .. } => {
                let spaces = spaces.into_iter().filter_map(space_of).collect();
                Some((Some(folder.id), spaces))
            }
        })
        .collect();
    match part {
        RailPart::Folder(id) => {
            let from = blocks.iter().position(|(folder, _)| *folder == Some(*id))?;
            swap(&mut blocks, from, step)?;
        }
        RailPart::Space(space) => {
            let from = blocks
                .iter()
                .position(|(_, spaces)| spaces.contains(space))?;
            match blocks.get_mut(from)? {
                (Some(_), spaces) => {
                    let from = spaces.iter().position(|held| held == space)?;
                    swap(spaces, from, step)?;
                }
                (None, _) => swap(&mut blocks, from, step)?,
            }
        }
    }
    Some(blocks.into_iter().flat_map(|(_, spaces)| spaces).collect())
}

fn space_of(item: &RailItem) -> Option<RoomId> {
    match &item.entry {
        RailEntry::Space(space) => Some(space.clone()),
        RailEntry::People | RailEntry::Home => None,
    }
}

/// Swap the one at `from` with its neighbour, if it has one there.
fn swap<T>(items: &mut [T], from: usize, step: RoomMove) -> Option<()> {
    let to = match step {
        RoomMove::Up => from.checked_sub(1)?,
        RoomMove::Down => from.checked_add(1)?,
    };
    (to < items.len()).then(|| items.swap(from, to))
}

/// The folder that holds `entry`.
#[must_use]
pub fn folder_of<'a>(entry: &RailEntry, folders: &'a [SpaceFolder]) -> Option<&'a SpaceFolder> {
    let RailEntry::Space(space) = entry else {
        return None;
    };
    folders.iter().find(|folder| folder.spaces.contains(space))
}

const fn both(one: RailUnread, other: RailUnread) -> RailUnread {
    RailUnread {
        count: one.count.saturating_add(other.count),
        mentioned: one.mentioned || other.mentioned,
        unread: one.unread || other.unread,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space(id: &str, count: u32) -> RailItem {
        RailItem {
            entry: RailEntry::Space(RoomId::new(id)),
            title: id.into(),
            avatar: None,
            unread: RailUnread {
                count,
                mentioned: count > 2,
                unread: count > 0,
            },
        }
    }

    fn folder(id: u32, name: &str, spaces: &[&str]) -> SpaceFolder {
        SpaceFolder {
            id: FolderId(id),
            name: name.into(),
            spaces: spaces.iter().copied().map(RoomId::new).collect(),
            open: false,
        }
    }

    /// Each row in a word: an entry's title, or a folder's with what it holds.
    fn told(rail: &[RailItem], folders: &[SpaceFolder]) -> Vec<String> {
        rail_rows(rail, folders)
            .into_iter()
            .map(|row| match row {
                RailRow::Entry(item) => item.title.to_string(),
                RailRow::Folder {
                    folder,
                    spaces,
                    unread,
                } => {
                    let held: Vec<_> = spaces.iter().map(|item| &*item.title).collect();
                    format!("{}[{}]{}", folder.title(), held.join(","), unread.count)
                }
            })
            .collect()
    }

    #[test]
    fn a_folder_stands_where_its_first_space_did_and_sums_what_is_new() {
        let rail = [
            space("!a", 1),
            space("!b", 1),
            space("!c", 5),
            space("!d", 0),
        ];
        let folders = [folder(1, "Work", &["!d", "!b", "!c"])];
        assert_eq!(told(&rail, &folders), ["!a", "Work[!b,!c,!d]6"]);
        assert!(matches!(
            rail_rows(&rail, &folders).last(),
            Some(RailRow::Folder { unread, .. }) if unread.mentioned && unread.unread
        ));
    }

    #[test]
    fn people_and_home_are_in_no_folder_and_a_folder_with_no_space_here_is_left_out() {
        let people = RailItem {
            entry: RailEntry::People,
            ..space("People", 0)
        };
        let rail = [people, space("!a", 0)];
        let folders = [folder(1, "Gone", &["!left"]), folder(2, " ", &["!a"])];
        assert_eq!(told(&rail, &folders), ["People", "Folder[!a]0"]);
        assert_eq!(told(&rail, &[]), ["People", "!a"]);
    }

    #[test]
    fn a_space_moves_past_a_whole_folder_and_within_its_own() {
        let people = RailItem {
            entry: RailEntry::People,
            ..space("People", 0)
        };
        let rail = [people, space("!a", 0), space("!b", 0), space("!c", 0), space("!d", 0)];
        let folders = [folder(1, "Work", &["!b", "!c"])];
        let after = |part: RailPart, step| {
            let order = moved(&rail, &folders, &part, step)?;
            Some(order.iter().map(ToString::to_string).collect::<String>())
        };
        let space = |id: &str| RailPart::Space(RoomId::new(id));
        let work = || RailPart::Folder(FolderId(1));
        let cases = [
            (space("!a"), RoomMove::Down, Some("!b!c!a!d")),
            (space("!d"), RoomMove::Up, Some("!a!d!b!c")),
            (space("!b"), RoomMove::Down, Some("!a!c!b!d")),
            (work(), RoomMove::Up, Some("!b!c!a!d")),
            (work(), RoomMove::Down, Some("!a!d!b!c")),
            (space("!a"), RoomMove::Up, None),
            (space("!b"), RoomMove::Up, None),
            (space("!c"), RoomMove::Down, None),
            (space("!d"), RoomMove::Down, None),
            (space("!gone"), RoomMove::Up, None),
            (RailPart::Folder(FolderId(2)), RoomMove::Up, None),
        ];
        for (part, step, expected) in cases {
            assert_eq!(after(part.clone(), step).as_deref(), expected, "{part:?} {step:?}");
        }
    }

    #[test]
    fn a_folders_name_stays_out_of_logs() {
        let secret = folder(1, "Secret", &[]);
        let rename = FolderChange::Rename(FolderId(1), "Secret".to_owned());
        assert!(!format!("{secret:?} {rename:?}").contains("Secret"));
    }
}
