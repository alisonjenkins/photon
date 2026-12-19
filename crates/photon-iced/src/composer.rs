//! The composer: the field under the timeline where a message is written and sent.
//!
//! The core owns the text, one draft per room and thread
//! ([`DraftsApi`](photon_api::drafts::DraftsApi)); the iced `text_editor` here is only the
//! editor that draws the text and takes the keys. Every change the user makes goes to the core
//! as the smallest [`DraftEdit`]s that turn the old text into the new, so a mention outside the
//! change keeps its place. A draft the core changed, or another draft the field was pointed
//! at, goes back into the editor with [`ComposerView::show_draft`].
//!
//! Enter sends; Shift+Enter starts a new line; Tab and Shift+Tab leave the field.
//!
//! Editing a sent message puts its text in the field, and the next send replaces it. Up in an
//! empty field edits this account's last message, as in Discord, Slack and Element; Escape,
//! or the pill's Cancel edit, drops the edit and empties the field.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::keyboard::{Key, key::Named};
use iced::widget::text_editor::{self, Action, Binding, Content, Edit, KeyPress};
use iced::widget::{button, column, row, text};
use iced::{Element, Length};
use photon_api::capabilities::CanEdit;
use photon_api::drafts::{DraftEdit, DraftVm, MentionPick, MentionSpan};
use photon_api::frontend::ComposerView;
use photon_api::timeline::{EditFailed, OutgoingMessage, TimelineError};
use photon_api::{DraftId, EventId};

use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// What the composer reacts to.
#[derive(Debug, Clone, PartialEq)]
pub enum ComposerMsg {
    /// A key, click or paste in the editor.
    Edit(Action),
    /// Enter: send what is written.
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
    /// ends only when it was sent.
    Sent {
        draft: DraftId,
        text: Arc<str>,
        reply: Option<EventId>,
        result: Result<(), TimelineError>,
    },
}

/// The message a draft answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub event: EventId,
    /// Who sent it, for "Replying to …".
    pub sender: Arc<str>,
}

/// The sent message the next send replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editing {
    pub event: EventId,
    pub cap: CanEdit,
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyState {
    /// A sent message is being edited, so Escape drops the edit.
    pub editing: bool,
    /// The field is empty, so Up edits the last message.
    pub empty: bool,
}

/// The id iced knows the composer's field by, so a reply can move the focus there.
pub const FIELD_ID: &str = "composer.field";

/// The composer as the iced GUI draws it.
#[derive(Default)]
pub struct ComposerArea {
    editor: Content,
    /// The draft the editor shows; `None` before a room is open.
    draft: Option<DraftId>,
    /// The drafts the core last showed, by id.
    shown: HashMap<DraftId, DraftVm>,
    /// Why the last send failed, until the next one succeeds.
    notice: Option<String>,
    /// Whether a send is on its way.
    sending: bool,
    /// The message each draft answers, if it answers one.
    replies: HashMap<DraftId, Reply>,
    /// The message being edited, with the draft the edit was started in.
    editing: Option<(DraftId, Editing)>,
    typing: TypingNotice,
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
    /// Show draft `id`, which holds `draft`, with the caret at its end. The draft shown before
    /// stays with the core.
    pub fn point_at(&mut self, id: &DraftId, draft: &DraftVm) {
        if self.draft.as_ref() == Some(id) {
            return;
        }
        self.draft = Some(id.clone());
        self.notice = None;
        // An edit belongs to the room it was started in; the text stays in that draft.
        self.editing = None;
        self.show_draft(id, draft);
        self.load(&draft.text, draft.text.len());
    }

    /// The draft the editor shows.
    #[must_use]
    pub const fn draft(&self) -> Option<&DraftId> {
        self.draft.as_ref()
    }

    /// Make the shown draft answer `reply`, in place of any message it answered.
    pub fn reply_to(&mut self, reply: Reply) {
        if let Some(draft) = &self.draft {
            self.replies.insert(draft.clone(), reply);
            // A reply leaves the edited message behind; the text stays.
            self.editing = None;
        }
    }

