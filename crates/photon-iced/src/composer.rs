//! The composer: the field under the timeline where a message is written and sent.
//!
//! The core owns the text, one draft per room and thread
//! ([`DraftsApi`](photon_api::drafts::DraftsApi)); the iced `text_editor` here is only the
//! editor that draws the text and takes the keys. Every change the user makes goes to the core
//! as the smallest [`DraftEdit`]s that turn the old text into the new, so a mention outside the
//! change keeps its place. A draft the core changed, or another draft the field was pointed
//! at, goes back into the editor with [`ComposerView::show_draft`].
//!
//! Enter sends, or adds a line if the user chose that; Ctrl+Enter sends; Shift+Enter starts a
//! new line; Tab and Shift+Tab leave the field. While a
//! suggestion list is open, Tab and Enter accept from it instead ([`crate::suggestions`]).
//!
//! Editing a sent message puts its text in the field, and the next send replaces it. Up in an
//! empty field edits this account's last message, as in Discord, Slack and Element; Escape,
//! or the pill's Cancel edit, drops the edit and empties the field. When the message is deleted
//! meanwhile, the edit ends and what the user wrote stays, for the next send to post.

use iced::Widget as _;
use std::collections::HashMap;
use std::fmt;
use std::iter;
use std::ops::Range;
use std::sync::Arc;

use iced::advanced::text::Position;
use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::container;
use iced::widget::text_editor::{self, Action, Binding, Content, Edit, KeyPress};
use iced::widget::{Column, Row, image, row, text};
use iced::{Element, Length, Padding, Vector};
use photon_api::capabilities::CanEdit;
use photon_api::drafts::{DraftAttachment, DraftEdit, DraftVm, MentionPick, ReplyVm};
use photon_api::frontend::ComposerView;
use photon_api::timeline::EditFailed;
use photon_api::{DraftId, EventId};
use photon_text::tr;

use crate::attach::Pasted;
use crate::edit_menu::Offers;
use crate::edit_menu::edit_menu;
use crate::field::marked;
use crate::call_bar::tip;
use crate::focusable_button::focusable_button;
use crate::focusable_button::opens_menu;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::menu;
use crate::menu::Menu;
use crate::media::handle_of;
use crate::polls::POLL;
use crate::phone;
use crate::picture_edit::PictureEditMsg;
use crate::polls::PollsMsg;
use crate::voice_recording::RECORD;
use crate::voice_recording::VoiceRecordingMsg;
use crate::send_later::SEE;
use crate::send_later::SEND_LATER;
use crate::send_later::SendLaterMsg;
use crate::picture_edit;
use crate::right_click::right_click;
use crate::shell::Message;
use crate::spelling::Marks;
use crate::spelling::SpellingMsg;
use crate::spelling::mark;
use crate::suggestions::suggestion_key;

/// Shown when Paste found neither text nor a picture.
pub const NOTHING_TO_PASTE: &str = "There is nothing to paste.";
/// Shown when the system refused to hand over what was copied.
pub const CLIPBOARD_UNREADABLE: &str = "What you copied could not be read.";

/// What the composer reacts to.
#[derive(Debug, Clone, PartialEq)]
pub enum ComposerMsg {
    /// A key, click or paste in the editor.
    Edit(Action),
    /// Enter or Ctrl+Enter: send what is written.
    Send,
    /// Stop answering the message the reply names.
    CancelReply,
    /// Up in the empty field: edit this account's last message.
    EditLast,
    /// Escape or Cancel edit: drop the edit and empty the field.
    CancelEdit,
    /// An edit ended. `text` is the draft as it was sent, so the field is cleared only when
    /// the user has not written more since; `event` is the message it changed.
    Edited {
        draft: DraftId,
        text: Arc<str>,
        event: EventId,
        result: Result<(), EditFailed>,
    },
    /// A send ended. `text` is the draft as it was sent, so the field is cleared only when
    /// the user has not written more since; `reply` is the message it answered, so that reply
    /// ends only when it was sent; `attached` says whether the draft's attachment went first,
    /// so it is dropped only when it was sent.
    Sent {
        draft: DraftId,
        text: Arc<str>,
        reply: Option<EventId>,
        attached: bool,
        result: Result<(), String>,
    },
    /// The Attach button or Ctrl+Shift+U: open the file chooser.
    Attach,
    /// The Emoji button: open the card of emoji and stickers.
    Emoji,
    /// Ctrl+V: look for a picture on the clipboard.
    Paste,
    /// Paste in the menu of a phone: what is on the clipboard, text or picture.
    PasteAny,
    /// The clipboard read ended.
    Pasted(Pasted),
    /// [`Self::PasteAny`] found no text.
    PastedNoText(iced::clipboard::Error),
    /// Something about editing the attached picture.
    EditPicture(PictureEditMsg),
    /// The Screenshot button: ask the desktop for a picture of the screen.
    Screenshot,
    /// The desktop answered: the picture goes to `draft`, which was shown when it was asked.
    ScreenshotTaken { draft: DraftId, taken: Pasted },
    /// The words selected on screen when a reply to `event` began: quote them, if they are a
    /// part of that message.
    Quote { event: EventId, selected: String },
    /// Paste as text: put the long paste that waits as a file in the field instead.
    PasteAsText,
    /// Escape or Remove: drop the shown draft's attachment.
    RemoveAttachment,
}

/// The sent message the next send replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editing {
    pub event: EventId,
    pub cap: CanEdit,
    /// Its text when the edit started.
    pub body: Arc<str>,
    /// The start of its text, for "Editing: …".
    pub preview: Arc<str>,
}

/// How much of the edited message the pill shows, in characters.
const PREVIEW_CHARS: usize = 60;

/// The start of `body`, at most [`PREVIEW_CHARS`] characters, with "…" when it goes on.
#[must_use]
pub fn preview(body: &str) -> Arc<str> {
    let mut chars = body.chars();
    let start: String = chars.by_ref().take(PREVIEW_CHARS).collect();
    if chars.next().is_some() {
        format!("{start}…").into()
    } else {
        start.into()
    }
}

/// What the composer's keys depend on besides the key.
// Each is a separate fact about the composer, and any mix of them can hold at once.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyState {
    /// A sent message is being edited, so Escape drops the edit.
    pub editing: bool,
    /// The field is empty, so Up edits the last message.
    pub empty: bool,
    /// Enter adds a line, as the user chose or because the caret is in a code block, so only
    /// Ctrl+Enter sends.
    pub enter_breaks: bool,
    /// The draft holds an attachment, so Escape drops it.
    pub attached: bool,
    /// A suggestion list is open above the field, so Tab, Enter, Escape and the arrows are its.
    pub suggesting: bool,
}

/// Shown under the field when the message being edited was deleted and the text stayed.
pub const EDITED_DELETED: &str =
    "The message you were editing was deleted. Sending posts this as a new message.";
