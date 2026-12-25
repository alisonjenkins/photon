//! [`SpaceFoldersApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::Observable;
use photon_api::navigation::NavigationApi;
use photon_api::room_menu::RoomMove;
use photon_api::rooms::RoomsFailure;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::space_folders::FolderChange;
use photon_api::space_folders::RailPart;
use photon_api::space_folders::SpaceFolder;
use photon_api::space_folders::SpaceFoldersApi;
use photon_api::space_folders::moved;
use tracing::Instrument;

use crate::Core;
use crate::client_port::RoomsPort;
use crate::rooms::failure_of;
use crate::space_folders::orders;

impl<P: RoomsPort> SpaceFoldersApi for Core<P> {
    fn space_folders(&self) -> &Observable<Vec<SpaceFolder>> {
        self.space_folders.vm()
    }

    fn change_space_folders(&self, change: FolderChange) {
        if let Some(folders) = self.space_folders.change(change) {
            self.keep_folders(&folders);
        }
    }

    fn move_on_rail(
        &self,
        _: &Session<SignedIn>,
        part: &RailPart,
        step: RoomMove,
    ) -> Option<BoxFuture<Result<(), RoomsFailure>>> {
        let rail = self.navigation().snapshot();
        let folders = self.space_folders.vm().snapshot();
        let spaces = moved(&rail.rail, &folders, part, step)?;
        let moving = self.space_folders.begin_move()?;
        let changed = orders(&spaces, &self.rooms.list().snapshot());
        let span = tracing::info_span!("spaces.move", changed = changed.len());
        // One after the other: each space is a room of its own to the homeserver.
        let asked: Vec<_> = changed
            .into_iter()
            .map(|(space, order)| {
                let asked = self.port.order_space(space.to_string(), order.clone());
                (space, order, asked)
            })
            .collect();
        let rooms = Arc::clone(&self.rooms);
        Some(Box::pin(
            async move {
                // Held until the future ends or is dropped.
                let _moving = moving;
                for (space, order, asked) in asked {
                    asked
                        .await
                        .map_err(|error| failure_of(&error, "Moving the space"))?;
                    rooms.mark(&space, |marks| marks.space_order = Some(order));
                }
                Ok(())
            }
            .instrument(span),
        ))
    }
}
