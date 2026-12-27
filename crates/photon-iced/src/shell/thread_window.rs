//! The thread and the room that have a window of their own: moving them there, writing in it, and
//! closing it. What only the room's does is in [`room_window`](super::room_window).

use iced::Element;
use iced::Task;
use iced::widget::operation;
use iced::window;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_text::tr;
use std::sync::Arc;

use super::Held;
use super::Message;
use super::Shell;
use super::emoji_suggestions::types_colon;
use super::text_shortcuts::ends_a_word;
use crate::composer::ComposerMsg;
use crate::send_files::At;
use crate::send_files::SendFilesMsg;
use crate::thread_window::NO_COMMANDS;
use crate::thread_window::OwnWindow;
use crate::thread_window::ThreadWindowMsg;
use crate::thread_window::settings;
use crate::timeline::TimelineMsg;
use crate::timeline::TimelineRequest;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn own_window(&mut self, which: OwnWindow, message: ThreadWindowMsg) -> Task<Message> {
        match message {
            ThreadWindowMsg::GoTo(event) => self.go_to_in_main(which, &event),
            ThreadWindowMsg::Open => self.move_to_window(which),
            ThreadWindowMsg::Opened => operation::focus(which.field_id()),
            ThreadWindowMsg::Composer(message) => self.write_in_window(which, message),
            ThreadWindowMsg::Emoji(message) => self.pick_emoji_in_window(which, message),
            ThreadWindowMsg::InMain(message) => {
                let opened = self.update(*message);
                Task::batch([opened, self.show_main()])
            }
            ThreadWindowMsg::Mention(message) => self.pick_mention_in_window(which, message),
            ThreadWindowMsg::Reaction(message) => self.pick_emoji(At::Window(which), message),
            ThreadWindowMsg::SendFiles(message) => self.send_files(At::Window(which), message),
            ThreadWindowMsg::Suggestion(key) => self.suggestion_in_window(which, key),
            ThreadWindowMsg::Timeline(message) => self.act_in_window(which, message),
        }
    }

    /// Move the open thread or room to its own window, in place of the one there.
    fn move_to_window(&mut self, which: OwnWindow) -> Task<Message> {
        let moved = match which {
            OwnWindow::Room => self.core.keep_open_room(),
            OwnWindow::Thread => self.core.keep_thread(),
        };
        if !moved {
            tracing::debug!(?which, "nothing to move to a window");
            return Task::none();
        }
        let away = match which {
            OwnWindow::Room => self.take_room_away(),
            OwnWindow::Thread => Task::none(),
        };
        self.refresh();
        let pictures = Task::batch([away, self.load_pictures()]);
        if let Some(id) = self.gui.own_window_ref(which).id() {
            return Task::batch([pictures, point_out(id)]);
        }
        let (id, open) = window::open(settings());
        self.gui.own_window(which).opened(id);
        tracing::info!(?which, "it opens in its own window");
        let opened = open.map(move |_| which.message(ThreadWindowMsg::Opened));
        Task::batch([pictures, opened])
    }

    /// Bring the thread's window up, when it shows the thread at `root`: `None` when it does
    /// not.
    pub(super) fn raise_thread(&self, root: &EventId) -> Option<Task<Message>> {
        let id = self.gui.thread_window.id()?;
        let kept = self.core.kept_thread().snapshot();
        (kept.root.as_ref() == Some(root)).then(|| point_out(id))
    }

    /// Close window `id` and let go of what it shows, if it is a thread's or a room's own: `None`
    /// when it is not.
    pub(super) fn close_own_window(&mut self, id: window::Id) -> Option<Task<Message>> {
        let which = self.gui.own_window_of(id)?;
        tracing::info!(?which, "a window of its own closes");
        let window = self.gui.own_window(which);
        window.closed();
        window.files.close();
        match which {
            OwnWindow::Room => self.core.let_go_of_room(),
            OwnWindow::Thread => self.core.let_go_of_thread(),
        }
        self.refresh();
        Some(window::close(id))
    }

    /// Close each window whose thread or room is gone: it was left, or the account signed out.
    pub(super) fn close_dead_own_windows(&mut self) -> Task<Message> {
        let room = self.core.kept_room().snapshot().room.is_none();
        let thread = self.core.kept_thread().snapshot().root.is_none();
        let dead = [(OwnWindow::Room, room), (OwnWindow::Thread, thread)];
        Task::batch(dead.into_iter().filter(|&(_, dead)| dead).filter_map(|(which, _)| {
            let id = self.gui.own_window_ref(which).id()?;
            self.close_own_window(id)
        }))
    }

    fn write_in_window(&mut self, which: OwnWindow, message: ComposerMsg) -> Task<Message> {
        match message {
            ComposerMsg::Edit(action) => {
                let draft = self.gui.own_window(which).composer.draft().cloned();
                if draft.is_some_and(|draft| self.long_paste(At::Window(which), &draft, &action)) {
                    return Task::none();
                }
                let typed_colon = types_colon(&action);
                let word_ends = ends_a_word(&action);
                let edits = self.gui.own_window(which).composer.perform(action);
                self.edit_window_draft(which, edits);
                if typed_colon {
                    self.finish_emoji_in_window(which);
                }
                if word_ends {
                    self.write_in_full_in_window(which);
                }
                self.after_writing(which)
            }
            ComposerMsg::Send => self.send_from_window(which),
            ComposerMsg::Sent {
                draft,
                text,
                reply,
                attached,
                result,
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
                        if let Some(answered) = &reply {
                            self.core.reply_sent(&draft, answered);
                            self.show_reply_of(&draft);
                        }
                    }
                    Err(error) => tracing::warn!(%error, "message not sent"),
                }
                self.composer_at(At::Window(which)).sent(result);
                self.show_everywhere(&draft);
                self.drafts_changed = true;
                self.after_writing(which)
            }
            ComposerMsg::Attach => self.choose_file(At::Window(which)),
            ComposerMsg::Emoji => self.open_emoji_card(At::Window(which)),
            ComposerMsg::Paste => self.paste(At::Window(which)),
            ComposerMsg::Pasted(pasted) => self.pasted(At::Window(which), pasted),
            ComposerMsg::PasteAsText => self.paste_as_text(At::Window(which)),
            ComposerMsg::RemoveAttachment => {
                self.remove_attachment(At::Window(which));
                Task::none()
            }
            ComposerMsg::EditLast => self.edit_last(At::Window(which)),
            ComposerMsg::CancelEdit => self.cancel_edit(At::Window(which)),
            ComposerMsg::Edited {
                draft,
                text,
                event,
                result,
            } => self.edited(At::Window(which), &draft, &text, &event, result),
            ComposerMsg::CancelReply => {
                if let Some(draft) = self.composer_at(At::Window(which)).draft().cloned() {
                    self.core.cancel_reply(&draft);
                    self.show_reply_of(&draft);
                    self.drafts_changed = true;
                }
                Task::none()
            }
            // The rest is done in the main window.
            _ => Task::none(),
        }
    }

    /// Hand `edits` of the window's draft to the core, and show them in the main window too
    /// when it has the same thread open.
    pub(super) fn edit_window_draft(&mut self, which: OwnWindow, edits: Vec<photon_api::drafts::DraftEdit>) {
        let composer = &mut self.gui.own_window(which).composer;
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
        self.show_everywhere(&draft);
        self.drafts_changed = true;
    }

    fn send_from_window(&mut self, which: OwnWindow) -> Task<Message> {
        if let Some(editing) = self.gui.own_window(which).composer.editing().cloned() {
            return self.send_edit(At::Window(which), editing);
        }
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let composer = &mut self.gui.own_window(which).composer;
        let Some(draft) = composer.draft().cloned() else {
            return Task::none();
        };
        if self.core.read_command(&draft).is_some() {
            composer.fail(tr(NO_COMMANDS).to_owned());
            return Task::none();
        }
        let Some(outgoing) = self.core.outgoing(&draft) else {
            return Task::none();
        };
        let attached = outgoing.file.is_some();
        tracing::info!(attached, "sending from a window of its own");
        composer.sending();
        let text = self.core.draft(&draft).text;
        let reply = match (&outgoing.message, &outgoing.file) {
            (Some(message), _) => message.in_reply_to.clone(),
            (None, Some(file)) => file.in_reply_to.clone(),
            (None, None) => None,
        };
        let file = outgoing.file.map(|file| match which {
            OwnWindow::Room => self.core.send_file_to_kept_room(session, file),
            OwnWindow::Thread => self.core.send_file_to_kept_thread(session, file),
        });
        let message = outgoing.message.map(|message| match which {
            OwnWindow::Room => self.core.send_to_kept_room(session, message),
            OwnWindow::Thread => self.core.send_to_kept_thread(session, message),
        });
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
            which.message(ThreadWindowMsg::Composer(ComposerMsg::Sent {
                draft: draft.clone(),
                text: Arc::clone(&text),
                reply: reply.clone(),
                attached,
                result,
            }))
        })
    }

    /// What is pressed on one of the window's messages.
    pub(super) fn act_in_window(&mut self, which: OwnWindow, message: TimelineMsg) -> Task<Message> {
        let timeline = &mut self.gui.own_window(which).timeline;
        let played = timeline.playing();
        match timeline.update(message) {
            Some(TimelineRequest::Edit { event, body, cap }) => {
                self.start_edit(At::Window(which), event, &body, cap)
            }
            Some(TimelineRequest::PickEmoji { event }) => {
                self.open_emoji_picker(At::Window(which), event)
            }
            Some(request) if which == OwnWindow::Room => self.room_window_request(request),
            Some(request) => self.timeline_request(request),
            // The pointer came to an animated picture, or left it.
            None if self.gui.own_window_ref(which).timeline.playing() != played => self.load_pictures(),
            None => Task::none(),
        }
    }

    /// Bring the main window up, for the card that opened in it.
    pub(super) fn show_main(&mut self) -> Task<Message> {
        let main = self.main_window();
        main.map_or_else(|| self.bring_back(), point_out)
    }

    /// Escape in the window closes its card. The field ends an edit by itself.
    pub(super) fn escape_in_window(&mut self, which: OwnWindow) -> Task<Message> {
        let window = self.gui.own_window(which);
        if window.timeline.is_deleting() {
            self.act_in_window(which, TimelineMsg::CancelDelete)
        } else if window.reactions.is_open() {
            window.reactions.close();
            Task::none()
        } else if window.timeline.close_menu() {
            Task::none()
        } else {
            self.send_files(At::Window(which), SendFilesMsg::Cancel)
        }
    }

    pub(super) fn own_window_view(&self, which: OwnWindow) -> Element<'_, Message> {
        self.over_background(self.gui.own_window_view(which))
    }
}

/// Bring window `id` up. A Wayland window may not take the focus by itself, so the desktop is
/// asked to point it out too.
pub(super) fn point_out(id: window::Id) -> Task<Message> {
    window::minimize(id, false)
        .chain(window::gain_focus(id))
        .chain(window::request_user_attention(
            id,
            Some(window::UserAttention::Informational),
        ))
}