/// The button that opens the file chooser.
pub const ATTACH: &str = "Attach";
/// The button that sends what is written, for a test to find.
pub const SEND: &str = "composer.send";
/// The button that opens the card of emoji and stickers.
pub const EMOJI: &str = "Emoji";
/// The phone's line that puts what is on the clipboard in the message.
pub const PASTE: &str = "Paste";
/// The button that takes a picture of the screen.
pub const SCREENSHOT: &str = "Screenshot";
/// The button that puts a long paste, which waits as a file, in the field after all.
pub const PASTE_AS_TEXT: &str = "Paste as text";
/// The attachment's button that drops it.
pub const REMOVE: &str = "Remove";
/// The icon of a button beside the field, and the room around it: 36 across, enough for a finger.
const TOOL_ICON: f32 = 20.0;
const TOOL_PADDING: f32 = 8.0;
/// The widest a pasted picture's preview is drawn, in logical pixels.
const PREVIEW_SHOWN: u32 = 120;

/// The room between the field's edge and its text.
const FIELD_PADDING: Padding = Padding {
    top: 10.0,
    right: 12.0,
    bottom: 10.0,
    left: 12.0,
};

/// The id iced knows the composer's field by, so a reply can move the focus there.
pub const FIELD_ID: &str = "composer.field";

/// How far the spelling of the shown draft has been checked.
#[derive(Default)]
struct Checked {
    /// The misspelled words, line by line.
    marks: Marks,
    /// The text or the caret changed since `marks` was made.
    unchecked: bool,
    /// The last thing done was to write, so the word at the caret may not be finished.
    typing: bool,
}

/// The composer as the iced GUI draws it.
#[derive(Default)]
pub struct ComposerArea {
    editor: Content,
    /// The draft the editor shows; `None` before a room is open.
    draft: Option<DraftId>,
    /// Whether Enter adds a line rather than sending.
    enter_breaks: bool,
    /// The drafts the core last showed, by id.
    shown: HashMap<DraftId, DraftVm>,
    /// Why the last send failed, until the next one succeeds.
    notice: Option<String>,
    /// Whether a send is on its way.
    sending: bool,
    /// The message the shown draft answers, as the core last said; each draft's reply is
    /// kept by the core.
    reply: Option<ReplyVm>,
    /// The message being edited, with the draft the edit was started in.
    editing: Option<(DraftId, Editing)>,
    /// What waits to be sent later, in any room; `None` when nothing does.
    waiting: Option<String>,
    spelling: Checked,
}

impl fmt::Debug for ComposerArea {
    // The text the user is writing stays out of logs.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComposerArea")
            .field("draft", &self.draft)
            .field("sending", &self.sending)
            .finish_non_exhaustive()
    }
}

impl ComposerView for ComposerArea {
    fn show_draft(&mut self, id: &DraftId, draft: &DraftVm) {
        self.shown.insert(id.clone(), draft.clone());
        if self.draft.as_ref() == Some(id) && *draft.text != self.editor.text() {
            self.load(&draft.text, draft.text.len());
        }
    }
}

impl ComposerArea {
    /// Send on Enter from now on, or add a line and leave sending to Ctrl+Enter.
    pub const fn enter_sends(&mut self, sends: bool) {
        self.enter_breaks = !sends;
    }

    /// Show draft `id`, which holds `draft`, with the caret at its end. The draft shown before
    /// stays with the core.
    pub fn point_at(&mut self, id: &DraftId, draft: &DraftVm) {
        if self.draft.as_ref() == Some(id) {
            return;
        }
        self.draft = Some(id.clone());
        self.notice = None;
        // The shell shows this draft's reply, which the core keeps.
        self.reply = None;
        // An edit belongs to the room it was started in; the text stays in that draft.
        self.editing = None;
        self.show_draft(id, draft);
        self.load(&draft.text, draft.text.len());
    }

    /// Show no draft: no room is open. The draft shown before stays with the core.
    pub fn close(&mut self) {
        self.draft = None;
        self.notice = None;
        self.reply = None;
        self.editing = None;
        self.load("", 0);
    }

    /// Show what `draft` now holds, if the editor shows it too: it was changed elsewhere.
    pub fn follow(&mut self, id: &DraftId, draft: impl FnOnce() -> DraftVm) {
        if self.draft.as_ref() == Some(id) {
            self.show_draft(id, &draft());
        }
    }

    /// The draft the editor shows.
    #[must_use]
    pub const fn draft(&self) -> Option<&DraftId> {
        self.draft.as_ref()
    }

    /// Show the message the shown draft answers, as the core says: `None` when it answers
    /// none. Answering one leaves an edit behind; the text stays.
    pub fn show_reply(&mut self, reply: Option<ReplyVm>) {
        if reply.is_some() {
            self.editing = None;
        }
        self.reply = reply;
    }

    /// The message the shown draft answers.
    #[must_use]
    pub const fn reply(&self) -> Option<&ReplyVm> {
        self.reply.as_ref()
    }

    /// Start editing a sent message: its text, `body`, goes in the field with the caret at
    /// its end, in place of anything written. Returns the edits that bring the draft to it.
    pub fn start_edit(&mut self, editing: Editing, body: &str) -> Vec<DraftEdit> {
        let Some(draft) = self.draft.clone() else {
            return Vec::new();
        };
        // An edit replaces the reply; the shell tells the core.
        self.reply = None;
        self.editing = Some((draft, editing));
        let before = self.editor.text();
        self.load(body, body.len());
        diff(&before, body)
    }

    /// Say what waits to be sent later, or nothing with `None`.
    pub fn show_waiting(&mut self, waiting: Option<String>) {
        self.waiting = waiting;
    }

    /// Whether what is written can be put aside to send later.
    #[must_use]
    pub fn can_wait(&self) -> bool {
        self.editing().is_none()
            && self.attachment().is_none()
            && !self.editor.text().trim().is_empty()
    }

    /// Whether there is anything to send: words or a file.
    #[must_use]
    pub fn can_send(&self) -> bool {
        self.attachment().is_some() || !self.editor.text().trim().is_empty()
    }

    /// The message the next send replaces, if the shown draft is editing one.
    #[must_use]
    pub fn editing(&self) -> Option<&Editing> {
        self.editing
            .as_ref()
            .filter(|(draft, _)| self.draft.as_ref() == Some(draft))
            .map(|(_, editing)| editing)
    }

    /// Drop the edit and empty the field. Returns the edits that empty the draft; none when
    /// nothing is being edited.
    pub fn cancel_edit(&mut self) -> Vec<DraftEdit> {
        if self.editing().is_none() {
            return Vec::new();
        }
        self.editing = None;
        let before = self.editor.text();
        self.load("", 0);
        diff(&before, "")
    }

    /// The message being edited was deleted, so there is nothing left to replace: end the edit.
    /// What the user wrote stays and [`EDITED_DELETED`] says what sending it does; the
    /// message's own text, unchanged, goes with it. Returns the edits that bring the draft to
    /// what is left.
    pub fn edited_deleted(&mut self) -> Vec<DraftEdit> {
        let Some(body) = self.editing().map(|editing| Arc::clone(&editing.body)) else {
            return Vec::new();
        };
        let text = self.editor.text();
        if text.trim().is_empty() || text == *body {
            self.notice = None;
            return self.cancel_edit();
        }
        self.editing = None;
        self.notice = Some(tr(EDITED_DELETED).to_owned());
        Vec::new()
    }

