//! The browser build has no encoder for files yet, so videos are sent as they are.

use std::sync::Arc;

use photon_api::Observable;
use photon_platform::video_reader::VideoReader;

use crate::device_check::CheckDevices;
use crate::request_ui_wake;

pub struct Shrinking {
    seen: Arc<Observable<Option<u8>>>,
}

impl Default for Shrinking {
    fn default() -> Self {
        Self {
            seen: Arc::new(Observable::new(None, request_ui_wake)),
        }
    }
}

#[expect(clippy::unused_self, reason = "as where videos are made smaller")]
impl Shrinking {
    pub fn use_reader(&self, _: Arc<dyn VideoReader>) {}

    pub const fn reads(&self) -> bool {
        false
    }

    pub fn seen(&self) -> Arc<Observable<Option<u8>>> {
        Arc::clone(&self.seen)
    }

    pub const fn stop(&self) {}

    pub fn video(
        &self,
        _: Option<&CheckDevices>,
        filename: String,
        bytes: Vec<u8>,
    ) -> impl Future<Output = (String, Vec<u8>)> + use<> {
        std::future::ready((filename, bytes))
    }
}