    /// The message the shown draft answers.
    #[must_use]
    pub fn reply(&self) -> Option<&Reply> {
        self.draft
            .as_ref()
            .and_then(|draft| self.replies.get(draft))
    }

    /// Stop answering a message in the shown draft.
    pub fn cancel_reply(&mut self) {
        if let Some(draft) = &self.draft {
            self.replies.remove(draft);
        }
    }

    /// `draft` was sent answering `sent`: that reply is done, unless another took its place.
    pub fn reply_sent(&mut self, draft: &DraftId, sent: Option<&EventId>) {
        if self.replies.get(draft).map(|reply| &reply.event) == sent {
            self.replies.remove(draft);
        }
    }

    /// Start editing a sent message: its text, `body`, goes in the field with the caret at
    /// its end, in place of anything written. Returns the edits that bring the draft to it.
    pub fn start_edit(&mut self, editing: Editing, body: &str) -> Vec<DraftEdit> {
        let Some(draft) = self.draft.clone() else {
            return Vec::new();
        };
        self.replies.remove(&draft);
        self.editing = Some((draft, editing));
        let before = self.editor.text();
        self.load(body, body.len());
        diff(&before, body)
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

    /// What the composer's keys depend on now.
    #[must_use]
    pub fn key_state(&self) -> KeyState {
        KeyState {
            editing: self.editing().is_some(),
            empty: self.editor.text().is_empty(),
        }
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
        byte_at(&self.editor.text(), position.line, position.column)
    }

    /// Apply `action` to the editor and return the edits that bring the draft to the new text.
    pub fn perform(&mut self, action: Action) -> Vec<DraftEdit> {
        let before = self.editor.text();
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

    /// A send started.
    pub const fn sending(&mut self) {
        self.sending = true;
    }

    /// A send or an edit ended, with `result`.
    pub fn sent(&mut self, result: Result<(), impl fmt::Display>) {
        self.sending = false;
        self.notice = result.err().map(|error| error.to_string());
    }

    /// Whether the room should be told this account is typing now, given the editor's text:
    /// `Some(true)` to start or keep a notice going, `Some(false)` to end it.
    pub fn typing_due(&mut self, now: Instant) -> Option<bool> {
        let typing = !self.editor.text().trim().is_empty();
        self.typing.due(typing, now)
    }

    /// Forget the typing notice sent, for a newly opened room.
    pub fn typing_restart(&mut self) {
        self.typing = TypingNotice::default();
    }

    /// Put `text` in the editor with the caret at byte `caret`.
    fn load(&mut self, text: &str, caret: usize) {
        self.editor = Content::with_text(text);
        let (line, column) = line_and_column(text, caret);
        self.editor.move_to(text_editor::Cursor {
            position: text_editor::Position { line, column },
            selection: None,
        });
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        if self.draft.is_none() {
            return column![].into();
        }
        let editor = iced::widget::text_editor(&self.editor)
            .placeholder("Write a message")
            .on_action(|action| Message::Composer(ComposerMsg::Edit(action)))
            .key_binding({
                let state = self.key_state();
                move |press| composer_keys(press, state)
            })
            .id(FIELD_ID)
            .height(Length::Shrink);
        let mut lines = column![].spacing(4);
        if let Some(editing) = self.editing() {
            let cancel = Message::Composer(ComposerMsg::CancelEdit);
            lines = lines.push(
                row![
                    text(format!("Editing: {}", editing.preview)).size(12),
                    focusable_button(text("Cancel edit").size(12), cancel).style(button::text)
                ]
                .spacing(8),
            );
        }
        if let Some(reply) = self.reply() {
            let cancel = Message::Composer(ComposerMsg::CancelReply);
            lines = lines.push(
                row![
                    text(format!("Replying to {}", reply.sender)).size(12),
                    focusable_button(text("Cancel reply").size(12), cancel).style(button::text)
                ]
                .spacing(8),
            );
        }
        let mut lines = lines.push(editor);
        if self.sending {
            lines = lines.push(text("Sending…").size(12));
        } else if let Some(notice) = &self.notice {
            lines = lines.push(text(notice.clone()).size(12));
        }
        lines.into()
    }
}

/// The composer's keys, given what they depend on.
///
/// Enter sends, Shift+Enter breaks the line, Up in an empty field edits the last message,
/// Escape drops an edit, and everything else is the editor's usual binding. Tab is left to the
/// shell, which moves the focus.
#[must_use]
// text_editor::key_binding hands the key press by value.
#[allow(clippy::needless_pass_by_value)]
pub fn composer_keys(press: KeyPress, state: KeyState) -> Option<Binding<Message>> {
    if !matches!(press.status, text_editor::Status::Focused { .. }) {
        return None;
    }
    let bare = press.modifiers.is_empty();
    match press.key.as_ref() {
        // Shift+Enter, like any other Enter, breaks the line in the editor's own binding.
        Key::Named(Named::Enter) if bare => {
            Some(Binding::Custom(Message::Composer(ComposerMsg::Send)))
        }
        Key::Named(Named::ArrowUp) if bare && state.empty && !state.editing => {
            Some(Binding::Custom(Message::Composer(ComposerMsg::EditLast)))
        }
        Key::Named(Named::Escape) if state.editing => {
            Some(Binding::Custom(Message::Composer(ComposerMsg::CancelEdit)))
        }
        // Tab inserts nothing there, so it reaches the shell, which moves the focus.
        _ => Binding::from_key_press(press),
    }
}

/// The message to send for draft text `text`: blank space round it removed, with the
/// mentions that lie inside what is left moved to match. `None` when nothing is left.
#[must_use]
pub fn outgoing(text: &str, mentions: Vec<MentionSpan>) -> Option<OutgoingMessage> {
    let body = text.trim();
    if body.is_empty() {
        return None;
    }
    let offset = text.len().saturating_sub(text.trim_start().len());
    let end = offset.saturating_add(body.len());
    let mentions = mentions
        .into_iter()
        .filter(|span| span.start >= offset && span.end <= end)
        .map(|span| MentionSpan {
            start: span.start.saturating_sub(offset),
            end: span.end.saturating_sub(offset),
            target: span.target,
        })
        .collect();
    Some(OutgoingMessage {
        body: body.to_owned(),
        mentions,
        ..OutgoingMessage::default()
    })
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

/// How often a "still typing" notice goes out while typing goes on. The server ends a notice
/// 4 s after the last one.
pub const TYPING_RESEND: Duration = Duration::from_secs(3);

/// What the composer last told the room about typing.
#[derive(Debug, Default, Clone, Copy)]
struct TypingNotice {
    typing: bool,
    at: Option<Instant>,
}

impl TypingNotice {
    /// The notice to send now that the field holds text (`typing`) or not.
    fn due(&mut self, typing: bool, now: Instant) -> Option<bool> {
        if typing {
            let fresh = self
                .at
                .is_some_and(|at| now.saturating_duration_since(at) < TYPING_RESEND);
            if self.typing && fresh {
                return None;
            }
            self.at = Some(now);
        } else if !self.typing {
            return None;
        }
        self.typing = typing;
        Some(typing)
    }
}

#[cfg(test)]
mod tests {
    use iced::keyboard::Modifiers;
    use iced::keyboard::key::Physical;
    use photon_api::UserId;

    use super::*;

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

    #[test]
    fn the_message_sent_is_trimmed_and_its_mentions_move_with_it() {
        let bob = UserId::new("@bob:example.org");
        let span = |start, end| MentionSpan {
            start,
            end,
            target: photon_api::drafts::MentionTarget::User(bob.clone()),
        };
        assert_eq!(
            outgoing("  hi Bob \n", vec![span(5, 8), span(0, 1)]),
            Some(OutgoingMessage {
                body: "hi Bob".to_owned(),
                thread_root: None,
                in_reply_to: None,
                mentions: vec![span(3, 6)],
            }),
            "trimmed, and a span in the blank space is dropped"
        );
        assert!(
            outgoing(" \n ", Vec::new()).is_none(),
            "blank text sends nothing"
        );
    }

    fn press(key: Key, modifiers: Modifiers) -> KeyPress {
        KeyPress {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            modifiers,
            text: None,
            status: text_editor::Status::Focused { is_hovered: false },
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
                press(Key::Named(Named::Enter), Modifiers::CTRL),
                KeyState::default()
            ),
            Some(Binding::Enter),
            "only a bare Enter sends"
        );
    }

    #[test]
    fn a_typing_notice_starts_is_kept_alive_and_ends() {
        let start = Instant::now();
        let mut notice = TypingNotice::default();
        assert_eq!(
            notice.due(false, start),
            None,
            "an empty field says nothing"
        );
        assert_eq!(notice.due(true, start), Some(true));
        assert_eq!(notice.due(true, start + Duration::from_secs(1)), None);
        assert_eq!(notice.due(true, start + TYPING_RESEND), Some(true));
        assert_eq!(notice.due(false, start + TYPING_RESEND), Some(false));
        assert_eq!(notice.due(false, start + TYPING_RESEND), None);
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
        let shows =
            |area: &ComposerArea, text: &str| iced_test::simulator(area.view()).find(text).is_ok();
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
    fn a_new_room_starts_its_typing_notice_afresh() {
        let now = Instant::now();
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        let _ = area.insert_at_caret("hi");
        assert_eq!(area.typing_due(now), Some(true));
        assert_eq!(area.typing_due(now), None);
        area.typing_restart();
        assert_eq!(
            area.typing_due(now),
            Some(true),
            "the new room was never told"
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

    fn reply(event: &str) -> Reply {
        Reply {
            event: EventId::new(event),
            sender: Arc::from("Bob"),
        }
    }

    #[test]
    fn each_draft_keeps_its_own_reply_until_it_is_sent_or_cancelled() {
        let (room, other) = (DraftId::SignInHomeserver, DraftId::StartDmUser);
        let mut area = ComposerArea::default();
        area.point_at(&room, &DraftVm::default());
        area.reply_to(reply("$a"));
        area.point_at(&other, &DraftVm::default());
        assert_eq!(area.reply(), None, "the reply followed to another draft");
        area.point_at(&room, &DraftVm::default());
        assert_eq!(area.reply(), Some(&reply("$a")));

        area.reply_sent(&room, Some(&EventId::new("$b")));
        assert_eq!(
            area.reply(),
            Some(&reply("$a")),
            "another reply's send ended this one"
        );
        area.reply_sent(&room, Some(&EventId::new("$a")));
        assert_eq!(area.reply(), None);

        area.reply_to(reply("$c"));
        area.cancel_reply();
        assert_eq!(area.reply(), None);
    }

    #[test]
    fn the_reply_is_named_above_the_field_with_a_way_to_cancel_it() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        area.reply_to(reply("$a"));
        let mut ui = iced_test::simulator(area.view());
        assert!(ui.find("Replying to Bob").is_ok(), "the reply is not named");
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
            position: text_editor::Position { line: 0, column: 1 },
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
        area.reply_to(reply("$b"));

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
            area.key_state(),
            KeyState {
                editing: true,
                empty: false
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
        area.reply_to(reply("$b"));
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
    fn the_edit_is_named_above_the_field_with_a_way_to_cancel_it() {
        let mut area = ComposerArea::default();
        area.point_at(&DraftId::SignInHomeserver, &DraftVm::default());
        let _ = area.start_edit(editing("$a"), "lunch at 12?");
        let mut ui = iced_test::simulator(area.view());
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
    fn up_in_an_empty_field_edits_the_last_message_and_escape_drops_an_edit() {
        let up = || press(Key::Named(Named::ArrowUp), Modifiers::empty());
        let escape = || press(Key::Named(Named::Escape), Modifiers::empty());
        let empty = KeyState {
            editing: false,
            empty: true,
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
                    empty: true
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
                    empty: false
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