    /// The edit of `event` started in `draft` went through: it is done, unless another took
    /// its place.
    pub fn edit_sent(&mut self, draft: &DraftId, event: &EventId) {
        if self
            .editing
            .as_ref()
            .is_some_and(|(at, editing)| at == draft && editing.event == *event)
        {
            self.editing = None;
        }
    }

    /// What the composer's keys depend on now. `suggesting` says a suggestion list is open.
    #[must_use]
    pub fn key_state(&self, suggesting: bool) -> KeyState {
        KeyState {
            editing: self.editing().is_some(),
            empty: self.editor.text().is_empty(),
            enter_breaks: self.enter_breaks
                || in_code_block(&self.editor.text(), self.caret()),
            attached: self.attachment().is_some(),
            suggesting,
        }
    }

    /// The shown draft's attachment, waiting to go before its text.
    #[must_use]
    pub fn attachment(&self) -> Option<&DraftAttachment> {
        let draft = self.draft.as_ref()?;
        self.shown.get(draft)?.attachment.as_ref()
    }

    /// Show `why` under the field: a file that could not be attached or sent.
    pub fn fail(&mut self, why: String) {
        self.sending = false;
        self.notice = Some(why);
    }

    /// Nothing more to show under the field.
    pub fn clear_notice(&mut self) {
        self.notice = None;
    }

    /// The text in the editor.
    #[must_use]
    pub fn text(&self) -> String {
        self.editor.text()
    }

    /// The caret, as a byte offset into [`Self::text`].
    #[must_use]
    pub fn caret(&self) -> usize {
        let position = self.editor.cursor().position;
        byte_at(&self.editor.text(), position.line, position.index)
    }

    /// Apply `action` to the editor and return the edits that bring the draft to the new text.
    pub fn perform(&mut self, action: Action) -> Vec<DraftEdit> {
        let before = self.editor.text();
        self.spelling.typing = matches!(action, Action::Edit(_));
        self.spelling.unchecked = true;
        self.editor.perform(action);
        diff(&before, &self.editor.text())
    }

    /// Put `text` at the caret, over the selection if there is one, and return the edits that
    /// bring the draft to the new text. For emoji and other pickers.
    pub fn insert_at_caret(&mut self, text: &str) -> Vec<DraftEdit> {
        self.perform(Action::Edit(Edit::Paste(Arc::new(text.to_owned()))))
    }

    /// Show a pick the core already made in the draft: `pick.text` over `pick.start..pick.end`,
    /// with the caret after it.
    pub fn apply_pick(&mut self, pick: &MentionPick) {
        let mut text = self.editor.text();
        // `get` refuses a range that runs backwards, passes the end or splits a character.
        if text.get(pick.start..pick.end).is_none() {
            tracing::warn!("a mention pick does not fit the composer's text; not shown");
            return;
        }
        text.replace_range(pick.start..pick.end, &pick.text);
        self.load(&text, pick.start.saturating_add(pick.text.len()));
    }

    /// Put `with` over bytes `start..end` of the text, with the caret after it, and return the
    /// edits that bring the draft to the new text. A range that does not fit changes nothing.
    pub fn replace(&mut self, start: usize, end: usize, with: &str) -> Vec<DraftEdit> {
        let before = self.editor.text();
        if before.get(start..end).is_none() {
            tracing::warn!("a replacement does not fit the composer's text; not made");
            return Vec::new();
        }
        let mut after = before.clone();
        after.replace_range(start..end, with);
        self.load(&after, start.saturating_add(with.len()));
        diff(&before, &after)
    }

    /// A send started.
    pub const fn sending(&mut self) {
        self.sending = true;
    }

    /// A send or an edit ended, with `result`.
    pub fn sent(&mut self, result: Result<(), impl fmt::Display>) {
        self.sending = false;
        self.notice = result.err().map(|error| error.to_string());
    }

    /// What counts as misspelled may have changed: check the text again.
    pub const fn spelling_changed(&mut self) {
        self.spelling.unchecked = true;
    }

    /// The text to check for misspelled words, with where a word is still being typed; `None`
    /// when it is as last checked.
    pub fn to_check(&mut self) -> Option<(String, Option<usize>)> {
        std::mem::take(&mut self.spelling.unchecked)
            .then(|| (self.text(), self.spelling.typing.then(|| self.caret())))
    }

    /// Mark the bytes `misspelled` of `text`, which is what the field holds.
    pub fn show_misspelled(&mut self, text: &str, misspelled: &[Range<usize>]) {
        self.spelling.marks = Marks::new(text, misspelled);
    }

    /// The misspelled words marked in the field, as bytes of its text.
    #[must_use]
    pub fn misspelled(&self) -> Vec<Range<usize>> {
        self.spelling.marks.in_text(&self.text())
    }

    /// Put `text` in the editor with the caret at byte `caret`.
    fn load(&mut self, text: &str, caret: usize) {
        self.spelling.typing = false;
        self.spelling.unchecked = true;
        self.editor = Content::with_text(text);
        let (line, column) = line_and_column(text, caret);
        self.editor.move_to(text_editor::Cursor {
            position: Position {
                line,
                index: column,
            },
            selection: None,
        });
    }

    /// The field, with its misspelled words marked and corrections a right-click away.
    fn field(&self, id: &'static str, suggesting: bool, hint: String) -> Element<'_, Message> {
        let editor = iced::widget::text_editor(&self.editor)
            .placeholder(hint.clone())
            .on_action(|action| Message::Composer(ComposerMsg::Edit(action)))
            .key_binding({
                let state = self.key_state(suggesting);
                move |press| composer_keys(press, state)
            })
            .id(id)
            .size(look::size::MESSAGE)
            .padding(FIELD_PADDING)
            .style(editor_style)
            .height(Length::Shrink)
            .highlight_with::<crate::spelling::Marker>(self.spelling.marks.clone(), mark);
        let editor = marked(editor, hint, self.editor.text());
        let editor = right_click(editor, |at| {
            // The editor counts from where its text starts.
            #[expect(clippy::arithmetic_side_effects, reason = "floats, a few pixels apart")]
            let inside = at - Vector::new(FIELD_PADDING.left, FIELD_PADDING.top);
            Message::Spelling(SpellingMsg::Ask(Some(inside)))
        });
        edit_menu(editor, Offers::with(&self.editor.text())).boxed()
    }

    /// Which message is being edited, and the way out.
    fn editing_line(&self) -> Option<Element<'_, Message>> {
        let editing = self.editing()?;
        let cancel = Message::Composer(ComposerMsg::CancelEdit);
        Some(
            row![
                text(tr!("Editing: {message}", message = editing.preview))
                    .size(look::size::SMALL)
                    .style(look::quiet_text),
                focusable_button(text(tr!("Cancel edit")).size(look::size::SMALL), cancel)
                    .style(look::ghost)
            ]
            .spacing(8)
            .boxed(),
        )
    }

