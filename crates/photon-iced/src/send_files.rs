//! The card with the files about to be sent: chosen, dropped on the window, or copied in a file
//! manager and pasted.
//!
//! It lists each file with its size and a way to leave it out, and takes a caption, which goes
//! with the first. Send reads and sends them one after another, in the order shown, so only one
//! is in memory at a time. Large pictures and videos can be made smaller on the way. When one
//! cannot be sent, it and the ones after it stay on the card.

use std::path::PathBuf;

use iced::Alignment;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::task::Handle;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use iced::widget::text_input;
use iced::window;
use photon_api::DraftId;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::media::format_size;
use photon_api::smaller::may_shrink;
use photon_native::files::ChosenFile;
use photon_native::files::FoundFile;

use crate::attach::Found;
use crate::composer::ComposerMsg;
use crate::focusable_button::focusable_button;
use crate::focusable_controls::focusable_checkbox;
use crate::look;
use crate::shell::Message;
use crate::thread_window::ThreadWindowMsg;

/// The hint in the caption field.
pub const CAPTION: &str = "Add a caption";
/// The button that sends the files.
pub const SEND_FILES: &str = "Send";
/// The button that closes the card and sends nothing.
pub const CANCEL_FILES: &str = "Cancel";
/// The button that leaves one file out.
pub const LEAVE_OUT: &str = "Remove";
/// The choice to send large pictures and videos with fewer pixels.
pub const MAKE_SMALLER: &str = "Make large pictures and videos smaller";
/// What the card says while that is done.
pub const MAKING_SMALLER: &str = "Making it smaller…";
/// What the card says when another room was opened under it.
pub const ROOM_CHANGED: &str = "Another room is open now, so the files were not sent.";

/// The most rows of files the card shows without scrolling, as a height.
const LIST_HEIGHT: f32 = 240.0;

/// Something about files to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendFilesMsg {
    /// Close the card.
    Cancel,
    /// The caption changed.
    Caption(String),
    /// The file chooser answered.
    Chosen(Found),
    /// A file was dropped on the window.
    Dropped(PathBuf),
    /// The clipboard was looked through for files.
    Found(Found),
    /// Files were looked at: each one that can be sent, or why it cannot.
    LookedAt(Vec<Result<FoundFile, String>>),
    /// The next file was read, or could not be.
    Read(Result<ChosenFile, String>),
    /// Leave the file at this place out.
    Remove(usize),
    /// Send them.
    Send,
    /// So much of a hundred is done of making the file read smaller.
    Shrinking(u8),
    /// The file read is a picture or a video, now as small as it gets.
    Shrunk(ChosenFile),
    /// Make large pictures and videos smaller, or send them as they are.
    Smaller(bool),
    /// The next file was sent, or not.
    Sent {
        /// The message it answered, so that reply ends only when it was sent.
        reply: Option<(DraftId, EventId)>,
        result: Result<(), String>,
    },
}

/// The window files are given to. Each has a card of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum At {
    /// The main window, for the open room or its open thread.
    Main,
    /// The window of a thread, for that thread.
    Thread,
}

impl At {
    /// `message` about this window's files.
    #[must_use]
    pub const fn files(self, message: SendFilesMsg) -> Message {
        match self {
            Self::Main => Message::SendFiles(message),
            Self::Thread => Message::ThreadWindow(ThreadWindowMsg::SendFiles(message)),
        }
    }

    /// `message` about this window's field.
    #[must_use]
    pub const fn composer(self, message: ComposerMsg) -> Message {
        match self {
            Self::Main => Message::Composer(message),
            Self::Thread => Message::ThreadWindow(ThreadWindowMsg::Composer(message)),
        }
    }
}

/// Where the files go: the room, and the thread open in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub room: RoomId,
    pub thread: Option<EventId>,
}

/// The files waiting to be sent.
#[derive(Debug, Default)]
pub struct SendFilesArea {
    place: Option<Place>,
    files: Vec<FoundFile>,
    caption: String,
    /// Why some files are not here, or were not sent.
    problems: Vec<String>,
    sending: bool,
    /// How far making the first file smaller is, and what ends that when the card closes.
    shrinking: Option<(u8, Handle)>,
    /// Large pictures and videos are made smaller. Kept for the next files.
    smaller: bool,
}

