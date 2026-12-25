//! [`CommandsApi`](photon_api) for [`Core`].

use crate::Core;
use crate::bot_commands;
use crate::client_port::RoomsPort;
use crate::commands;
use crate::drafts;
use crate::mentions;
use photon_api::DraftId;
use photon_api::commands::CommandRead;
use photon_api::commands::CommandSuggestions;
use photon_api::commands::CommandsApi;
use photon_api::session::BoxFuture;
use tracing::Instrument;

impl<P: RoomsPort> CommandsApi for Core<P> {
    #[tracing::instrument(name = "commands.play_invite", skip_all)]
    fn play_invite(&self, words: &str) -> BoxFuture<Option<String>> {
        let game = self.playing.game_now();
        let words = words.to_owned();
        Box::pin(
            async move {
                let game = game.await;
                tracing::info!(found = game.is_some(), "looked for a game to ask people to");
                Some(commands::invitation(&game?, &words))
            }
            .in_current_span(),
        )
    }

    fn read_command(&self, id: &DraftId) -> Option<CommandRead> {
        let room = mentions::room_of(id)?;
        let text = self.drafts.get(id).text;
        let message = drafts::outgoing(id, &text, self.mentions.outgoing(id, &text))?;
        commands::read(&message, room, self.rooms.moderate_in(room.as_str()))
    }

    fn suggest_commands(&self, id: &DraftId, caret: usize) -> Option<CommandSuggestions> {
        let room = mentions::room_of(id)?;
        let text = self.drafts.get(id).text;
        if text.starts_with('!') {
            let timeline = self.timeline.vm().snapshot();
            let thread = self.thread.vm().snapshot();
            let rows = timeline.rows.iter().filter(|_| timeline.room.as_ref() == Some(room));
            let replies = thread.rows.iter().filter(|_| thread.room.as_ref() == Some(room));
            return bot_commands::suggest(&text, caret, rows.chain(replies));
        }
        commands::suggest(&text, caret, self.rooms.moderate_in(room.as_str()))
    }
}
