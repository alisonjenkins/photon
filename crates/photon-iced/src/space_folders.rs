//! The card that puts the spaces on the rail in order and in folders, which the button at the
//! rail's foot opens.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::space;
use iced::widget::text;
use iced::widget::tooltip;
use photon_api::navigation::RailEntry;
use photon_api::navigation::RailItem;
use photon_api::room_menu::RoomMove;
use photon_api::rooms::RoomsFailure;
use photon_api::space_folders::FolderChange;
use photon_api::space_folders::FolderId;
use photon_api::space_folders::RailPart;
use photon_api::space_folders::RailRow;
use photon_api::space_folders::SpaceFolder;
use photon_api::space_folders::UNNAMED;
use photon_api::space_folders::folder_of;
use photon_api::space_folders::moved;
use photon_api::space_folders::rail_rows;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::focusable_controls::focusable_checkbox;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;

/// The field for the folder's name, which takes focus when a folder is added.
pub const NAME_FIELD: &str = "space-folder-name";

/// The card's title.
pub const TITLE: &str = "Arrange spaces";

/// The button that adds a folder.
pub const NEW: &str = "New folder";

/// The button that removes the picked folder.
pub const REMOVE: &str = "Remove this folder";

/// What the card says while there is no folder.
const NONE_YET: &str = "A folder keeps several spaces together in the bar on the left.";

/// The tallest the list of spaces gets before it scrolls.
const LIST: f32 = 320.0;

/// The size of a button that moves something.
const MOVE: f32 = 26.0;

/// What the folders react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceFoldersMsg {
    Open,
    /// Show this folder in the card.
    Pick(FolderId),
    /// Add a folder and show it in the card.
    Add,
    Change(FolderChange),
    /// Move a space or a folder along the rail.
    Move(RailPart, RoomMove),
    /// The move ended.
    Moved(Result<(), RoomsFailure>),
    Close,
}

/// The card: closed, or open with the folder it shows.
#[derive(Debug, Default)]
pub struct SpaceFoldersArea {
    open: bool,
    picked: Option<FolderId>,
    /// Why the last move did not work.
    failure: Option<RoomsFailure>,
}

const fn send(message: SpaceFoldersMsg) -> Message {
    Message::SpaceFolders(message)
}

const fn change(change: FolderChange) -> Message {
    send(SpaceFoldersMsg::Change(change))
}

impl SpaceFoldersArea {
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        self.failure = None;
    }

    /// Say why the last move did not work, or nothing.
    pub fn show_failure(&mut self, failure: Option<RoomsFailure>) {
        self.failure = failure;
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
            .chain([focusable_button(text(tr(NEW)), send(SpaceFoldersMsg::Add))
                .style(look::secondary)
                .boxed()]);
        let mut lines =
            column![text(tr(TITLE)).size(20), row![].extend(tabs).spacing(8).wrap(),].spacing(10);
        lines = match picked {
            Some(folder) => lines.push(name(folder, rail, folders)),
            None => lines.push(text(tr(NONE_YET)).style(look::quiet_text).boxed()),
        };
        lines = lines.push(spaces(picked, rail, folders));
        if let Some(failure) = &self.failure {
            lines = lines.push(text(failure.to_string()).boxed());
        }
        if let Some(folder) = picked {
            let remove = change(FolderChange::Remove(folder.id));
            lines = lines.push(
                focusable_button(text(tr(REMOVE)), remove)
                    .style(look::danger)
                    .boxed(),
            );
        }
        lines = lines.push(
            focusable_button(text(tr!("Done")), send(SpaceFoldersMsg::Close))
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

/// `folder`'s name, and the buttons that move it along the rail.
fn name<'a>(
    folder: &'a SpaceFolder,
    rail: &'a [RailItem],
    folders: &'a [SpaceFolder],
) -> Element<'a, Message> {
    let id = folder.id;
    let name = text_input(tr(UNNAMED), &*folder.name)
        .id(NAME_FIELD)
        .on_input(move |name| change(FolderChange::Rename(id, name)))
        .width(Fill);
    let part = RailPart::Folder(id);
    row![name, moves(&part, folder.title(), rail, folders)]
        .spacing(8)
        .align_y(Center)
        .boxed()
}

/// The spaces on the `rail`, in its order, each with the buttons that move it. While a folder is
/// `picked`, each has a tick for being in it.
fn spaces<'a>(
    picked: Option<&'a SpaceFolder>,
    rail: &'a [RailItem],
    folders: &'a [SpaceFolder],
) -> Element<'a, Message> {
    let shown = rail_rows(rail, folders).into_iter().flat_map(|row| match row {
        RailRow::Entry(item) => vec![item],
        RailRow::Folder { spaces, .. } => spaces,
    });
    let lines = shown.filter_map(|item| {
        let RailEntry::Space(space) = &item.entry else {
            return None;
        };
        let home = folder_of(&item.entry, folders);
        let what = picked.map_or_else(
            || text(&*item.title).boxed(),
            |picked| {
                let id = picked.id;
                let held = home.is_some_and(|home| home.id == id);
                let label = match home {
                    Some(home) if !held => tr!("{space} (now in {folder})", space = item.title, folder = home.title()),
                    _ => item.title.to_string(),
                };
                let space = space.clone();
                focusable_checkbox(label, held, move |held| {
                    change(FolderChange::Put(space.clone(), held.then_some(id)))
                })
            },
        );
        let part = RailPart::Space(space.clone());
        Some(
            row![
                container(what).width(Fill),
                moves(&part, &item.title, rail, folders)
            ]
            .spacing(8)
            .align_y(Center)
            .boxed(),
        )
    });
    scrollable(column(lines).spacing(6).width(Fill))
        .height(Fit.max(LIST))
        .boxed()
}

/// The buttons that move `part`, called `title`, up and down the rail. One with nowhere to go
/// leaves its room empty, so that the other stays where it is.
fn moves<'a>(
    part: &RailPart,
    title: &str,
    rail: &[RailItem],
    folders: &[SpaceFolder],
) -> Element<'a, Message> {
    let button = |step, icon, words: String| {
        if moved(rail, folders, part, step).is_none() {
            return space().width(MOVE).boxed();
        }
        let press = focusable_button(
            container(icons::tinted(icon, 16.0, look::quiet)).center(MOVE),
            send(SpaceFoldersMsg::Move(part.clone(), step)),
        )
        .named(words.as_str())
        .padding(0)
        .style(look::ghost);
        let words = container(text(words).size(look::size::SMALL))
            .padding([4, 8])
            .style(look::raised);
        tooltip(press, words)
            .position(tooltip::Position::Top)
            .gap(4)
            .boxed()
    };
    row![
        button(RoomMove::Up, Icon::ChevronUp, tr!("Move {title} up", title = title)),
        button(RoomMove::Down, Icon::ChevronDown, tr!("Move {title} down", title = title)),
    ]
    .spacing(2)
    .boxed()
}
