//! Commands typed in the composer: offering them, and doing them in place of sending.

use iced::Task;
use photon_api::DraftId;
use photon_api::PhotonCore;
use photon_api::commands::CommandAct;
use photon_api::commands::CommandRead;
use photon_text::tr;

use super::Message;
use super::Shell;
use crate::commands::CommandMsg;
use crate::composer;
use crate::leave::LeaveMsg;
use crate::moderation::ModerationMsg;
use crate::room_info::RoomInfoMsg;

/// What the shell says when a bot's command is pressed while a message is being written.
pub const COMPOSER_IN_USE: &str = "Send or clear what you are writing, then press the command.";

impl<C: PhotonCore> Shell<C> {
    /// The composer's text or caret changed: offer the commands the word typed there starts.
    pub(super) fn suggest_commands(&mut self) {
        let composer = self.gui.composer_area();
        let Some(draft) = composer.draft().cloned() else {
            return;
        };
        // An edited message stays a message.
        let list = if composer.editing().is_some() {
            None
        } else {
            self.core.suggest_commands(&draft, composer.caret())
        };
        self.gui.commands.show(&draft, list);
    }

    /// Act on the list or the line under it.
    pub(super) fn command(&mut self, message: CommandMsg) -> Task<Message> {
        if message == CommandMsg::SendAnyway {
            return self.send_written();
        }
        let Some((draft, end, text)) = self.gui.commands.update(message) else {
            return Task::none();
        };
        if self.gui.composer_area().draft() != Some(&draft) {
            tracing::warn!("command pick dropped: the composer shows another draft");
            return Task::none();
        }
        let edits = self.gui.composer_area().replace(0, end, &text);
        self.apply_draft_edits(edits);
        let caret = self.gui.composer_area().caret();
        Task::batch([
            // A click on a row took the focus; writing goes on in the field.
            iced::widget::operation::focus(composer::FIELD_ID),
            self.mention_caret(draft, caret),
        ])
    }

    /// Put a bot's `command` in the composer, for the user to finish and send. It takes the place
    /// of another command, but not of a message.
    pub(super) fn write_command(&mut self, command: &str) -> Task<Message> {
        let composer = self.gui.composer_area();
        if composer.draft().is_none() {
            return Task::none();
        }
        let written = composer.text();
        let is_message = !written.trim().is_empty() && !written.starts_with('!');
        if is_message || composer.editing().is_some() {
            self.notice = Some(tr(COMPOSER_IN_USE));
            return Task::none();
        }
        tracing::info!("a bot's command goes in the composer");
        let edits = composer.replace(0, written.len(), &format!("{command} "));
        self.notice = None;
        self.apply_draft_edits(edits);
        self.gui.commands.close();
        iced::widget::operation::focus(composer::FIELD_ID)
    }

    /// Look for the game that runs, to ask people to it from `draft`.
    fn ask_for_game(&self, draft: DraftId, words: &str) -> Task<Message> {
        Task::perform(self.core.play_invite(words), move |invitation| {
            Message::PlayInvite(draft, invitation)
        })
    }

    /// Put `invitation` over the command in `draft`, for the user to look at and send. The
    /// command stays when no game was found, or when something else was written meanwhile.
    pub(super) fn write_play_invite(
        &mut self,
        draft: DraftId,
        invitation: Option<&str>,
    ) -> Task<Message> {
        let composer = self.gui.composer_area();
        let waits = self.core.read_command(&draft);
        if composer.draft() != Some(&draft)
            || !matches!(waits, Some(CommandRead::Act(CommandAct::Play(_))))
        {
            tracing::info!("an invitation to a game dropped: the draft has changed");
            return Task::none();
        }
        let Some(invitation) = invitation else {
            self.gui.commands.refuse(draft, CommandRead::NoGame);
            return Task::none();
        };
        let edits = composer.replace(0, composer.text().len(), invitation);
        self.apply_draft_edits(edits);
        self.gui.commands.close();
        iced::widget::operation::focus(composer::FIELD_ID)
    }

    /// Do the command the composer holds, or say why not. `None` when it holds a message.
    pub(super) fn do_command(&mut self) -> Option<Task<Message>> {
        let draft = self.gui.composer_area().draft().cloned()?;
        let act = match self.core.read_command(&draft)? {
            CommandRead::Act(act) => act,
            why => {
                tracing::info!("a command was not understood or not allowed");
                self.gui.commands.refuse(draft, why);
                return Some(Task::none());
            }
        };
        if let CommandAct::Play(words) = act {
            return Some(self.ask_for_game(draft, &words));
        }
        let len = self.gui.composer_area().text().len();
        let edits = self.gui.composer_area().replace(0, len, "");
        self.apply_draft_edits(edits);
        self.gui.commands.close();
        Some(match act {
            CommandAct::Invite(user) => {
                tracing::info!("inviting by command");
                // The panel sends the invite and says how it went, once it has read the room.
                self.open_room_info()
                    .chain(Task::done(Message::RoomInfo(RoomInfoMsg::PickPerson(user))))
            }
            CommandAct::Join(address) => self.join_link(&address),
            CommandAct::Leave(room) => self.leave(LeaveMsg::Ask(room)),
            // Done above, where the draft is still there.
            CommandAct::Play(_) => Task::none(),
            CommandAct::Moderate(step, user) => {
                tracing::info!(?step, "moderating by command");
                // The card asks first, and only what is possible for this person.
                self.open_profile(user)
                    .chain(Task::done(Message::Moderation(ModerationMsg::Ask(step))))
            }
        })
    }
}