/// The file dropped on a window, and which window that is.
// listen_with hands the event by value.
#[allow(clippy::needless_pass_by_value)]
#[must_use]
pub fn dropped(
    event: iced::Event,
    _: iced::event::Status,
    window: window::Id,
) -> Option<(window::Id, PathBuf)> {
    match event {
        iced::Event::Window(window::Event::FileDropped(path)) => {
            Some((window, path))
        }
        _ => None,
    }
}

impl SendFilesArea {
    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.place.is_some()
    }

    /// Add files to the card, opening it for `place` when it is closed. Nothing is added while
    /// the ones there are on their way.
    pub fn add(&mut self, place: Place, found: Vec<Result<FoundFile, String>>) {
        if self.sending || found.is_empty() {
            return;
        }
        self.place.get_or_insert(place);
        for file in found {
            match file {
                Ok(file) => self.files.push(file),
                Err(why) => self.problems.push(why),
            }
        }
    }

    pub fn close(&mut self) {
        *self = Self {
            smaller: self.smaller,
            ..Self::default()
        };
    }

    pub const fn make_smaller(&mut self, smaller: bool) {
        self.smaller = smaller;
    }

    /// The first file is being made smaller by the task `ends` ends.
    pub fn shrinking(&mut self, ends: Handle) {
        self.shrinking = Some((0, ends.abort_on_drop()));
    }

    /// `done` of a hundred is done of that.
    pub const fn shrunk_so_far(&mut self, done: u8) {
        if let Some((so_far, _)) = &mut self.shrinking {
            *so_far = done;
        }
    }

    /// That is over.
    pub fn shrunk(&mut self) {
        self.shrinking = None;
    }

    /// What is being done to the first file.
    fn doing(&self) -> String {
        self.shrinking.as_ref().map_or_else(
            || "Sending…".to_owned(),
            |(done, _)| format!("{MAKING_SMALLER} {done}%"),
        )
    }

    /// Whether `file` is to be made smaller before it goes.
    #[must_use]
    pub fn shrinks(&self, file: &ChosenFile) -> bool {
        let bytes = u64::try_from(file.bytes.len()).unwrap_or(u64::MAX);
        self.smaller && may_shrink(&file.filename, bytes)
    }

    pub fn write_caption(&mut self, caption: String) {
        self.caption = caption;
    }

    /// Leave the file at `at` out; the card closes with the last one.
    pub fn remove(&mut self, at: usize) {
        if self.sending || at >= self.files.len() {
            return;
        }
        self.files.remove(at);
        if self.files.is_empty() {
            self.close();
        }
    }

    /// Start sending, unless that is under way. Returns the first file to read.
    pub fn start(&mut self) -> Option<PathBuf> {
        if self.sending {
            return None;
        }
        self.problems.clear();
        let first = self.files.first()?.path.clone();
        self.sending = true;
        Some(first)
    }

    /// Where the file just read goes, and the caption to send with it. `None` when nothing is
    /// being sent any more.
    #[must_use]
    pub fn next_goes(&self) -> Option<(Place, Option<String>)> {
        let place = self.place.clone().filter(|_| self.sending)?;
        let caption = Some(self.caption.clone()).filter(|caption| !caption.trim().is_empty());
        Some((place, caption))
    }

    /// The first file was sent. Returns the next to read; the card closes after the last.
    pub fn sent(&mut self) -> Option<PathBuf> {
        if !self.sending {
            return None;
        }
        // It went with the file just sent.
        self.caption.clear();
        self.files.remove(0);
        let next = self.files.first().map(|file| file.path.clone());
        if next.is_none() {
            self.close();
        }
        next
    }

    /// The first file was not sent. It stays, with the ones after it, to try again.
    pub fn failed(&mut self, why: String) {
        if self.sending {
            self.sending = false;
            self.problems.push(why);
        }
    }

    /// The card; `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        self.place.as_ref()?;
        let title = match self.files.len() {
            0 => "These files can't be sent".to_owned(),
            1 => "Send this file?".to_owned(),
            files => format!("Send these {files} files?"),
        };
        let mut lines = Column::<Element<'_, Message>>::new()
            .push(text(title).size(look::size::TITLE).boxed())
            .spacing(12);
        if !self.files.is_empty() {
            let files = self.files.iter().enumerate();
            let files = Column::with_children(files.map(|(at, file)| self.file(at, file)));
            let list = scrollable(files.spacing(4)).width(Fill);
            lines = lines.push(container(list).height(Fit.max(LIST_HEIGHT)).boxed());
        }
        for why in &self.problems {
            lines = lines.push(text(why.as_str()).size(look::size::SMALL).boxed());
        }
        let cancel = focusable_button(
            text(CANCEL_FILES),
            Message::SendFiles(SendFilesMsg::Cancel),
        )
        .style(look::secondary);
        if self.sending {
            lines = lines.push(text(self.doing()).boxed()).push(cancel.boxed());
        } else if self.files.is_empty() {
            lines = lines.push(cancel.boxed());
        } else {
            let shrinks = |file: &FoundFile| may_shrink(&file.filename, file.bytes);
            if self.files.iter().any(shrinks) {
                lines = lines.push(focusable_checkbox(MAKE_SMALLER, self.smaller, |on| {
                    Message::SendFiles(SendFilesMsg::Smaller(on))
                }));
            }
            let send = Message::SendFiles(SendFilesMsg::Send);
            lines = lines
                .push(
                    text_input(CAPTION, &self.caption)
                        .on_input(|typed| Message::SendFiles(SendFilesMsg::Caption(typed)))
                        .on_submit(send.clone())
                        .style(look::field)
                        .boxed(),
                )
                .push(
                    row![
                        focusable_button(text(SEND_FILES), send).style(look::primary),
                        cancel,
                    ]
                    .spacing(8)
                    .boxed(),
                );
        }
        Some(container(lines).padding(16).width(420).boxed())
    }

    fn file<'a>(&self, at: usize, file: &'a FoundFile) -> Element<'a, Message> {
        let size = text(format_size(file.bytes))
            .size(look::size::SMALL)
            .style(look::quiet_text);
        let name = text(file.filename.as_str()).width(Fill);
        let mut line = row![name, size].spacing(8).align_y(Alignment::Center);
        if !self.sending {
            line = line.push(
                focusable_button(
                    text(LEAVE_OUT).size(look::size::SMALL),
                    Message::SendFiles(SendFilesMsg::Remove(at)),
                )
                .style(look::ghost)
                .boxed(),
            );
        }
        line.boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_far_making_a_file_smaller_is_and_closing_ends_that() {
        let mut area = SendFilesArea::default();
        area.shrunk_so_far(9);
        assert_eq!(area.doing(), "Sending…");
        let (_task, ends) = iced::Task::<()>::none().abortable();
        area.shrinking(ends.clone());
        area.shrunk_so_far(42);
        assert_eq!(area.doing(), "Making it smaller… 42%");
        area.shrunk();
        assert_eq!(area.doing(), "Sending…");
        let (_task, ends) = iced::Task::<()>::none().abortable();
        area.shrinking(ends.clone());
        area.close();
        assert!(ends.is_aborted());
    }

    fn found(name: &str) -> FoundFile {
        FoundFile {
            path: PathBuf::from(name),
            filename: name.to_owned(),
            bytes: 1,
        }
    }

    fn holding(names: &[&str]) -> SendFilesArea {
        let mut area = SendFilesArea::default();
        let place = Place {
            room: RoomId::new("!room:example.org"),
            thread: None,
        };
        area.add(place, names.iter().map(|name| Ok(found(name))).collect());
        area
    }

    #[test]
    fn files_go_in_order_and_the_caption_only_with_the_first() {
        let mut area = holding(&["a", "b"]);
        area.write_caption("both".to_owned());
        let caption = |area: &SendFilesArea| area.next_goes().and_then(|(_, caption)| caption);
        assert_eq!(area.start(), Some(PathBuf::from("a")));
        assert_eq!(area.start(), None, "they are sent twice");
        assert_eq!(caption(&area).as_deref(), Some("both"));
        assert_eq!(area.sent(), Some(PathBuf::from("b")));
        assert_eq!(caption(&area), None);
        assert_eq!(area.sent(), None);
        assert!(!area.is_open());
    }

    #[test]
    fn a_file_that_fails_stays_with_those_after_it() {
        let mut area = holding(&["a", "b", "c"]);
        let _ = area.start();
        let _ = area.sent();
        area.failed("no".to_owned());
        assert_eq!(area.start(), Some(PathBuf::from("b")));
    }

    #[test]
    fn a_card_closed_while_sending_sends_no_more() {
        let mut area = holding(&["a", "b"]);
        let _ = area.start();
        area.close();
        assert!(area.next_goes().is_none());
        assert_eq!(area.sent(), None);
    }

    #[test]
    fn leaving_out_the_last_file_closes_the_card() {
        let mut area = holding(&["a", "b"]);
        area.remove(0);
        assert!(area.is_open());
        area.remove(5);
        area.remove(0);
        assert!(!area.is_open());
    }
}
