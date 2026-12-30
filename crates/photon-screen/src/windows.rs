//! Windows screen capture via xcap.

use photon_platform::{
    BoxFuture, CaptureHandle, CaptureStartError, PickError, PickRequest, ScreenCaptureBackend,
    ScreenCaptureCaps, ShareSource, SourceChooser, VideoFrameSink,
};

use crate::listed::pick_listed;
use crate::traits::ScreenCapturer as _;
use crate::xcap_capture::XcapCapturer;

/// Screen capture on Windows, where the app itself asks what to share.
pub struct WindowsScreenBackend {
    chooser: SourceChooser,
}

impl WindowsScreenBackend {
    /// A backend that asks the user with `chooser`, which the UI shows.
    #[must_use]
    pub const fn new(chooser: SourceChooser) -> Self {
        Self { chooser }
    }
}

impl ScreenCaptureBackend for WindowsScreenBackend {
    fn capabilities(&self) -> ScreenCaptureCaps {
        ScreenCaptureCaps {
            monitors: true,
            windows: true,
            app_audio: false,
        }
    }

    fn pick(&self, request: PickRequest) -> BoxFuture<'_, Result<ShareSource, PickError>> {
        let list = || XcapCapturer::new().sources();
        Box::pin(pick_listed(list, request, &self.chooser))
    }

    fn start(
        &self,
        source: ShareSource,
        sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, CaptureStartError>> {
        Box::pin(async move {
            let (ShareSource::Monitor { id, .. } | ShareSource::Window { id, .. }) = &source;
            let mut capturer = XcapCapturer::new();
            capturer.start(id, crate::traits::video_callback(sink))?;
            let end = capturer.end_handle();
            Ok(CaptureHandle::new(move || capturer.stop()).with_end(end))
        })
    }
}
