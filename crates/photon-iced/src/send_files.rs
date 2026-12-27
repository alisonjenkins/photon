//! The card with the files about to be sent: chosen, dropped on the window, or copied in a file
//! manager and pasted.
//!
//! It lists each file with its size and ways to rename it, send it earlier or leave it out, and
//! takes a caption, which goes with the first. Send reads and sends them one after another, in the order shown, so only one
//! is in memory at a time. Large pictures and videos can be made smaller on the way. When one
//! cannot be sent, it and the ones after it stay on the card.

use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;

use iced::Alignment;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Space;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use iced::window;
use photon_api::DraftId;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::direct_files::SEE_EACH_OTHER;
use photon_api::media::format_size;
use photon_api::smaller::may_shrink;
use photon_api::smaller::may_shrink_video;
use photon_native::files::ChosenFile;
use photon_native::files::FoundFile;
use photon_native::files::MAX_ATTACH_BYTES;
use photon_text::tr;
use photon_text::trn;

use crate::attach::Found;
use crate::call_bar::tip;
use crate::composer::ComposerMsg;
use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::focusable_controls::focusable_checkbox;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;
use crate::thread_window::OwnWindow;
use crate::thread_window::ThreadWindowMsg;

/// The hint in the caption field.
pub const CAPTION: &str = "Add a caption";
/// The button that sends the files.
pub const SEND_FILES: &str = "Send";
/// The button that closes the card and sends nothing.
pub const CANCEL_FILES: &str = "Cancel";
/// The button that leaves one file out.
pub const LEAVE_OUT: &str = "Remove";
/// What the field with a file's name is called.
pub const FILE_NAME: &str = "File name";
/// The button that puts a file before the one above it.
pub const SEND_EARLIER: &str = "Send earlier";
/// The button that adds more files to the card.
pub const ADD_FILES: &str = "Add files";
/// Offers a file that is too large for the chat to the person it is with.
pub const HAND_OVER: &str = "Send from my computer to theirs";
/// The choice to send large pictures and videos with fewer pixels.
pub const MAKE_SMALLER: &str = "Make large pictures and videos smaller";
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
    /// Offer the large file at this place straight to the person the chat is with.
    HandOver(usize),
    /// A file was dropped on the window.
    Dropped(PathBuf),
    /// Put the file at this place before the one above it.
    Earlier(usize),
    /// The clipboard was looked through for files.
    Found(Found),
    /// Files were looked at: each one that can be sent, or why it cannot.
    LookedAt(Vec<Result<FoundFile, String>>),
    /// The next file was read, or could not be.
    Read(Result<ChosenFile, String>),
    /// Leave the file at this place out.
    Remove(usize),
    /// The name of the file at this place was changed.
    Rename(usize, String),
    /// Send them.
    Send,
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
    /// The window of a thread or of a room, for that.
    Window(OwnWindow),
}

impl At {
    /// `message` about this window's files.
    #[must_use]
    pub const fn files(self, message: SendFilesMsg) -> Message {
        match self {
            Self::Main => Message::SendFiles(message),
            Self::Window(which) => which.message(ThreadWindowMsg::SendFiles(message)),
        }
    }

    /// `message` about this window's field.
    #[must_use]
    pub const fn composer(self, message: ComposerMsg) -> Message {
        match self {
            Self::Main => Message::Composer(message),
            Self::Window(which) => which.message(ThreadWindowMsg::Composer(message)),
        }
    }
}

/// Where the files go: the room, and the thread open in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub room: RoomId,
    pub thread: Option<EventId>,
}

/// What a file is that can be made smaller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shrinks {
    Picture,
    Video,
}

