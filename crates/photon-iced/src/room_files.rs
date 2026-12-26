//! The files page: the open room's pictures and files, newest first.
//!
//! It opens in the side panel ([`crate::side`]) from the timeline's Files button. A press on a
//! picture opens the viewer, which steps through the pictures listed here.

use std::sync::Arc;

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::container;
use iced::widget::image;
use iced::widget::row;
use iced::widget::text;
use photon_api::EventId;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::media::format_size;
use photon_api::room_files::RoomFile;
use photon_api::room_files::RoomFilesState;
use photon_api::room_files::RoomFilesVm;
use photon_api::timeline::Attachment;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::image_viewer::ViewerMsg;
use crate::look;
use crate::media::FilesMsg;
use crate::media::Pictures;
use crate::media::Shown;
use crate::media::Wanted;
use crate::shell::Message;
use crate::side;
use crate::timeline::Covers;
use crate::trust;

/// The button over the timeline that opens the page, and its title.
pub const FILES: &str = "Files";
/// Saves a file.
pub const SAVE: &str = "Save";
/// Uncovers a picture, in its square.
pub const UNCOVER: &str = "Show";
/// Goes to the message a file came in.
pub const SHOW: &str = "Show in chat";
/// Reads the next part of the list.
pub const OLDER: &str = "Show older files";
/// Reads it again, after it failed.
pub const RETRY: &str = "Try again";

/// A picture's square on the page.
const TILE: f32 = 56.0;

/// Something about the files page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomFilesMsg {
    /// The Files button: open the open room's files, or close them.
    Toggle,
    Close,
    /// Read the next part.
    More,
    /// A part was read; the core has published it.
    Read,
    /// Go to the message a file came in.
    Show(EventId),
    /// Uncover the picture this key names.
    Uncover(Arc<str>),
}

const fn send(message: RoomFilesMsg) -> Message {
    Message::RoomFiles(message)
}

/// The open page as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct RoomFilesArea {
    page: Option<RoomFilesVm>,
    /// Which pictures are covered. Until this is known, every one is.
    covers: Option<Covers>,
}

impl RoomFilesArea {
    /// Keep the open page, or nothing once it closes.
    pub fn show(&mut self, page: Option<&RoomFilesVm>) {
        self.page = page.cloned();
    }

    /// Take which pictures are covered.
    pub fn show_covers(&mut self, covers: Covers) {
        self.covers = Some(covers);
    }

    /// Whether `file` is a covered picture, which must not be fetched.
    #[must_use]
    pub fn covered(&self, file: &RoomFile) -> bool {
        self.covers
            .as_ref()
            .is_none_or(|covers| covers.covers_file(file))
    }

    /// The page is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.page.is_some()
    }

    /// The square of each picture listed.
    pub fn wanted_pictures(&self) -> impl Iterator<Item = Wanted> + '_ {
        let files = self.page.iter().flat_map(|page| page.files.iter());
        let shown = files.filter(|file| !self.covered(file));
        shown.filter_map(|file| match &file.attachment {
            Attachment::Image { key, .. } => {
                Some((MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
            }
            Attachment::File { .. }
            | Attachment::Sticker { .. }
            | Attachment::Audio { .. }
            | Attachment::Video { .. }
            | Attachment::Voice { .. } => None,
        })
    }

    /// The open page, or nothing when none is open.
    #[must_use]
    pub fn view(&self, pictures: &Pictures) -> Option<Element<'_, Message>> {
        let page = self.page.as_ref()?;
        let mut lines = Column::<Element<'_, Message>>::new().spacing(14).width(Fill);
        for file in page.files.iter() {
            lines = lines.push(file_lines(file, self.covered(file), pictures));
        }
        Some(side::page(
            tr(FILES).to_owned(),
            tr!("Close files"),
            send(RoomFilesMsg::Close),
            lines.extend(foot(page)).boxed(),
        ))
    }
}