    /// That the last send is on its way, or why it failed.
    fn how_it_went(&self) -> Option<Element<'_, Message>> {
        if self.sending {
            return Some(
                text(tr!("Sending…"))
                    .size(look::size::SMALL)
                    .style(look::faint_text)
                    .boxed(),
            );
        }
        self.notice.as_ref().map(|notice| {
            text(notice.clone())
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed()
        })
    }

    /// The message being answered, and a way to stop answering it.
    fn reply_line(&self) -> Option<Element<'_, Message>> {
        let reply = self.reply()?;
        let cancel = Message::Composer(ComposerMsg::CancelReply);
        let line = row![
            text(reply.label.to_string())
                .size(look::size::SMALL)
                .style(look::quiet_text),
            focusable_button(text(tr!("Cancel reply")).size(look::size::SMALL), cancel)
                .style(look::ghost)
        ];
        Some(line.spacing(8).boxed())
    }

    /// Sends what is written, as Enter does.
    fn send_button(&self) -> Element<'_, Message> {
        if !self.can_send() {
            return resting(Icon::Send);
        }
        let face = icons::accented(Icon::Send, TOOL_ICON);
        let label = tr!("Send message");
        let button = focusable_button(face, Message::Composer(ComposerMsg::Send))
            .named(label)
            .id(SEND)
            .padding(TOOL_PADDING)
            .style(look::ghost);
        tip(button.boxed(), label)
    }

    /// The field, known as `id`, and the Attach button, for a window that writes no other way.
    /// `suggesting` says a suggestion list is open above it and takes its keys.
    #[must_use]
    pub fn bare_view(&self, id: &'static str, suggesting: bool, hint: String) -> Element<'_, Message> {
        let attach = tool(Icon::Paperclip, tr(ATTACH), Message::Composer(ComposerMsg::Attach));
        let emoji = tool(Icon::Smile, tr(EMOJI), Message::Composer(ComposerMsg::Emoji));
        let field = row![self.field(id, suggesting, hint), emoji, attach, self.send_button()];
        Column::new()
            .extend(self.editing_line())
            .extend(self.reply_line())
            .extend(self.attachment().map(|file| attachment_line(file, false)))
            .push(field.spacing(8).align_y(iced::Center).boxed())
            .extend(self.how_it_went())
            .spacing(4)
            .boxed()
    }

    /// The composer. `suggesting` says a suggestion list is open above it and takes its keys,
    /// `records` that a voice message can be started. With no room for every button beside the
    /// field, as it is not `wide`, all but the emoji are in a `menu`.
    #[must_use]
    pub fn view(
        &self,
        suggesting: bool,
        records: bool,
        hint: String,
        wide: bool,
        menu: Option<Menu>,
    ) -> Element<'_, Message> {
        if self.draft.is_none() {
            return Column::<Element<'_, Message>>::new().boxed();
        }
        let mut lines = Column::<Element<'_, Message>>::new().spacing(4);
        lines = lines.extend(self.editing_line());
        lines = lines.extend(self.reply_line());
        if let Some(attachment) = self.attachment() {
            lines = lines.push(attachment_line(attachment, true));
        }
        // The field is first in its row either way, so it keeps its caret when a side panel
        // opens.
        let field = Row::new().push(self.field(FIELD_ID, suggesting, hint));
        let field = if wide {
            // The recording is next to the field, which grows into its place: a second press then
            // hits no other button.
            let record = records.then(record).into_iter();
            let buttons = record.chain([emoji()]).chain(extras());
            let buttons = buttons.map(|(icon, label, message)| tool(icon, label, message));
            let later = if self.can_wait() {
                let (icon, label, message) = later();
                tool(icon, label, message)
            } else {
                resting(Icon::Clock)
            };
            field.extend(buttons).push(later)
        } else {
            let (icon, label, message) = emoji();
            field.push(tool(icon, label, message)).push(self.write_menu(records, menu))
        };
        let field = field.push(self.send_button()).spacing(8).align_y(iced::Center);
        let mut lines = lines
            .push(field.boxed())
            .extend(self.how_it_went());
        if let Some(waiting) = &self.waiting {
            lines = lines.push(waiting_line(waiting));
        }
        lines.boxed()
    }

    /// The button that opens what else a message can hold, and that menu.
    fn write_menu(&self, records: bool, open: Option<Menu>) -> Element<'_, Message> {
        let entries = extras()
            .chain(records.then(record))
            .chain(self.can_wait().then(later));
        menu::over(Menu::Write, open, Icon::Plus, tr!("Add to the message"), || {
            entries
                .map(|(icon, label, message)| menu::line(icon, label, message))
                .collect()
        })
    }
}

/// What waits to be sent later, and the way to it.
fn waiting_line(waiting: &str) -> Element<'_, Message> {
    let see = Message::SendLater(SendLaterMsg::Open);
    row![
        text(waiting).size(look::size::SMALL).style(look::quiet_text),
        focusable_button(text(tr(SEE)).size(look::size::SMALL), see).style(look::ghost)
    ]
    .spacing(8)
    .align_y(iced::Center)
    .boxed()
}

/// A button beside the field or a line of its menu: an icon, what it does, and that.
type Tool = (Icon, &'static str, Message);

fn emoji() -> Tool {
    (Icon::Smile, tr(EMOJI), Message::Composer(ComposerMsg::Emoji))
}

fn record() -> Tool {
    (Icon::Mic, tr(RECORD), Message::VoiceRecording(VoiceRecordingMsg::Record))
}

fn later() -> Tool {
    (Icon::Clock, tr(SEND_LATER), Message::SendLater(SendLaterMsg::Open))
}

/// What else a message can hold.
fn extras() -> impl Iterator<Item = Tool> {
    let screenshot = photon_native::screenshot::AVAILABLE
        .then_some((Icon::Camera, tr(SCREENSHOT), Message::Composer(ComposerMsg::Screenshot)));
    let attach = (Icon::Paperclip, tr(ATTACH), Message::Composer(ComposerMsg::Attach));
    let paste = phone::IS_PHONE
        .then_some((Icon::Copy, tr(PASTE), Message::Composer(ComposerMsg::PasteAny)));
    let poll = (Icon::ChartBar, tr(POLL), Message::Polls(PollsMsg::Open));
    iter::once(attach).chain(paste).chain(screenshot).chain(iter::once(poll))
}

/// The place of a button that has nothing to do yet: its icon, faint, so that nothing moves when
/// something is written.
fn resting<'a>(icon: Icon) -> Element<'a, Message> {
    container(icons::tinted(icon, TOOL_ICON, look::resting))
        .padding(TOOL_PADDING)
        .boxed()
}

/// A button beside the field: an icon, with what it does in a tip over it.
fn tool(icon: Icon, label: &str, message: Message) -> Element<'_, Message> {
    let button = focusable_button(icons::tinted(icon, TOOL_ICON, look::quiet), message)
        .named(label)
        // Lets a test find it, as it has no words.
        .id(label.to_owned())
        .padding(TOOL_PADDING)
        .style(look::ghost);
    tip(button.boxed(), label)
}

