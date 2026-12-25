//! [`GroupsApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::groups::GroupsApi;
use photon_api::groups::GroupsFailure;
use photon_api::groups::GroupsVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::RoomsPort;
use crate::rooms::failure_of;

impl<P: RoomsPort> GroupsApi for Core<P> {
    fn groups(&self) -> &Observable<Option<GroupsVm>> {
        self.groups.vm()
    }

    fn open_groups(&self, _: &Session<SignedIn>, room: RoomId, user: UserId) -> BoxFuture<()> {
        let generation = self.groups.close();
        let shared = Arc::clone(&self.groups);
        let read = self.port.room_groups(room.to_string());
        Box::pin(
            async move {
                match read.await {
                    Ok(groups) => shared.read(generation, &room, &user, groups),
                    Err(error) => {
                        tracing::warn!(%error, "the room's groups were not read; none are shown");
                    }
                }
            }
            .instrument(tracing::info_span!("groups.read")),
        )
    }

    fn set_in_group(
        &self,
        _: &Session<SignedIn>,
        name: &str,
        within: bool,
    ) -> Option<BoxFuture<()>> {
        let change = self.groups.change(name)?;
        let shared = Arc::clone(&self.groups);
        let answer = self.port.set_in_group(
            change.room.to_string(),
            change.user.to_string(),
            change.name.clone(),
            within,
        );
        Some(Box::pin(
            async move {
                match answer.await {
                    Ok(groups) => {
                        shared.read(change.generation, &change.room, &change.user, groups);
                    }
                    Err(error) => {
                        let failure = failure_of(&error, "Changing the group");
                        shared.failed(&change, GroupsFailure::Server(failure));
                    }
                }
            }
            .instrument(tracing::info_span!("groups.change", within)),
        ))
    }

    fn close_groups(&self) {
        self.groups.close();
    }
}
