//! Windows screen capture via xcap.

use photon_platform::{
    BoxFuture, CaptureHandle, CaptureStartError, PickError, PickRequest, ScreenCaptureBackend,
    ScreenCaptureCaps, ShareSource, VideoFrameSink,
};

use crate::traits::ScreenCapturer as _;
use crate::xcap_capture::XcapCapturer;

/// Screen capture on Windows.
///
/// It has no picker yet, and nothing is shared that the user did not pick, so
/// [`pick`](ScreenCaptureBackend::pick) is `Unsupported`.
#[derive(Default)]
pub struct WindowsScreenBackend;

impl ScreenCaptureBackend for WindowsScreenBackend {
    fn capabilities(&self) -> ScreenCaptureCaps {
        ScreenCaptureCaps {
            monitors: true,
            windows: true,
            app_audio: false,
        }
    }

    fn pick(&self, _request: PickRequest) -> BoxFuture<'_, Result<ShareSource, PickError>> {
        Box::pin(async { Err(PickError::Unsupported) })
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
