//! A thread in a window of its own, to read and answer while the main window shows another
//! room.
//!
//! The core keeps the thread ([`ThreadWindowApi`](photon_api::thread_window::ThreadWindowApi)),
//! and the window is there for as long as it does. It draws the messages as the main window
//! draws a thread, and has a field of its own for the thread's draft.

use iced::Element;
use iced::Fill;
use iced::Size;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::text;
use iced::window;
use photon_api::frontend::TimelineView;
use photon_api::timeline::ThreadVm;
use photon_api::timeline::TimelineVm;
use std::fmt;

use crate::composer::ComposerArea;
use crate::composer::ComposerMsg;
use crate::composer_hint::IN_THREAD;
use crate::emoji_picker::EmojiPickerArea;
use crate::emoji_picker::EmojiPickerMsg;
use crate::emoji_suggestions::EmojiSuggester;
use crate::emoji_suggestions::EmojiSuggestionMsg;
use crate::encryption::Words;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::mentions::MentionMsg;
use crate::mentions::MentionPicker;
use crate::send_files::SendFilesArea;
use crate::send_files::SendFilesMsg;
use crate::shell::Message;
use crate::suggestions::SuggestionKey;
use crate::timeline::TimelineArea;
use crate::timeline::TimelineMsg;

/// Moves the open thread to a window of its own.
pub const OPEN: &str = "Open in its own window";
/// The id iced knows the window's field by.
pub const FIELD_ID: &str = "thread_window.field";
/// Why a command was not done.
pub const NO_COMMANDS: &str = "Commands work in the main window only.";

const SIZE: Size = Size::new(480.0, 640.0);
/// The sky that shows around the island.
const GAP: f32 = 8.0;
const LEAST: Size = Size::new(320.0, 240.0);

/// What the window reacts to.
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadWindowMsg {
    /// Move the open thread to the window.
    Open,
    /// The window is there, so its field can take the focus.
    Opened,
    /// Something in the window's field.
    Composer(ComposerMsg),
    /// Something in the list of emoji over the field.
    Emoji(EmojiSuggestionMsg),
    /// Something that opens in the main window, which comes to the front for it.
    InMain(Box<Message>),
    /// Something in the list of names over the field.
    Mention(MentionMsg),
    /// Something about files to send to the thread.
    SendFiles(SendFilesMsg),
    /// Something on the card that picks an emoji to react with.
    Reaction(EmojiPickerMsg),
    /// A key the field hands to the list that is open.
    Suggestion(SuggestionKey),
    /// Something on one of the window's messages.
    Timeline(TimelineMsg),
}

/// How the window opens.
#[must_use]
pub fn settings() -> window::Settings {
    window::Settings {
        size: SIZE,
        min_size: Some(LEAST),
        // The shell answers the close request: only this window goes.
        exit_on_close_request: false,
        ..window::Settings::default()
    }
}

/// The button over the open thread that moves it to the window. A page in a browser has one
/// window.
#[must_use]
pub fn opener<'a>() -> Option<Element<'a, Message>> {
    (!cfg!(target_arch = "wasm32")).then(|| {
        focusable_button(
            text(OPEN).size(look::size::SMALL),
            Message::ThreadWindow(ThreadWindowMsg::Open),
        )
        .style(look::ghost)
        .boxed()
    })
}

/// The window, and what it shows.
#[derive(Default)]
pub struct ThreadWindowArea {
    id: Option<window::Id>,
    room: String,
    /// Holds the kept thread as its open one, and no messages of the room.
    pub timeline: TimelineArea,
    pub composer: ComposerArea,
    /// The list a typed `:name` opens over the field.
    pub emoji: EmojiSuggester,
    /// The files about to go to the thread.
    pub files: SendFilesArea,
    /// The list a typed `@name` opens over the field.
    pub mentions: MentionPicker,
    /// The card that picks an emoji to react to a message with.
    pub reactions: EmojiPickerArea,
}

impl fmt::Debug for ThreadWindowArea {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThreadWindowArea")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl ThreadWindowArea {
    /// The window, while it is open.
    #[must_use]
    pub const fn id(&self) -> Option<window::Id> {
        self.id
    }