/// What stands under the files: how far they are read, and the way on.
fn foot(page: &RoomFilesVm) -> Vec<Element<'_, Message>> {
    let quiet = |words| {
        text(words)
            .size(look::size::SMALL)
            .style(look::quiet_text)
            .width(Fill)
            .boxed()
    };
    let more = |label| {
        focusable_button(text(label).size(look::size::BODY), send(RoomFilesMsg::More))
            .style(look::secondary)
            .boxed()
    };
    match page.state {
        RoomFilesState::Reading => vec![quiet(tr!("Looking for files…"))],
        RoomFilesState::More if page.files.is_empty() => {
            vec![quiet(tr!("No files among the newest messages.")), more(tr(OLDER))]
        }
        RoomFilesState::More => vec![more(tr(OLDER))],
        RoomFilesState::All if page.files.is_empty() => {
            vec![quiet(tr!("No files have been sent here."))]
        }
        RoomFilesState::All => Vec::new(),
        RoomFilesState::Failed => {
            vec![quiet(tr!("The room's files could not be read.")), more(tr(RETRY))]
        }
    }
}

/// A file's name and size, who sent it and when, and what can be done with it.
fn file_lines<'a>(
    file: &'a RoomFile,
    covered: bool,
    pictures: &Pictures,
) -> Element<'a, Message> {
    let small = |words: String| {
        text(words)
            .size(look::size::SMALL)
            .style(look::quiet_text)
            .width(Fill)
            .boxed()
    };
    let (name, key, size) = match &file.attachment {
        Attachment::Image { name, key, .. } | Attachment::Sticker { name, key, .. } => {
            (name, key, None)
        }
        Attachment::File {
            name, key, size, ..
        }
        | Attachment::Audio {
            name, key, size, ..
        }
        | Attachment::Video {
            name, key, size, ..
        }
        | Attachment::Voice {
            name, key, size, ..
        } => (name, key, *size),
    };
    let mut about = column![
        text(name.to_string())
            .size(look::size::BODY)
            .wrapping(text::Wrapping::WordOrGlyph)
            .width(Fill)
            .boxed()
    ]
    .spacing(2);
    if let Some(size) = size {
        about = about.push(small(format_size(size)));
    }
    let save = Message::Files(FilesMsg::Save {
        key: MediaKey::new(Arc::clone(key)),
        name: Arc::clone(name),
        open: false,
    });
    let button = |label, press| {
        focusable_button(text(label).size(look::size::SMALL), press)
            .padding([2, 0])
            .style(look::ghost)
    };
    about = about.push(small(file.sender.to_string()));
    if let Some(issue) = file.trust {
        about = about.push(trust::mark(issue));
    }
    let about = about
        .push(small(file.when.to_string()))
        .push(
            row![
                button(tr(SAVE), save),
                button(tr(SHOW), send(RoomFilesMsg::Show(file.event.clone()))),
            ]
            .spacing(12)
            .boxed(),
        );
    if !matches!(file.attachment, Attachment::Image { .. }) {
        return about.boxed();
    }
    if covered {
        let words = text(tr(UNCOVER)).size(look::size::SMALL);
        let uncover = send(RoomFilesMsg::Uncover(Arc::clone(key)));
        let tile = focusable_button(container(words).center(TILE), uncover)
            .padding(0)
            .style(look::secondary);
        return row![tile, about].spacing(8).boxed();
    }
    let shown = pictures.get(&MediaKey::new(Arc::clone(key)), PictureSize::Avatar);
    let open = Message::Viewer(ViewerMsg::OpenFile {
        key: Arc::clone(key),
        name: Arc::clone(name),
    });
    let tile = focusable_button(tile(shown), open)
        .named(name.to_string())
        .padding(0)
        .style(look::ghost);
    row![tile, about].spacing(8).boxed()
}

/// A picture's square, plain until it is loaded.
fn tile<'a>(shown: Option<&Shown>) -> Element<'a, Message> {
    if let Some(Shown::Ready { handle, .. }) = shown {
        return image(handle.clone())
            .width(TILE)
            .height(TILE)
            .content_fit(iced::ContentFit::Cover)
            .border_radius(6)
            .boxed();
    }
    container(text("")).center(TILE).style(look::raised).boxed()
}