/// What waits to be sent before the text: its preview, its name, and what to do with it.
/// `in_main` says the main window shows it, where a picture can be drawn on; another window is
/// narrow, so the name wraps there.
fn attachment_line(attachment: &DraftAttachment, in_main: bool) -> Element<'_, Message> {
    let remove = Message::Composer(ComposerMsg::RemoveAttachment);
    let mut pill = Row::<Element<'_, Message>>::new()
        .spacing(8)
        .align_y(iced::Center);
    if let Some(preview) = &attachment.preview {
        pill = pill.push(
            image(handle_of(preview))
                .width(preview.width.min(PREVIEW_SHOWN))
                .boxed(),
        );
    }
    let label = text(attachment.label()).size(12);
    let label = if in_main { label } else { label.width(Length::Fill) };
    pill = pill.push(label.boxed());
    if in_main && attachment.preview.is_some() {
        pill = pill.push(picture_edit::edit_button());
    }
    if attachment.pasted_text().is_some() {
        let as_text = Message::Composer(ComposerMsg::PasteAsText);
        pill = pill.push(
            focusable_button(text(tr(PASTE_AS_TEXT)).size(look::size::SMALL), as_text)
                .style(look::ghost)
                .boxed(),
        );
    }
    pill.push(
        focusable_button(text(tr(REMOVE)).size(look::size::SMALL), remove)
            .style(look::ghost)
            .boxed(),
    )
    .boxed()
}

/// The composer's field: the shared text field's frost and accent edge.
fn editor_style(theme: &iced::Theme, status: text_editor::Status) -> text_editor::Style {
    let field = look::field(
        theme,
        match status {
            text_editor::Status::Active => iced::widget::text_input::Status::Active,
            text_editor::Status::Hovered => iced::widget::text_input::Status::Hovered,
            text_editor::Status::Focused { is_hovered } => {
                iced::widget::text_input::Status::Focused { is_hovered }
            }
            text_editor::Status::Disabled => iced::widget::text_input::Status::Disabled,
        },
    );
    text_editor::Style {
        background: field.background,
        border: field.border,
        placeholder: field.placeholder,
        value: field.value,
        selection: field.selection,
    }
}

/// Whether byte `caret` of `text` is in a code block that a line of three backticks opened and
/// none has closed yet.
#[must_use]
pub fn in_code_block(text: &str, caret: usize) -> bool {
    let before = text.get(..caret).unwrap_or(text);
    before.lines().fold(false, |inside, line| {
        let fence = line.trim_start().strip_prefix("```");
        match fence {
            // A line with more backticks holds code by itself and opens nothing.
            Some(rest) if inside => !rest.trim().is_empty(),
            Some(rest) => !rest.contains('`'),
            None => inside,
        }
    })
}

/// The composer's keys, given what they depend on.
///
/// Enter sends unless the user chose that it breaks the line, Ctrl+Enter sends, Shift+Enter
/// breaks the line, Up in an empty field edits the last message,
/// Escape drops an edit or else the attachment, Ctrl+Shift+U attaches a file, Ctrl+V also looks
/// for a picture, and everything else is the editor's usual binding. Tab is left to the
/// shell, which moves the focus. While a suggestion list is open its keys come first.
#[must_use]
// text_editor::key_binding hands the key press by value.
#[allow(clippy::needless_pass_by_value)]
pub fn composer_keys(press: KeyPress, state: KeyState) -> Option<Binding<Message>> {
    if !press.is_focused {
        return None;
    }
    if state.suggesting
        && let Some(key) = suggestion_key(&press.key, press.modifiers)
    {
        return Some(Binding::Custom(Message::Suggestion(key)));
    }
    let bare = press.modifiers.is_empty();
    match press.key.as_ref() {
        // Shift+Enter, like any other Enter, breaks the line in the editor's own binding.
        Key::Named(Named::Enter)
            if (bare && !state.enter_breaks) || press.modifiers == Modifiers::COMMAND =>
        {
            Some(Binding::Custom(Message::Composer(ComposerMsg::Send)))
        }
        Key::Named(Named::ArrowUp) if bare && state.empty && !state.editing => {
            Some(Binding::Custom(Message::Composer(ComposerMsg::EditLast)))
        }
        Key::Named(Named::Escape) if state.editing => {
            Some(Binding::Custom(Message::Composer(ComposerMsg::CancelEdit)))
        }
        Key::Named(Named::Escape) if state.attached => {
            Some(Binding::Custom(Message::Composer(ComposerMsg::RemoveAttachment)))
        }
        // On a misspelled word, what can be done about it.
        _ if opens_menu(&press.key, press.modifiers) => {
            Some(Binding::Custom(Message::Spelling(SpellingMsg::Ask(None))))
        }
        Key::Character("u" | "U") if press.modifiers.command() && press.modifiers.shift() => {
            Some(Binding::Custom(Message::Composer(ComposerMsg::Attach)))
        }
        // Text pastes as usual; a picture on the clipboard becomes the draft's attachment.
        Key::Character("v" | "V") if press.modifiers.command() && !press.modifiers.shift() => {
            Some(Binding::Sequence(vec![
                Binding::Paste,
                Binding::Custom(Message::Composer(ComposerMsg::Paste)),
            ]))
        }
        // The shortcut that picks a message to act on.
        Key::Named(Named::ArrowUp) if press.modifiers == Modifiers::COMMAND => None,
        // Alt with an arrow moves between rooms, except on a Mac, where Option moves by words.
        Key::Named(Named::ArrowUp | Named::ArrowDown | Named::ArrowLeft | Named::ArrowRight)
            if press.modifiers.alt()
                && (!cfg!(target_os = "macos") || press.modifiers.command()) =>
        {
            None
        }
        // Tab inserts nothing there, so it reaches the shell, which moves the focus.
        _ => Binding::from_key_press(press),
    }
}

/// The fewest edits that turn `before` into `after`: what lies between their common start and
/// common end is deleted, then the new middle inserted.
#[must_use]
pub fn diff(before: &str, after: &str) -> Vec<DraftEdit> {
    let prefix = common_prefix(before, after);
    let suffix = common_suffix(
        before.get(prefix..).unwrap_or_default(),
        after.get(prefix..).unwrap_or_default(),
    );
    let old_end = before.len().saturating_sub(suffix);
    let new_end = after.len().saturating_sub(suffix);
    let mut edits = Vec::new();
    if old_end > prefix {
        edits.push(DraftEdit::DeleteRange {
            start: prefix,
            end: old_end,
        });
    }
    if let Some(text) = after.get(prefix..new_end).filter(|text| !text.is_empty()) {
        edits.push(DraftEdit::Insert {
            at: prefix,
            text: text.to_owned(),
        });
    }
    edits
}

/// The length in bytes of the longest start `a` and `b` share, ending on a character boundary.
fn common_prefix(a: &str, b: &str) -> usize {
    a.char_indices()
        .zip(b.chars())
        .find(|((_, x), y)| x != y)
        .map_or_else(|| a.len().min(b.len()), |((at, _), _)| at)
}

/// The length in bytes of the longest end `a` and `b` share, starting on a character boundary.
fn common_suffix(a: &str, b: &str) -> usize {
    a.chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum()
}

/// The byte offset in `text` of column `column` (a byte offset in its line) of line `line`,
/// with lines split at `\n`. Past the end, the end.
#[must_use]
pub fn byte_at(text: &str, line: usize, column: usize) -> usize {
    let mut start = 0_usize;
    for (index, piece) in text.split('\n').enumerate() {
        if index == line {
            return start.saturating_add(column.min(piece.len()));
        }
        start = start.saturating_add(piece.len()).saturating_add(1);
    }
    text.len()
}