    pub const fn opened(&mut self, id: window::Id) {
        self.id = Some(id);
    }

    /// The window is gone or going: its id, if it was open.
    pub const fn closed(&mut self) -> Option<window::Id> {
        self.id.take()
    }

    /// Show `thread`, of the room named `room`.
    pub fn show(&mut self, thread: &ThreadVm, room: String) {
        self.room = room;
        if self.timeline.room() != thread.room.as_ref() {
            self.timeline.show_timeline(&TimelineVm {
                room: thread.room.clone(),
                ..TimelineVm::default()
            });
        }
        self.timeline.show_thread(thread);
        if thread.root.is_none() {
            self.composer.close();
            self.files.close();
            self.reactions.close();
            self.mentions.bind(None);
        }
    }

    /// A list is open over the field, which hands it the keys that move through it.
    #[must_use]
    pub fn suggesting(&self) -> bool {
        self.emoji.is_open(self.composer.draft()) || self.mentions.is_open()
    }

    /// The list that is open over the field.
    fn list(&self) -> Option<Element<'_, Message>> {
        let emoji = self.emoji.view(self.composer.draft()).map(|list| {
            list.map(|message| Message::ThreadWindow(ThreadWindowMsg::Emoji(message)))
                .boxed()
        });
        emoji.or_else(|| {
            let list = self.mentions.view()?;
            Some(
                list.map(|message| Message::ThreadWindow(ThreadWindowMsg::Mention(message)))
                    .boxed(),
            )
        })
    }

    #[must_use]
    pub fn title(&self) -> String {
        if self.room.is_empty() {
            return "Thread \u{b7} Photon".to_owned();
        }
        format!("Thread in {} \u{b7} Photon", self.room)
    }

    /// The card that is open over the field.
    fn card(&self) -> Option<Element<'_, Message>> {
        self.timeline
            .delete_card()
            .or_else(|| self.reactions.card())
            .or_else(|| self.files.card())
    }

    /// The window: the thread over its field. `main` is the main window's timeline, which
    /// knows what plays.
    #[must_use]
    pub fn view<'a>(
        &'a self,
        main: &'a TimelineArea,
        pictures: &'a Pictures,
        say: Words,
    ) -> Element<'a, Message> {
        let hint = IN_THREAD.to_owned();
        // The card takes the field's place, so the thread stays in sight and keeps its scroll.
        let field = self.card().map_or_else(
            || self.composer.bare_view(FIELD_ID, self.suggesting(), hint),
            |card| {
                let card = container(card).style(look::raised);
                container(card).center_x(Fill).boxed()
            },
        );
        let content = column![
            // One column whether a list is open or not, or the field would lose the caret.
            column![container(self.timeline.alone(main, pictures, say)).height(Fill)]
                .extend(self.list())
                .spacing(8)
                .height(Fill),
            field
        ]
        .spacing(8)
        .padding(12)
        .boxed();
        let island = container(content.map(own)).style(look::island);
        container(island).padding(GAP).boxed()
    }
}

/// What the main window's field and messages say, as this window's.
fn own(message: Message) -> Message {
    match message {
        Message::Composer(message) => Message::ThreadWindow(ThreadWindowMsg::Composer(message)),
        Message::EmojiPicker(message) => {
            Message::ThreadWindow(ThreadWindowMsg::Reaction(message))
        }
        Message::Timeline(message) => Message::ThreadWindow(ThreadWindowMsg::Timeline(message)),
        Message::SendFiles(message) => Message::ThreadWindow(ThreadWindowMsg::SendFiles(message)),
        Message::Suggestion(key) => Message::ThreadWindow(ThreadWindowMsg::Suggestion(key)),
        // The corrections open over the main window's field.
        Message::Spelling(_) => Message::Done,
        Message::Edits(_)
        | Message::Forward(_)
        | Message::Remind(_)
        | Message::Report(_)
        | Message::Source(_) => {
            Message::ThreadWindow(ThreadWindowMsg::InMain(Box::new(message)))
        }
        other => other,
    }
}
