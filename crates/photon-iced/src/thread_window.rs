//! A thread, or a whole room, in a window of its own, to read and answer while the main window
//! shows another room.
//!
//! The core keeps the thread ([`ThreadWindowApi`](photon_api::thread_window::ThreadWindowApi))
//! and the room ([`RoomWindowApi`](photon_api::room_window::RoomWindowApi)), and each window is
//! there for as long as it does. It draws the messages as the main window does, and has a field
//! of its own for the draft.

use iced::Element;
use iced::Fill;
use iced::Size;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::text;
use iced::window;
use photon_api::DraftId;
use photon_api::EventId;
use photon_api::frontend::TimelineView;
use photon_api::rooms::RoomRow;
use photon_api::timeline::ThreadVm;
use photon_api::timeline::TimelineVm;
use photon_text::tr;
use std::fmt;

use crate::composer::ComposerArea;
use crate::composer::ComposerMsg;
use crate::composer_hint::IN_THREAD;
use crate::composer_hint::hint;
use crate::emoji_picker::EmojiPickerArea;
use crate::emoji_picker::EmojiPickerMsg;
use crate::emoji_suggestions::EmojiSuggester;
use crate::emoji_suggestions::EmojiSuggestionMsg;
use crate::emoticon::Source;
use crate::encryption::Words;
use crate::focusable_button::focusable_button;
use crate::jump::JumpMsg;
use crate::look;
use crate::own_windows;
use crate::media::Pictures;
use crate::mentions::MentionMsg;
use crate::mentions::MentionPicker;
use crate::send_files::SendFilesArea;
use crate::send_files::SendFilesMsg;
use crate::shell::Message;
use crate::suggestions::SuggestionKey;
use crate::timeline::TimelineArea;
use crate::timeline::TimelineMsg;
use crate::window_icon;

/// Moves the open thread or room to a window of its own.
pub const OPEN: &str = "Open in its own window";
/// The id iced knows the field of the thread's window by.
pub const FIELD_ID: &str = "thread_window.field";
/// The id iced knows the field of the room's window by.
pub const ROOM_FIELD_ID: &str = "room_window.field";
/// Why a command was not done.
pub const NO_COMMANDS: &str = "Commands work in the main window only.";

/// The windows that show one thread or one room, one of each at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OwnWindow {
    Room,
    Thread,
}

impl OwnWindow {
    /// `message` of this window.
    #[must_use]
    pub const fn message(self, message: ThreadWindowMsg) -> Message {
        match self {
            Self::Room => Message::RoomWindow(message),
            Self::Thread => Message::ThreadWindow(message),
        }
    }

    /// The id iced knows this window's field by.
    #[must_use]
    pub const fn field_id(self) -> &'static str {
        match self {
            Self::Room => ROOM_FIELD_ID,
            Self::Thread => FIELD_ID,
        }
    }
}

const SIZE: Size = Size::new(480.0, 640.0);
/// The sky that shows around the island.
const GAP: f32 = 8.0;
const LEAST: Size = Size::new(320.0, 240.0);

/// What the window reacts to.
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadWindowMsg {
    /// Go to the message a reply quotes, in the main window, which comes to the front for it.
    GoTo(EventId),
    /// Move the open thread or room to the window.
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
        ..window_icon::settings()
    }
}

/// The button over the open thread or room that moves it to a window, where there can be one.
#[must_use]
pub fn opener<'a>(which: OwnWindow) -> Option<Element<'a, Message>> {
    own_windows::POSSIBLE.then(|| {
        focusable_button(
            text(tr(OPEN)).size(look::size::SMALL),
            which.message(ThreadWindowMsg::Open),
        )
        .style(look::ghost)
        .boxed()
    })
}