/// The line and the column in it (a byte offset) of byte `at` of `text`. Past the end, the end.
#[must_use]
pub fn line_and_column(text: &str, at: usize) -> (usize, usize) {
    let mut start = 0_usize;
    let mut last = (0, 0);
    for (index, piece) in text.split('\n').enumerate() {
        let end = start.saturating_add(piece.len());
        if at <= end {
            return (index, at.saturating_sub(start));
        }
        last = (index, piece.len());
        start = end.saturating_add(1);
    }
    last
}

#[cfg(test)]
mod tests {
    use iced::keyboard::key::Physical;

    use super::*;
    use crate::suggestions::SuggestionKey;
    use photon_api::timeline::TimelineError;

    fn insert(at: usize, text: &str) -> DraftEdit {
        DraftEdit::Insert {
            at,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_typed_character_is_one_insert_at_its_place() {
        assert_eq!(diff("helo", "hello"), vec![insert(3, "l")]);
        assert_eq!(diff("", "h"), vec![insert(0, "h")]);
    }

    #[test]
    fn a_deleted_character_is_one_delete_of_its_bytes() {
        assert_eq!(
            diff("héllo", "hllo"),
            vec![DraftEdit::DeleteRange { start: 1, end: 3 }]
        );
    }

    #[test]
    fn a_replaced_selection_is_a_delete_then_an_insert() {
        assert_eq!(
            diff("say hi now", "say hi there now"),
            vec![insert(7, "there ")],
            "a shared start and end shrink the change"
        );
        assert_eq!(
            diff("a cat b", "a dog b"),
            vec![
                DraftEdit::DeleteRange { start: 2, end: 5 },
                insert(2, "dog")
            ]
        );
    }

    #[test]
    fn no_change_is_no_edit() {
        assert!(diff("same", "same").is_empty());
        assert!(diff("", "").is_empty());
    }

    #[test]
    fn a_repeated_letter_never_splits_a_character() {
        // The shared end would overlap the shared start without the slice.
        assert_eq!(diff("aa", "aaa"), vec![insert(2, "a")]);
        assert_eq!(
            diff("éé", "é"),
            vec![DraftEdit::DeleteRange { start: 2, end: 4 }]
        );
    }

    #[test]
    fn a_caret_is_found_in_bytes_across_lines() {
        let text = "hé\nthere\r\nend";
        assert_eq!(byte_at(text, 0, 3), 3);
        assert_eq!(byte_at(text, 1, 2), 6);
        assert_eq!(byte_at(text, 2, 0), 11);
        assert_eq!(byte_at(text, 9, 0), text.len());
        assert_eq!(
            byte_at(text, 0, 99),
            3,
            "a column past the line stops at its end"
        );
    }

    #[test]
    fn a_byte_offset_turns_back_into_its_line_and_column() {
        let text = "hé\nthere";
        assert_eq!(line_and_column(text, 0), (0, 0));
        assert_eq!(line_and_column(text, 3), (0, 3));
        assert_eq!(line_and_column(text, 4), (1, 0));
        assert_eq!(line_and_column(text, 9), (1, 5));
        assert_eq!(line_and_column(text, 99), (1, 5));
        assert_eq!(line_and_column("", 0), (0, 0));
    }

    fn press(key: Key, modifiers: Modifiers) -> KeyPress {
        KeyPress {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            modifiers,
            text: None,
            is_focused: true,
        }
    }

    #[test]
    fn attach_paste_and_escape_keys_reach_the_attachment() {
        let attached = KeyState {
            attached: true,
            ..KeyState::default()
        };
        let command = if cfg!(target_os = "macos") {
            Modifiers::LOGO
        } else {
            Modifiers::CTRL
        };
        let custom = |message| Some(Binding::Custom(Message::Composer(message)));
        assert_eq!(
            composer_keys(press(Key::Named(Named::Escape), Modifiers::empty()), attached),
            custom(ComposerMsg::RemoveAttachment)
        );
        assert_ne!(
            composer_keys(
                press(Key::Named(Named::Escape), Modifiers::empty()),
                KeyState::default()
            ),
            custom(ComposerMsg::RemoveAttachment),
            "Escape with nothing attached removed something"
        );
        assert_eq!(
            composer_keys(
                press(Key::Character("u".into()), command | Modifiers::SHIFT),
                KeyState::default()
            ),
            custom(ComposerMsg::Attach)
        );
        assert_eq!(
            composer_keys(press(Key::Character("v".into()), command), KeyState::default()),
            Some(Binding::Sequence(vec![
                Binding::Paste,
                Binding::Custom(Message::Composer(ComposerMsg::Paste)),
            ]))
        );
        assert_ne!(
            composer_keys(
                press(Key::Character("v".into()), command | Modifiers::SHIFT),
                KeyState::default()
            ),
            composer_keys(press(Key::Character("v".into()), command), KeyState::default()),
            "Ctrl+Shift+V looked for a picture"
        );
        for (modifiers, without) in [
            (Modifiers::empty(), "both"),
            (command, "Shift"),
            (Modifiers::SHIFT, "Ctrl"),
        ] {
            assert_ne!(
                composer_keys(press(Key::Character("u".into()), modifiers), KeyState::default()),
                custom(ComposerMsg::Attach),
                "U without {without} opened the file chooser"
            );
        }
    }

    #[test]
    fn enter_sends_and_shift_enter_breaks_the_line() {
        let enter = Key::Named(Named::Enter);
        assert_eq!(
            composer_keys(
                press(enter.clone(), Modifiers::empty()),
                KeyState::default()
            ),
            Some(Binding::Custom(Message::Composer(ComposerMsg::Send)))
        );
        assert_eq!(
            composer_keys(press(enter, Modifiers::SHIFT), KeyState::default()),
            Some(Binding::Enter)
        );
        assert_eq!(
            composer_keys(
                press(Key::Named(Named::Tab), Modifiers::empty()),
                KeyState::default()
            ),
            None,
            "Tab is left for the focus to move"
        );
        assert_eq!(
            composer_keys(
                press(Key::Named(Named::Enter), Modifiers::ALT),
                KeyState::default()
            ),
            Some(Binding::Enter),
            "Alt+Enter sent"
        );
    }

    #[test]
    fn a_code_block_is_open_until_its_closing_line() {
        let open = "look:\n```rust\nfn main() {}";
        assert!(!in_code_block(open, 3), "before the block");
        assert!(in_code_block(open, 13), "at the end of the opening line");
        assert!(in_code_block(open, open.len()));
        let closed = format!("{open}\n```");
        assert!(!in_code_block(&closed, closed.len()));
        assert!(in_code_block(&closed, open.len()), "back inside it");
        assert!(!in_code_block("```one line```", 14));
        assert!(!in_code_block("a `word`", 8));
    }

    #[test]
    fn enter_breaks_the_line_when_chosen_and_command_enter_always_sends() {
        let enter = || Key::Named(Named::Enter);
        let chosen = KeyState {
            enter_breaks: true,
            ..KeyState::default()
        };
        assert_eq!(
            composer_keys(press(enter(), Modifiers::empty()), chosen),
            Some(Binding::Enter)
        );
        for state in [KeyState::default(), chosen] {
            assert_eq!(
                composer_keys(press(enter(), Modifiers::COMMAND), state),
                Some(Binding::Custom(Message::Composer(ComposerMsg::Send)))
            );
        }
        let suggesting = KeyState {
            suggesting: true,
            ..chosen
        };
        assert_eq!(
            composer_keys(press(enter(), Modifiers::empty()), suggesting),
            Some(Binding::Custom(Message::Suggestion(SuggestionKey::Accept))),
            "an open list keeps Enter"
        );
    }

    #[test]
    fn a_pick_replaces_the_query_and_puts_the_caret_after_it() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        let _ = area.insert_at_caret("hi @bo");
        area.apply_pick(&MentionPick {
            start: 3,
            end: 6,
            text: "Bob ".to_owned(),
        });
        assert_eq!(area.text(), "hi Bob ");
        assert_eq!(area.caret(), 7);
        let edits = area.insert_at_caret("!");
        assert_eq!(edits, vec![insert(7, "!")]);
    }

    #[test]
    fn a_pick_that_does_not_fit_changes_nothing() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        let _ = area.insert_at_caret("hé");
        for (start, end) in [(2, 3), (1, 0), (0, 9)] {
            area.apply_pick(&MentionPick {
                start,
                end,
                text: "x".to_owned(),
            });
            assert_eq!(area.text(), "hé", "{start}..{end} was applied");
        }
    }

