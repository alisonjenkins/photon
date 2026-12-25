//! The thread that has a window of its own: moving it there, answering in it, and closing it.

use iced::Element;
use iced::Subscription;
use iced::Task;
use iced::widget::operation;
use iced::window;
use photon_api::EventId;
use photon_api::PhotonCore;
use std::sync::Arc;

use super::Held;
use super::Message;
use super::Shell;
use super::emoji_suggestions::types_colon;
use super::receipts;
use crate::composer::ComposerMsg;
use crate::send_files::At;
use crate::send_files::SendFilesMsg;
use crate::thread_window::FIELD_ID;
use crate::thread_window::NO_COMMANDS;
use crate::thread_window::ThreadWindowMsg;
use crate::thread_window::settings;
use crate::timeline::TimelineMsg;
use crate::timeline::TimelineRequest;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn thread_window(&mut self, message: ThreadWindowMsg) -> Task<Message> {
        match message {
            ThreadWindowMsg::Open => self.move_thread(),
            ThreadWindowMsg::Opened => operation::focus(FIELD_ID),
            ThreadWindowMsg::Composer(message) => self.write_in_window(message),
            ThreadWindowMsg::Emoji(message) => self.pick_emoji_in_window(message),
            ThreadWindowMsg::InMain(message) => {
                let opened = self.update(*message);
                Task::batch([opened, self.show_main()])
            }
            ThreadWindowMsg::Mention(message) => self.pick_mention_in_window(message),
            ThreadWindowMsg::Reaction(message) => self.pick_emoji(At::Thread, message),
            ThreadWindowMsg::SendFiles(message) => self.send_files(At::Thread, message),
            ThreadWindowMsg::Suggestion(key) => self.suggestion_in_window(key),
            ThreadWindowMsg::Timeline(message) => self.act_in_window(message),
        }
    }

    /// Move the open thread to its own window, in place of the thread there.
    fn move_thread(&mut self) -> Task<Message> {
        if !self.core.keep_thread() {
            tracing::debug!("no thread to move to a window");
            return Task::none();
        }
        self.refresh();
        let pictures = self.load_pictures();
        if let Some(id) = self.gui.thread_window.id() {
            return Task::batch([pictures, point_out(id)]);
        }
        let (id, open) = window::open(settings());
        self.gui.thread_window.opened(id);
        tracing::info!("the thread opens in its own window");
        let opened = open.map(|_| Message::ThreadWindow(ThreadWindowMsg::Opened));
        Task::batch([pictures, opened])
    }

    /// Bring the thread's window up, when it shows the thread at `root`: `None` when it does
    /// not.
    pub(super) fn raise_thread(&self, root: &EventId) -> Option<Task<Message>> {
        let id = self.gui.thread_window.id()?;
        let kept = self.core.kept_thread().snapshot();
        (kept.root.as_ref() == Some(root)).then(|| point_out(id))
    }

    /// Close window `id` and let its thread go, if it is the thread's: `None` when it is not.
    pub(super) fn close_thread_window(&mut self, id: window::Id) -> Option<Task<Message>> {
        if self.gui.thread_window.id() != Some(id) {
            return None;
        }
        tracing::info!("the thread's window closes");
        self.gui.thread_window.closed();
        self.gui.thread_window.files.close();
        self.core.let_go_of_thread();
        self.refresh();
        Some(window::close(id))
    }

    /// Close the window once its thread is gone: its room was left, or the account signed out.
    pub(super) fn close_dead_thread_window(&mut self) -> Task<Message> {
        if self.core.kept_thread().snapshot().root.is_some() {
            return Task::none();
        }
        let dead = self.gui.thread_window.id();
        dead.and_then(|id| self.close_thread_window(id))
            .unwrap_or_else(Task::none)
    }

    fn write_in_window(&mut self, message: ComposerMsg) -> Task<Message> {
        match message {
            ComposerMsg::Edit(action) => {
                let draft = self.gui.thread_window.composer.draft().cloned();
                if draft.is_some_and(|draft| self.long_paste(At::Thread, &draft, &action)) {
                    return Task::none();
                }
                let typed_colon = types_colon(&action);
                let edits = self.gui.thread_window.composer.perform(action);
                self.edit_thread_draft(edits);
                if typed_colon {
                    self.finish_emoji_in_window();
                }
                self.suggest_in_window()
            }
            ComposerMsg::Send => self.send_from_window(),
            ComposerMsg::Sent {
                draft,
                text,
                attached,
                result,
                ..
            } => {
                match &result {
                    Ok(()) => {
                        // Cleared only when nothing was written since it went.
                        if *self.core.draft(&draft).text == *text {
                            self.core.clear_draft(&draft);
                        }
                        if attached {
                            self.core.discard_attachment(&draft);
                        }
                    }
                    Err(error) => tracing::warn!(%error, "message not sent"),
                }
                let composer = &mut self.gui.thread_window.composer;
                composer.sent(result);
                composer.follow(&draft, || self.core.draft(&draft));
                self.gui.composer.follow(&draft, || self.core.draft(&draft));
                self.drafts_changed = true;
                self.suggest_in_window()
            }
            ComposerMsg::Attach => self.choose_file(At::Thread),
            ComposerMsg::Paste => self.paste(At::Thread),
            ComposerMsg::Pasted(pasted) => self.pasted(At::Thread, pasted),
            ComposerMsg::PasteAsText => self.paste_as_text(At::Thread),
            ComposerMsg::RemoveAttachment => {
                self.remove_attachment(At::Thread);
                Task::none()
            }
            ComposerMsg::EditLast => self.edit_last(At::Thread),
            ComposerMsg::CancelEdit => self.cancel_edit(At::Thread),
            ComposerMsg::Edited {
                draft,
                text,
                event,
                result,
            } => self.edited(At::Thread, &draft, &text, &event, result),
            // The rest is done in the main window.
            _ => Task::none(),
        }
    }

    /// Hand `edits` of the window's draft to the core, and show them in the main window too
    /// when it has the same thread open.
    pub(super) fn edit_thread_draft(&mut self, edits: Vec<photon_api::drafts::DraftEdit>) {
        let composer = &mut self.gui.thread_window.composer;
        let Some(draft) = composer.draft().cloned() else {
            return;
        };
        for edit in edits {
            if let Err(error) = self.core.edit_draft(&draft, edit) {
                tracing::warn!(%error, "edit refused; showing the draft again");
                composer.follow(&draft, || self.core.draft(&draft));
                break;
            }
        }
        self.gui.composer.follow(&draft, || self.core.draft(&draft));
        self.drafts_changed = true;
    }

    fn send_from_window(&mut self) -> Task<Message> {
        if let Some(editing) = self.gui.thread_window.composer.editing().cloned() {
            return self.send_edit(At::Thread, editing);
        }
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let composer = &mut self.gui.thread_window.composer;
        let Some(draft) = composer.draft().cloned() else {
            return Task::none();
        };
        if self.core.read_command(&draft).is_some() {
            composer.fail(NO_COMMANDS.to_owned());
            return Task::none();
        }
        let Some(outgoing) = self.core.outgoing(&draft) else {
            return Task::none();
        };
        let attached = outgoing.file.is_some();
        tracing::info!(attached, "answering in the thread's window");
        composer.sending();
        let text = self.core.draft(&draft).text;
        let file = outgoing
            .file
            .map(|file| self.core.send_file_to_kept_thread(session, file));
        let message = outgoing
            .message
            .map(|message| self.core.send_to_kept_thread(session, message));
        let sending = async move {
            if let Some(file) = file {
                file.await.map_err(|failed| failed.to_string())?;
            }
            if let Some(message) = message {
                message.await.map_err(|error| error.to_string())?;
            }
            Ok(())
        };
        Task::perform(sending, move |result| {
            Message::ThreadWindow(ThreadWindowMsg::Composer(ComposerMsg::Sent {
                draft: draft.clone(),
                text: Arc::clone(&text),
                reply: None,
                attached,
                result,
            }))
        })
    }

    /// What is pressed on one of the window's messages.
    fn act_in_window(&mut self, message: TimelineMsg) -> Task<Message> {
        let timeline = &mut self.gui.thread_window.timeline;
        let played = timeline.playing();
        match timeline.update(message) {
            Some(TimelineRequest::Edit { event, body, cap }) => {
                self.start_edit(At::Thread, event, &body, cap)
            }
            Some(TimelineRequest::PickEmoji { event }) => {
                self.open_emoji_picker(At::Thread, event)
            }
            Some(request) => self.timeline_request(request),
            // The pointer came to an animated picture, or left it.
            None if self.gui.thread_window.timeline.playing() != played => self.load_pictures(),
            None => Task::none(),
        }
    }

    /// Bring the main window up, for the card that opened in it.
    fn show_main(&mut self) -> Task<Message> {
        let main = self.main_window();
        main.map_or_else(|| self.bring_back(), point_out)
    }

    /// Escape in the window closes its card. The field ends an edit by itself.
    pub(super) fn escape_in_window(&mut self) -> Task<Message> {
        let window = &mut self.gui.thread_window;
        if window.timeline.is_deleting() {
            self.act_in_window(TimelineMsg::CancelDelete)
        } else if window.reactions.is_open() {
            window.reactions.close();
            Task::none()
        } else {
            self.send_files(At::Thread, SendFilesMsg::Cancel)
        }
    }

    pub(super) fn thread_window_view(&self) -> Element<'_, Message> {
        self.over_background(self.gui.thread_window_view())
    }

    /// The focus coming to Photon or leaving it. The thread's own window does not count: the
    /// open room, which is what the focus marks as read, is in the main one.
    pub(super) fn focus_changes(&self) -> Subscription<Message> {
        iced::event::listen_with(receipts::window_focus)
            .with(self.gui.thread_window.id())
            .filter_map(|(threads, (window, focused))| {
                (threads != Some(window)).then_some(Message::WindowFocused(focused))
            })
    }
}

/// Bring window `id` up. A Wayland window may not take the focus by itself, so the desktop is
/// asked to point it out too.
fn point_out(id: window::Id) -> Task<Message> {
    window::minimize(id, false)
        .chain(window::gain_focus(id))
        .chain(window::request_user_attention(
            id,
            Some(window::UserAttention::Informational),
        ))
}
