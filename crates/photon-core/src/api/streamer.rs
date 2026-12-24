//! [`StreamerApi`](photon_api) for [`Core`].

use photon_api::Observable;
use photon_api::streamer::StreamerApi;

use crate::Core;

impl<P> StreamerApi for Core<P> {
    fn details_hidden(&self) -> &Observable<bool> {
        self.events.streamer().hidden()
    }
}