    #[test]
    fn a_pick_inside_the_text_or_at_one_point_is_applied() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        let _ = area.insert_at_caret("a @b c");
        area.apply_pick(&MentionPick {
            start: 2,
            end: 4,
            text: "Bob".to_owned(),
        });
        assert_eq!(area.text(), "a Bob c");
        assert_eq!(area.caret(), 5);
        area.apply_pick(&MentionPick {
            start: 0,
            end: 0,
            text: "> ".to_owned(),
        });
        assert_eq!(area.text(), "> a Bob c");
    }

    #[test]
    fn the_line_under_the_field_says_a_send_is_on_its_way_then_why_it_failed() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        let shows = |area: &ComposerArea, text: &str| {
            iced_test::simulator(area.view(false, false, String::new(), true, None)).find(text).is_ok()
        };
        assert!(!shows(&area, "Sending…"));
        area.sending();
        assert!(shows(&area, "Sending…"), "a send in flight is not shown");
        area.sent(Err(TimelineError::NoRoomOpen));
        assert!(!shows(&area, "Sending…"));
        assert!(
            shows(&area, "Open a room first."),
            "the failure is not shown"
        );
        area.sent(Ok::<(), TimelineError>(()));
        assert!(
            !shows(&area, "Open a room first."),
            "a success keeps the old failure"
        );
    }

    #[test]
    fn the_debug_form_leaves_out_what_is_written() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        let _ = area.insert_at_caret("the secret plan");
        let shown = format!("{area:?}");
        assert!(shown.starts_with("ComposerArea"), "{shown}");
        assert!(shown.contains("SignInHomeserver"), "{shown}");
        assert!(!shown.contains("secret"), "{shown}");
    }

    fn reply(event: &str) -> ReplyVm {
        ReplyVm {
            event: EventId::new(event),
            label: Arc::from("Replying to Bob: hello"),
        }
    }

    #[test]
    fn the_reply_shown_is_the_shown_drafts_until_another_draft_is_shown() {
        let (room, other) = (DraftId::SignInHomeserver, DraftId::StartDmUser);
        let mut area = ComposerArea::default();
        area.point_at(&room, &DraftVm::default());
        area.show_reply(Some(reply("$a")));
        assert_eq!(area.reply(), Some(&reply("$a")));
        area.point_at(&room, &DraftVm::default());
        assert_eq!(area.reply(), Some(&reply("$a")), "the same draft dropped it");
        area.point_at(&other, &DraftVm::default());
        assert_eq!(area.reply(), None, "the reply followed to another draft");
        area.show_reply(Some(reply("$c")));
        area.show_reply(None);
        assert_eq!(area.reply(), None);
    }

    #[test]
    fn the_reply_is_named_above_the_field_with_a_way_to_cancel_it() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        area.show_reply(Some(reply("$a")));
        let mut ui = iced_test::simulator(area.view(false, false, String::new(), true, None));
        assert!(
            ui.find("Replying to Bob: hello").is_ok(),
            "the reply is not named"
        );
        assert!(
            ui.click("Cancel reply").is_ok(),
            "no way to cancel the reply"
        );
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            vec![Message::Composer(ComposerMsg::CancelReply)]
        );
    }

    #[test]
    fn the_shown_draft_reloads_only_when_its_text_changed() {
        let id = DraftId::SignInHomeserver;
        let mut area = ComposerArea::default();
        area.point_at(&id, &DraftVm::default());
        let _ = area.insert_at_caret("abc");
        area.editor.move_to(text_editor::Cursor {
            position: Position { line: 0, index: 1 },
            selection: None,
        });
        let same = DraftVm {
            text: Arc::from("abc"),
            ..DraftVm::default()
        };
        area.show_draft(&id, &same);
        assert_eq!(area.caret(), 1, "the same text keeps the caret");
        area.show_draft(&id, &DraftVm::default());
        assert_eq!(area.text(), "", "a cleared draft empties the field");
        area.show_draft(
            &DraftId::StartDmUser,
            &DraftVm {
                text: Arc::from("other"),
                ..DraftVm::default()
            },
        );
        assert_eq!(area.text(), "", "another draft does not show");
    }

    fn editing(event: &str) -> Editing {
        Editing {
            event: EventId::new(event),
            body: Arc::from("lunch at 12?"),
            cap: CanEdit::granted(),
            preview: Arc::from("lunch at 12?"),
        }
    }

    #[test]
    fn editing_puts_the_text_in_the_field_in_place_of_a_reply_and_what_was_written() {
        let room = DraftId::SignInHomeserver;
        let mut area = ComposerArea::default();
        area.point_at(&room, &DraftVm::default());
        let _ = area.insert_at_caret("draft");
        area.show_reply(Some(reply("$b")));

        let edits = area.start_edit(editing("$a"), "lunch at 12?");

        assert_eq!(
            edits,
            vec![
                DraftEdit::DeleteRange { start: 0, end: 5 },
                insert(0, "lunch at 12?")
            ]
        );
        assert_eq!(area.text(), "lunch at 12?");
        assert_eq!(area.caret(), "lunch at 12?".len());
        assert_eq!(area.editing(), Some(&editing("$a")));
        assert_eq!(area.reply(), None, "the reply stayed");
        assert_eq!(
            area.key_state(false),
            KeyState {
                editing: true,
                empty: false,
                ..KeyState::default()
            }
        );
    }

    #[test]
    fn cancelling_an_edit_empties_the_field_and_a_reply_or_another_room_drops_it() {
        let (room, other) = (DraftId::SignInHomeserver, DraftId::StartDmUser);
        let mut area = ComposerArea::default();
        assert!(area.cancel_edit().is_empty(), "nothing to cancel");
        assert!(
            area.start_edit(editing("$a"), "x").is_empty(),
            "an edit with no draft shown"
        );
        area.point_at(&room, &DraftVm::default());
        let _ = area.start_edit(editing("$a"), "hi");

        assert_eq!(
            area.cancel_edit(),
            vec![DraftEdit::DeleteRange { start: 0, end: 2 }]
        );
        assert_eq!((area.editing(), area.text().as_str()), (None, ""));
        assert!(area.cancel_edit().is_empty(), "cancelled twice");

        let _ = area.start_edit(editing("$a"), "hi");
        area.show_reply(Some(reply("$b")));
        assert_eq!(area.editing(), None, "a reply kept the edit");
        assert_eq!(area.text(), "hi", "a reply dropped the text");

        let _ = area.start_edit(editing("$a"), "hi");
        area.point_at(&other, &DraftVm::default());
        area.point_at(&room, &DraftVm::default());
        assert_eq!(area.editing(), None, "the edit came back with the room");
    }

    #[test]
    fn an_edit_ends_when_its_own_change_went_through() {
        let room = DraftId::SignInHomeserver;
        let mut area = ComposerArea::default();
        area.point_at(&room, &DraftVm::default());
        let _ = area.start_edit(editing("$a"), "hi");

        area.edit_sent(&room, &EventId::new("$b"));
        assert!(area.editing().is_some(), "another edit ended this one");
        area.edit_sent(&DraftId::StartDmUser, &EventId::new("$a"));
        assert!(
            area.editing().is_some(),
            "another draft's edit ended this one"
        );
        area.edit_sent(&room, &EventId::new("$a"));
        assert_eq!(area.editing(), None);
    }

    #[test]
    fn deleting_the_edited_message_keeps_what_was_written_but_not_its_own_text() {
        let room = DraftId::SignInHomeserver;
        let mut area = ComposerArea::default();
        area.point_at(&room, &DraftVm::default());
        let _ = area.insert_at_caret("a draft");
        assert!(area.edited_deleted().is_empty());
        assert_eq!(area.text(), "a draft", "no edit, yet the draft went");
        assert_eq!(area.notice, None);

        let _ = area.start_edit(editing("$a"), "lunch at 12?");
        assert_eq!(
            area.edited_deleted(),
            vec![DraftEdit::DeleteRange { start: 0, end: 12 }]
        );
        assert_eq!((area.editing(), area.text().as_str()), (None, ""));
        assert_eq!(area.notice, None, "nothing is left to explain");

        let _ = area.start_edit(editing("$a"), "lunch at 12?");
        let _ = area.insert_at_caret(" or 1?");
        assert!(area.edited_deleted().is_empty(), "the draft changed");
        assert_eq!(area.editing(), None);
        assert_eq!(area.text(), "lunch at 12? or 1?");
        assert_eq!(area.notice.as_deref(), Some(EDITED_DELETED));
    }

    #[test]
    fn a_narrow_chat_has_one_row_with_the_rest_in_a_menu() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        let shows = |wide, menu, what: &'static str| {
            let mut ui = iced_test::simulator(area.view(false, true, String::new(), wide, menu));
            ui.find(iced_test::selector::id(what)).is_ok() || ui.find(what).is_ok()
        };
        assert!(shows(true, None, ATTACH) && shows(true, None, EMOJI));
        assert!(!shows(false, None, ATTACH) && shows(false, None, EMOJI));
        for what in [ATTACH, POLL, RECORD] {
            assert!(shows(false, Some(Menu::Write), what), "{what}");
        }
        assert_eq!(shows(false, Some(Menu::Write), PASTE), phone::IS_PHONE);
    }

    #[test]
    #[allow(clippy::expect_used, reason = "a button not drawn is a failing test")]
    fn writing_brings_send_and_moves_no_button() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        let place = |area: &ComposerArea, id: &'static str| {
            let mut ui = iced_test::simulator(area.view(false, true, String::new(), true, None));
            ui.find(iced_test::selector::id(id)).ok()?.visible_bounds()
        };
        let before = place(&area, ATTACH).expect("the paper clip");
        assert_eq!(place(&area, SEND), None, "there is nothing to send");
        let _ = area.insert_at_caret("hello");
        assert_eq!(place(&area, ATTACH), Some(before));
        let mut ui = iced_test::simulator(area.view(false, true, String::new(), true, None));
        let _ = ui.click(iced_test::selector::id(SEND)).expect("the button");
        let sent = ui.into_messages().any(|sent| matches!(sent, Message::Composer(ComposerMsg::Send)));
        assert!(sent);
    }

    #[test]
    fn the_edit_is_named_above_the_field_with_a_way_to_cancel_it() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        let _ = area.start_edit(editing("$a"), "lunch at 12?");
        let mut ui = iced_test::simulator(area.view(false, false, String::new(), true, None));
        assert!(
            ui.find("Editing: lunch at 12?").is_ok(),
            "the edit is not named"
        );
        assert!(ui.click("Cancel edit").is_ok(), "no way to cancel the edit");
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            [Message::Composer(ComposerMsg::CancelEdit)]
        );
    }

    #[test]
    fn alt_with_an_arrow_is_left_to_the_room_shortcuts() {
        for arrow in [Named::ArrowUp, Named::ArrowDown, Named::ArrowLeft, Named::ArrowRight] {
            let pressed = |modifiers| {
                composer_keys(press(Key::Named(arrow), modifiers), KeyState::default())
            };
            assert_eq!(
                pressed(Modifiers::ALT).is_none(),
                cfg!(not(target_os = "macos")),
                "{arrow:?}"
            );
            assert!(pressed(Modifiers::ALT | Modifiers::COMMAND).is_none(), "{arrow:?}");
            assert!(pressed(Modifiers::empty()).is_some(), "{arrow:?}");
        }
    }

    #[test]
    fn up_in_an_empty_field_edits_the_last_message_and_escape_drops_an_edit() {
        let up = || press(Key::Named(Named::ArrowUp), Modifiers::empty());
        let escape = || press(Key::Named(Named::Escape), Modifiers::empty());
        let empty = KeyState {
            editing: false,
            empty: true,
            ..KeyState::default()
        };
        let edit_last = Some(Binding::Custom(Message::Composer(ComposerMsg::EditLast)));
        assert_eq!(composer_keys(up(), empty), edit_last);
        assert_ne!(
            composer_keys(up(), KeyState::default()),
            edit_last,
            "Up in written text moves the caret"
        );
        assert_ne!(
            composer_keys(
                up(),
                KeyState {
                    editing: true,
                    empty: true,
                    ..KeyState::default()
                }
            ),
            edit_last,
            "Up while editing starts another edit"
        );
        assert_ne!(
            composer_keys(press(Key::Named(Named::ArrowUp), Modifiers::SHIFT), empty),
            edit_last,
            "Shift+Up edits"
        );
        assert_eq!(
            composer_keys(
                escape(),
                KeyState {
                    editing: true,
                    empty: false,
                    ..KeyState::default()
                }
            ),
            Some(Binding::Custom(Message::Composer(ComposerMsg::CancelEdit)))
        );
        assert_ne!(
            composer_keys(escape(), empty),
            Some(Binding::Custom(Message::Composer(ComposerMsg::CancelEdit))),
            "Escape with no edit cancels one"
        );
    }

    #[test]
    fn the_preview_keeps_sixty_characters() {
        assert_eq!(&*preview("short"), "short");
        let long = "é".repeat(61);
        assert_eq!(&*preview(&long), format!("{}…", "é".repeat(60)));
        assert_eq!(&*preview(&"a".repeat(60)), "a".repeat(60));
    }
}
