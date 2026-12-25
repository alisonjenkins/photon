//! The card that puts spaces in folders on the rail, which the button at the rail's foot opens.

use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use iced::widget::text_input;
use photon_api::navigation::RailEntry;
use photon_api::navigation::RailItem;
use photon_api::space_folders::FolderChange;
use photon_api::space_folders::FolderId;
use photon_api::space_folders::SpaceFolder;
use photon_api::space_folders::UNNAMED;
use photon_api::space_folders::folder_of;

use crate::focusable_button::focusable_button;
use crate::focusable_controls::focusable_checkbox;
use crate::look;
use crate::shell::Message;

/// The field for the folder's name, which takes focus when a folder is added.
pub const NAME_FIELD: &str = "space-folder-name";

/// The card's title.
pub const TITLE: &str = "Space folders";

/// The button that adds a folder.
pub const NEW: &str = "New folder";

/// The button that removes the picked folder.
pub const REMOVE: &str = "Remove this folder";

/// What the card says while there is no folder.
const NONE_YET: &str = "A folder keeps several spaces together in the bar on the left.";

/// The tallest the list of spaces gets before it scrolls.
const LIST: f32 = 320.0;

/// What the folders react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceFoldersMsg {
    Open,
    /// Show this folder in the card.
    Pick(FolderId),
    /// Add a folder and show it in the card.
    Add,
    Change(FolderChange),
    Close,
}

/// The card: closed, or open with the folder it shows.
#[derive(Debug, Default)]
pub struct SpaceFoldersArea {
    open: bool,
    picked: Option<FolderId>,
}

const fn send(message: SpaceFoldersMsg) -> Message {
    Message::SpaceFolders(message)
}

const fn change(change: FolderChange) -> Message {
    send(SpaceFoldersMsg::Change(change))
}

impl SpaceFoldersArea {
    pub const fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    pub const fn pick(&mut self, folder: Option<FolderId>) {
        self.picked = folder;
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// The card over `rail` and its `folders`, or `None` while it is closed.
    #[must_use]
    pub fn card<'a>(
        &self,
        rail: &'a [RailItem],
        folders: &'a [SpaceFolder],
    ) -> Option<Element<'a, Message>> {
        if !self.open {
            return None;
        }
        // The first one when the picked one is gone.
        let picked = folders
            .iter()
            .find(|folder| Some(folder.id) == self.picked)
            .or_else(|| folders.first());
        let tabs = folders
            .iter()
            .map(|folder| {
                let lit = picked.is_some_and(|picked| picked.id == folder.id);
                focusable_button(text(folder.title()), send(SpaceFoldersMsg::Pick(folder.id)))
                    .style(if lit { look::primary } else { look::secondary })
                    .boxed()
            })
            .chain([focusable_button(text(NEW), send(SpaceFoldersMsg::Add))
                .style(look::secondary)
                .boxed()]);
        let mut lines =
            column![text(TITLE).size(20), row![].extend(tabs).spacing(8).wrap(),].spacing(10);
        lines = match picked {
            Some(folder) => lines.extend(contents(folder, rail, folders)),
            None => lines.push(text(NONE_YET).style(look::quiet_text).boxed()),
        };
        lines = lines.push(
            focusable_button(text("Done"), send(SpaceFoldersMsg::Close))
                .style(look::ghost)
                .boxed(),
        );
        Some(
            container(lines)
                .padding(16)
                .width(Fit.max(480))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

/// `folder`'s name, a tick for each space on the `rail`, and the button that removes it.
fn contents<'a>(
    folder: &'a SpaceFolder,
    rail: &'a [RailItem],
    folders: &'a [SpaceFolder],
) -> [Element<'a, Message>; 3] {
    let id = folder.id;
    let name = text_input(UNNAMED, &*folder.name)
        .id(NAME_FIELD)
        .on_input(move |name| change(FolderChange::Rename(id, name)))
        .width(Fill)
        .boxed();
    let spaces = rail.iter().filter_map(|item| {
        let RailEntry::Space(space) = &item.entry else {
            return None;
        };
        let home = folder_of(&item.entry, folders);
        let held = home.is_some_and(|home| home.id == id);
        let label = match home {
            Some(home) if !held => format!("{} (now in {})", item.title, home.title()),
            _ => item.title.to_string(),
        };
        let space = space.clone();
        Some(focusable_checkbox(label, held, move |held| {
            change(FolderChange::Put(space.clone(), held.then_some(id)))
        }))
    });
    let list = scrollable(column(spaces).spacing(6).width(Fill))
        .height(Fit.max(LIST))
        .boxed();
    let remove = focusable_button(text(REMOVE), change(FolderChange::Remove(id)))
        .style(look::danger)
        .boxed();
    [name, list, remove]
}
