//! [`ChatLogApi`](photon_api) for [`Core`].

use photon_api::EventId;
use photon_api::chat_log::ChatLogApi;

use crate::Core;
use crate::chat_log;

impl<P> ChatLogApi for Core<P> {
    fn chat_log(&self, picked: &[EventId]) -> String {
        chat_log::chat_log(&self.timeline.vm().snapshot().rows, picked)
    }
}