/// One of the windows, and what it shows.
pub struct ThreadWindowArea {
    which: OwnWindow,
    id: Option<window::Id>,
    /// The window has the keyboard, so what it shows is being read.
    pub focused: bool,
    room: String,
    /// What the empty field says.
    hint: String,
    /// Holds the kept room, or the kept thread as its open one and no messages of the room.
    pub timeline: TimelineArea,
    pub composer: ComposerArea,
    /// The list a typed `:name` opens over the field.
    pub emoji: EmojiSuggester,
    /// The files about to go to the thread or the room.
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
    #[must_use]
    pub fn new(which: OwnWindow) -> Self {
        Self {
            which,
            id: None,
            focused: false,
            room: String::new(),
            hint: tr(IN_THREAD).to_owned(),
            timeline: TimelineArea::default(),
            composer: ComposerArea::default(),
            emoji: EmojiSuggester::default(),
            files: SendFilesArea::default(),
            mentions: MentionPicker::default(),
            reactions: EmojiPickerArea::default(),
        }
    }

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
        self.focused = false;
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
            self.close_field();
        }
    }

    /// Show the messages `shown`, of the room `room`.
    pub fn show_room(&mut self, shown: &TimelineVm, room: Option<&RoomRow>) {
        self.room = room.map_or_default(|room| room.name.to_string());
        let draft = shown.room.clone().map(DraftId::Composer);
        self.hint = hint(draft.as_ref(), room);
        self.timeline.show_timeline(shown);
        if shown.room.is_none() {
            self.close_field();
        }
    }

    /// Nothing is there to write to any more.
    fn close_field(&mut self) {
        self.composer.close();
        self.files.close();
        self.reactions.close();
        self.mentions.bind(None);
    }

    /// A list is open over the field, which hands it the keys that move through it.
    #[must_use]
    pub fn suggesting(&self) -> bool {
        self.emoji.is_open(self.composer.draft()) || self.mentions.is_open()
    }

    /// The list that is open over the field.
    fn list(&self, source: Source<'_>) -> Option<Element<'_, Message>> {
        let which = self.which;
        let emoji = self.emoji.view(self.composer.draft(), source).map(|list| {
            list.map(move |message| which.message(ThreadWindowMsg::Emoji(message)))
                .boxed()
        });
        emoji.or_else(|| {
            let list = self.mentions.view()?;
            Some(
                list.map(move |message| which.message(ThreadWindowMsg::Mention(message)))
                    .boxed(),
            )
        })
    }

    #[must_use]
    pub fn title(&self) -> String {
        match (self.which, self.room.as_str()) {
            (OwnWindow::Room, "") => "Photon".to_owned(),
            (OwnWindow::Room, room) => format!("{room} \u{b7} Photon"),
            (OwnWindow::Thread, "") => tr!("Thread · Photon").to_owned(),
            (OwnWindow::Thread, room) => tr!("Thread in {room} \u{b7} Photon", room = room),
        }
    }

    /// The card that is open over the field.
    fn card(&self, source: Source<'_>) -> Option<Element<'_, Message>> {
        self.timeline
            .delete_card()
            .or_else(|| self.reactions.card(source))
            .or_else(|| self.files.card())
    }

    /// The window: the messages over its field. `main` is the main window's timeline, which
    /// knows what plays.
    #[must_use]
    pub fn view<'a>(
        &'a self,
        main: &'a TimelineArea,
        pictures: &'a Pictures,
        say: Words,
    ) -> Element<'a, Message> {
        let which = self.which;
        let messages = match which {
            OwnWindow::Room => self.timeline.room_alone(main.look(pictures, say).awake(self.focused)),
            OwnWindow::Thread => self.timeline.alone(main.look(pictures, say).awake(self.focused)),
        };
        // The card takes the field's place, so the messages stay in sight and keeps its scroll.
        let source = Source {
            pictures,
            clock: main.emoji_clock.awake(self.focused),
        };
        let field = self.card(source).map_or_else(
            || self.composer.bare_view(which.field_id(), self.suggesting(), self.hint.clone()),
            |card| {
                let card = container(card).style(look::raised);
                container(card).center_x(Fill).boxed()
            },
        );
        let content = column![
            // One column whether a list is open or not, or the field would lose the caret.
            column![container(messages).height(Fill)]
                .extend(self.list(source))
                .spacing(8)
                .height(Fill),
            field
        ]
        .spacing(8)
        .padding(12)
        .boxed();
        let island = container(content.map(move |message| own(which, message))).style(look::island);
        container(island).padding(GAP).boxed()
    }
}

/// What the main window's field and messages say, as this window's.
fn own(which: OwnWindow, message: Message) -> Message {
    which.message(match message {
        Message::Composer(message) => ThreadWindowMsg::Composer(message),
        Message::EmojiPicker(message) => ThreadWindowMsg::Reaction(message),
        Message::Jump(JumpMsg::ShowMessage(event)) => ThreadWindowMsg::GoTo(event),
        Message::Timeline(message) => ThreadWindowMsg::Timeline(message),
        Message::SendFiles(message) => ThreadWindowMsg::SendFiles(message),
        Message::Suggestion(key) => ThreadWindowMsg::Suggestion(key),
        // The corrections open over the main window's field.
        Message::Spelling(_) => return Message::Done,
        Message::Edits(_)
        | Message::Forward(_)
        | Message::Remind(_)
        | Message::Report(_)
        | Message::Source(_) => ThreadWindowMsg::InMain(Box::new(message)),
        other => return other,
    })
}
