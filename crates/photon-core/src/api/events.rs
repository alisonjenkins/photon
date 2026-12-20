//! [`EventsApi`](photon_api) for [`Core`].

use crate::Core;
use photon_api::events::EventSink;
use photon_api::events::EventsApi;
use std::sync::Arc;

impl<P> EventsApi for Core<P> {
    #[tracing::instrument(name = "events.attach", skip_all)]
    fn attach_events(&self, sink: Arc<dyn EventSink>) {
        self.events.attach(sink);
    }

    #[tracing::instrument(name = "events.detach", skip_all)]
    fn detach_events(&self) {
        self.events.detach();
    }
}