/// The files waiting to be sent.
#[derive(Debug, Default)]
pub struct SendFilesArea {
    place: Option<Place>,
    files: Vec<FoundFile>,
    /// Files too large for the chat, which can go straight to the person it is with.
    large: Vec<FoundFile>,
    caption: String,
    /// Why some files are not here, or were not sent.
    problems: Vec<String>,
    sending: bool,
    /// Large pictures and videos are made smaller. Kept for the next files.
    smaller: bool,
    /// Videos can be made smaller here.
    pub shrinks_videos: bool,
    /// How much is done, in percent, of the video that is made smaller for this card.
    pub shrinking: Option<u8>,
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
                Ok(file) if file.bytes > MAX_ATTACH_BYTES => self.large.push(file),
                Ok(file) => self.files.push(file),
                Err(why) => self.problems.push(why),
            }
        }
    }

    pub fn close(&mut self) {
        *self = Self {
            smaller: self.smaller,
            shrinks_videos: self.shrinks_videos,
            ..Self::default()
        };
    }

    pub const fn make_smaller(&mut self, smaller: bool) {
        self.smaller = smaller;
    }

    /// How `file` is to be made smaller before it goes; `None` to send it as it is.
    #[must_use]
    pub fn shrinks(&self, file: &ChosenFile) -> Option<Shrinks> {
        let bytes = u64::try_from(file.bytes.len()).unwrap_or(u64::MAX);
        self.may_shrink(&file.filename, bytes).filter(|_| self.smaller)
    }

    fn may_shrink(&self, filename: &str, bytes: u64) -> Option<Shrinks> {
        if may_shrink(filename, bytes) {
            return Some(Shrinks::Picture);
        }
        (self.shrinks_videos && may_shrink_video(filename, bytes)).then_some(Shrinks::Video)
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
        if self.files.is_empty() && self.large.is_empty() {
            self.close();
        }
    }

    /// Put the file at `at` before the one above it.
    pub fn send_earlier(&mut self, at: usize) {
        let Some(above) = at.checked_sub(1) else {
            return;
        };
        if !self.sending && at < self.files.len() {
            self.files.swap(above, at);
        }
    }

    /// Call the file at `at` `name`.
    pub fn rename(&mut self, at: usize, name: String) {
        if let Some(file) = self.files.get_mut(at).filter(|_| !self.sending) {
            file.filename = name;
        }
    }

    /// `read`, the first file as it is on this computer, under the name the user gave it.
    #[must_use]
    pub fn named(&self, read: ChosenFile) -> ChosenFile {
        let given = self.files.first().map(|file| file.filename.as_str());
        ChosenFile {
            filename: given.map_or_else(
                || read.filename.clone(),
                |given| name_to_send(given, &read.filename),
            ),
            ..read
        }
    }

    /// Take the large file at `at` off the card, to hand it over where the card's files go.
    pub fn hand_over(&mut self, at: usize) -> Option<(Place, FoundFile)> {
        let place = self.place.clone()?;
        let file = (at < self.large.len()).then(|| self.large.remove(at))?;
        if self.files.is_empty() && self.large.is_empty() {
            self.close();
        }
        Some((place, file))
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
            self.sending = false;
            if self.large.is_empty() {
                self.close();
            }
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
            0 if !self.large.is_empty() => tr!("Too large for the chat").to_owned(),
            0 => tr!("These files can't be sent").to_owned(),
            files => trn!(files, "Send this file?", "Send these {n} files?"),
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
        if !self.large.is_empty() {
            for (at, file) in self.large.iter().enumerate() {
                lines = lines.push(large_file(at, file));
            }
            let line = format!(
                "{} {}",
                tr!("They have to be online and accept it."),
                tr(SEE_EACH_OTHER)
            );
            let line = text(line).size(look::size::SMALL).style(look::quiet_text);
            lines = lines.push(line.boxed());
        }
        for why in &self.problems {
            lines = lines.push(text(why.as_str()).size(look::size::SMALL).boxed());
        }
        let cancel = focusable_button(
            text(tr(CANCEL_FILES)),
            Message::SendFiles(SendFilesMsg::Cancel),
        )
        .style(look::secondary);
        if self.sending {
            let doing = self.shrinking.map_or_else(
                || tr!("Sending…").to_owned(),
                |done| tr!("Making the video smaller: {done} %", done = done),
            );
            lines = lines.push(text(doing).boxed()).push(cancel.boxed());
        } else if self.files.is_empty() {
            lines = lines.push(cancel.boxed());
        } else {
            let shrinks = |file: &FoundFile| self.may_shrink(&file.filename, file.bytes).is_some();
            if self.files.iter().any(shrinks) {
                lines = lines.push(focusable_checkbox(tr(MAKE_SMALLER), self.smaller, |on| {
                    Message::SendFiles(SendFilesMsg::Smaller(on))
                }));
            }
            let send = Message::SendFiles(SendFilesMsg::Send);
            lines = lines
                .push(
                    text_input(tr(CAPTION), &self.caption)
                        .on_input(|typed| Message::SendFiles(SendFilesMsg::Caption(typed)))
                        .on_submit(send.clone())
                        .style(look::field)
                        .boxed(),
                )
                .push(
                    row![
                        focusable_button(text(tr(SEND_FILES)), send).style(look::primary),
                        focusable_button(text(tr(ADD_FILES)), Message::Composer(ComposerMsg::Attach))
                            .style(look::secondary),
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
        if self.sending {
            let name = text(file.filename.as_str()).width(Fill);
            return row![name, size]
                .spacing(8)
                .align_y(Alignment::Center)
                .boxed();
        }
        let name = text_input(tr(FILE_NAME), &file.filename)
            .on_input(move |name| Message::SendFiles(SendFilesMsg::Rename(at, name)))
            .on_submit(Message::SendFiles(SendFilesMsg::Send))
            .style(look::field);
        let mut line = row![name, size].spacing(8).align_y(Alignment::Center);
        if at > 0 {
            let up = icons::tinted(Icon::ChevronUp, 16.0, look::quiet);
            let earlier = Message::SendFiles(SendFilesMsg::Earlier(at));
            let up = focusable_button(up, earlier)
                .named(tr(SEND_EARLIER))
                .padding([4, 8])
                .style(look::ghost);
            line = line.push(tip(up.boxed(), tr(SEND_EARLIER)));
        } else if self.files.len() > 1 {
            // As wide as the button of the others, so that the names line up.
            line = line.push(Space::new().width(32).boxed());
        }
        let leave_out = focusable_button(
            text(tr(LEAVE_OUT)).size(look::size::SMALL),
            Message::SendFiles(SendFilesMsg::Remove(at)),
        )
        .style(look::ghost);
        line.push(leave_out.boxed()).boxed()
    }
}

/// The name a file is sent under, when the user calls it `given` and it is called `was` on this
/// computer. It keeps its ending, which tells others what it is.
fn name_to_send(given: &str, was: &str) -> String {
    let given: String = given
        .chars()
        .filter(|letter| !letter.is_control() && !matches!(letter, '/' | '\\'))
        .collect();
    let given = given.trim();
    if given.is_empty() {
        return was.to_owned();
    }
    let ending = |name| Path::new(name).extension().map(OsStr::to_ascii_lowercase);
    match Path::new(was).extension().and_then(OsStr::to_str) {
        Some(end) if ending(given) != ending(was) => format!("{given}.{end}"),
        _ => given.to_owned(),
    }
}

/// A file too large for the chat, and what offers it to the person the chat is with.
fn large_file(at: usize, file: &FoundFile) -> Element<'_, Message> {
    let size = text(format_size(file.bytes))
        .size(look::size::SMALL)
        .style(look::quiet_text);
    let name = text(file.filename.as_str()).width(Fill);
    let offer = Message::SendFiles(SendFilesMsg::HandOver(at));
    Column::<Element<'_, Message>>::new()
        .spacing(6)
        .push(row![name, size].spacing(8).align_y(Alignment::Center).boxed())
        .push(focusable_button(text(tr(HAND_OVER)), offer).style(look::primary).boxed())
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_file_sent_earlier_changes_places_with_the_one_above_it() {
        let mut area = holding(&["a", "b", "c"]);
        area.send_earlier(2);
        area.send_earlier(0);
        area.send_earlier(9);
        assert_eq!(area.start(), Some(PathBuf::from("a")));
        area.send_earlier(1);
        assert_eq!(area.sent(), Some(PathBuf::from("c")), "moved while sending");
        assert_eq!(area.sent(), Some(PathBuf::from("b")));
    }

    #[test]
    fn a_file_goes_under_the_name_it_was_given() {
        let mut area = holding(&["IMG_1.JPG", "b"]);
        area.rename(0, "Beach".to_owned());
        area.rename(7, "nothing".to_owned());
        let read = ChosenFile {
            filename: "IMG_1.JPG".to_owned(),
            bytes: vec![1],
        };
        let named = area.named(read);
        assert_eq!((named.filename.as_str(), named.bytes), ("Beach.JPG", vec![1]));
    }

    #[test]
    fn a_name_keeps_its_ending_and_has_no_folders() {
        assert_eq!(name_to_send("Beach.jpg", "IMG_1.JPG"), "Beach.jpg");
        assert_eq!(name_to_send("v1.2 notes", "notes.txt"), "v1.2 notes.txt");
        assert_eq!(name_to_send(" ../up\n ", "notes.txt"), "..up.txt");
        assert_eq!(name_to_send("  ", "notes.txt"), "notes.txt");
        assert_eq!(name_to_send("plain", "README"), "plain");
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
