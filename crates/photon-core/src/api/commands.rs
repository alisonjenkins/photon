//! [`CommandsApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::commands;
use crate::drafts;
use crate::mentions;
use photon_api::DraftId;
use photon_api::commands::CommandRead;
use photon_api::commands::CommandSuggestions;
use photon_api::commands::CommandsApi;

impl<P: RoomsPort> CommandsApi for Core<P> {
    fn read_command(&self, id: &DraftId) -> Option<CommandRead> {
        let room = mentions::room_of(id)?;
        let text = self.drafts.get(id).text;
        let message = drafts::outgoing(id, &text, self.mentions.outgoing(id, &text))?;
        commands::read(&message, room, self.rooms.moderate_in(room.as_str()))
    }

    fn suggest_commands(&self, id: &DraftId, caret: usize) -> Option<CommandSuggestions> {
        let room = mentions::room_of(id)?;
        let text = self.drafts.get(id).text;
        commands::suggest(&text, caret, self.rooms.moderate_in(room.as_str()))
    }
}
