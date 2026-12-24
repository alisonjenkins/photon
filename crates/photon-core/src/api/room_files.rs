//! [`RoomFilesApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::room_files::RoomFilesApi;
use photon_api::room_files::RoomFilesVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::RoomsPort;
use crate::room_files::Part;
use crate::settings::sections::time::TimePrefs;

impl<P: RoomsPort> RoomFilesApi for Core<P> {
    fn room_files(&self) -> &Observable<Option<RoomFilesVm>> {
        self.room_files.vm()
    }

    fn open_room_files(&self, _: &Session<SignedIn>, room: &RoomId) -> BoxFuture<()> {
        self.read_room_files(self.room_files.open(room))
    }

    fn more_room_files(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        Some(self.read_room_files(self.room_files.more()?))
    }

    fn close_room_files(&self) {
        self.room_files.close();
    }
}

impl<P: RoomsPort> Core<P> {
    fn read_room_files(&self, part: Part) -> BoxFuture<()> {
        let Part {
            generation,
            room,
            from,
        } = part;
        let span = tracing::info_span!("room_files.read", %room);
        let reading = self.port.room_files(room.to_string(), from);
        let shared = Arc::clone(&self.room_files);
        let clock = self
            .settings
            .value::<TimePrefs>()
            .unwrap_or_default()
            .clock();
        Box::pin(
            async move { shared.arrived(generation, reading.await, &clock) }.instrument(span),
        )
    }
}
