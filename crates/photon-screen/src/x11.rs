//! X11 screen capture via xcap.
//!
//! Unlike Wayland, X11 has no portal: xcap talks to the X server directly, so capture is
//! *push*-based here -- [`X11Capturer::start`] takes a callback and drives it from a thread
//! it owns, rather than handing back a `PipeWire` node id for the media layer to pull from
//! (see `wayland.rs`, `share.rs`). That shape does not fit [`crate::share::ShareSession`],
//! which currently only carries a `PipeWire` node id: there is no X11 equivalent of a node
//! id, and no callback slot on the session to hand one to. Wiring X11 into `start_share()`
//! -- the thing US4 in `specs/008-screen-share-capture/spec.md` actually asks for -- needs
//! a seam added to `share.rs` (an X11 variant of `ShareSession` carrying a source id, or a
//! callback channel) and to whatever in `photon-media` currently only knows how to open
//! a `PipeWire` node. Neither file is this one's to change; this module only owns making
//! its own failures honest in the meantime, which is what the rest of this file does.

use photon_platform::{CaptureEnd, CaptureStartError, CaptureStopError, PickError};
use photon_types::{CaptureSource, I420Frame};

use crate::traits::ScreenCapturer;
pub use crate::xcap_capture::source_size;
use crate::xcap_capture::{SourceIdKind, XcapCapturer, parse_source_id};

/// X11 screen capturer using xcap, which refuses what xcap would answer from Wayland.
#[derive(Default)]
pub struct X11Capturer(XcapCapturer);

impl X11Capturer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A clone of the flag raised when the captured source ends by itself.
    #[must_use]
    pub fn end_handle(&self) -> CaptureEnd {
        self.0.end_handle()
    }
}

impl ScreenCapturer for X11Capturer {
    fn sources(&self) -> Result<Vec<CaptureSource>, PickError> {
        // An empty list is how this backend says "ask the portal", so the caller falls
        // through to the system picker when nothing enumerates. That fallthrough was written
        // believing X11 enumeration simply comes back empty on a Wayland session. It does
        // not: Xwayland answers, so the picker offered X11 monitors on a Wayland desktop,
        // and choosing one took the capture through xcap's portal branch -- a screenshot of
        // the whole real desktop, whichever monitor was picked (see
        // `refuse_monitor_capture_on_wayland`). The list is also a half-truth for windows,
        // since only Xwayland clients appear in it and native Wayland ones never do.
        if xcap_captures_monitors_through_the_wayland_portal() {
            tracing::info!(
                "not enumerating X11 capture sources on a Wayland session; the portal picker \
                 knows what is really shareable"
            );
            return Ok(Vec::new());
        }

        self.0.sources()
    }

    fn start(
        &mut self,
        source_id: &str,
        callback: Box<dyn Fn(I420Frame) + Send>,
    ) -> Result<(), CaptureStartError> {
        if matches!(parse_source_id(source_id)?, (SourceIdKind::Monitor, _)) {
            refuse_monitor_capture_on_wayland(source_id)?;
        }
        self.0.start(source_id, callback)
    }

    fn stop(&mut self) -> Result<(), CaptureStopError> {
        self.0.stop()
    }
}

/// Whether xcap will send a *monitor* capture to the Wayland portal rather than to X11.
///
/// This mirrors xcap 0.4's own `wayland_detect` exactly, including its oddities -- it is a
/// prediction of what that library will do, so any divergence would make this wrong rather
/// than merely different. `xcap::linux::capture::capture_monitor` branches on it and, when it
/// is true, takes a screenshot of the *Wayland* desktop via `org.gnome.Shell.Screenshot` or
/// `org.freedesktop.portal.Screenshot`, ignoring `DISPLAY` entirely. Window capture has no
/// such branch and always goes through `XGetImage`, which is why only monitors are refused.
fn xcap_captures_monitors_through_the_wayland_portal() -> bool {
    let session_type = std::env::var_os("XDG_SESSION_TYPE").unwrap_or_default();
    let wayland_display = std::env::var_os("WAYLAND_DISPLAY").unwrap_or_default();
    is_wayland_session(
        &session_type.to_string_lossy(),
        &wayland_display.to_string_lossy(),
    )
}

/// The decision itself, over the two variables rather than over the environment.
///
/// Separated so it can be pinned without a test setting environment variables -- which is
/// `unsafe` in this edition and, worse, visible to every other test in the same process.
/// Both halves of xcap's condition are reproduced, including that the session type is an
/// exact match while the display name is a case-insensitive substring.
#[must_use]
fn is_wayland_session(session_type: &str, wayland_display: &str) -> bool {
    session_type == "wayland" || wayland_display.to_lowercase().contains("wayland")
}

/// Refuse an X11 monitor capture that xcap would silently answer from the Wayland desktop.
///
/// Measured, not assumed: capturing a 1280x800 Xvfb monitor took 5.1ms a frame (170fps) with
/// these variables clear and 406ms a frame (2.4fps) with `XDG_SESSION_TYPE=wayland` set, on
/// the same display in the same build. That is the whole of M7's "X11 capture runs at about
/// 3.3fps" -- it was never `XGetImage` being slow, it was a per-frame D-Bus screenshot round
/// trip that writes a PNG to disk, reads it back and decodes it.
///
/// It is refused rather than merely logged because the rate is the lesser problem: the frames
/// come from the *real desktop*, whole, whatever `DISPLAY` and whichever monitor the person
/// picked. A caller that asked to share one X11 monitor and got everything on screen instead
/// has had something disclosed that nobody chose to share. On a Wayland session the portal
/// path in `share.rs` is the one to use, and it asks the person what to share.
fn refuse_monitor_capture_on_wayland(source_id: &str) -> Result<(), CaptureStartError> {
    if !xcap_captures_monitors_through_the_wayland_portal() {
        return Ok(());
    }
    tracing::warn!(
        source_id,
        "refusing to capture an X11 monitor on a Wayland session: xcap would ignore DISPLAY and \
         screenshot the whole Wayland desktop through the portal instead, at about 2fps. Use the \
         PipeWire/portal share path, or clear XDG_SESSION_TYPE and WAYLAND_DISPLAY if this \
         really is an X11 session"
    );
    Err(CaptureStartError::Unsupported)
}

/// Screen capture through `xcap`, as a platform backend.
///
/// X11 has no picker, so [`ScreenCaptureBackend::pick`](photon_platform::ScreenCaptureBackend::pick)
/// is `Unsupported`: the caller lists sources with [`X11Capturer::sources`] and hands one to
/// `start`. X11 carries no per-application audio, so `app_audio` is `false`.
#[derive(Default)]
pub struct X11ScreenBackend;

/// What the X11 backend can capture, given whether the session is Wayland.
///
/// On a Wayland session xcap answers a monitor capture from the whole Wayland desktop through
/// the portal (see [`refuse_monitor_capture_on_wayland`]), which `start` refuses, so monitors
/// are reported as unavailable there. Windows of Xwayland clients still capture.
#[must_use]
pub const fn caps_for_session(wayland_session: bool) -> photon_platform::ScreenCaptureCaps {
    photon_platform::ScreenCaptureCaps {
        monitors: !wayland_session,
        windows: true,
        app_audio: false,
    }
}

impl photon_platform::ScreenCaptureBackend for X11ScreenBackend {
    fn capabilities(&self) -> photon_platform::ScreenCaptureCaps {
        caps_for_session(xcap_captures_monitors_through_the_wayland_portal())
    }

    fn pick(
        &self,
        _request: photon_platform::PickRequest,
    ) -> photon_platform::BoxFuture<'_, Result<photon_platform::ShareSource, PickError>> {
        Box::pin(async { Err(PickError::Unsupported) })
    }

    fn start(
        &self,
        source: photon_platform::ShareSource,
        sink: photon_platform::VideoFrameSink,
    ) -> photon_platform::BoxFuture<'_, Result<photon_platform::CaptureHandle, CaptureStartError>>
    {
        Box::pin(async move {
            let (photon_platform::ShareSource::Monitor { id, .. }
            | photon_platform::ShareSource::Window { id, .. }) = &source;
            let mut capturer = X11Capturer::new();
            capturer.start(id, crate::traits::video_callback(sink))?;
            let end = capturer.end_handle();
            Ok(photon_platform::CaptureHandle::new(move || capturer.stop()).with_end(end))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M7: this predicate decides whether an X11 monitor share is refused, and it has to
    /// match xcap's own `wayland_detect` rather than be merely reasonable -- it is a
    /// prediction of that library's branch. Both halves matter: `XDG_SESSION_TYPE=wayland`
    /// alone was enough to take a headless Xvfb capture from 170fps to 2.4fps, because the
    /// harness cleared `WAYLAND_DISPLAY` and stopped there.
    #[test]
    fn a_wayland_session_is_detected_from_either_variable_the_way_xcap_detects_it() {
        assert!(
            is_wayland_session("wayland", ""),
            "the session type alone is enough"
        );
        assert!(
            is_wayland_session("", "wayland-1"),
            "the display name alone is enough"
        );
        assert!(
            is_wayland_session("", "WAYLAND-1"),
            "the display name match is case-insensitive"
        );
        assert!(
            !is_wayland_session("x11", ""),
            "an X11 session with no display set is X11"
        );
        assert!(
            !is_wayland_session("", ""),
            "neither variable set is not a Wayland session"
        );
        assert!(
            !is_wayland_session("wayland-ish", ""),
            "the session type is an exact match in xcap, not a substring one"
        );
    }

    /// Enumeration and capture must agree about a Wayland session: offering a source that
    /// `start()` will then refuse is worse than offering nothing, because an empty list is
    /// what routes selection to the portal picker -- the thing that does work there.
    #[test]
    fn a_wayland_session_enumerates_no_x11_sources_at_all() {
        if !xcap_captures_monitors_through_the_wayland_portal() {
            return;
        }
        let sources = X11Capturer::new().sources();
        assert!(
            sources.is_ok_and(|s| s.is_empty()),
            "a Wayland session must enumerate nothing, so the portal picker is used instead"
        );
    }

    /// The refusal itself must name the source and the way out, since the person seeing it
    /// asked to share a screen and is owed more than a failure: on a Wayland session the
    /// portal path works and is the one to use.
    #[test]
    fn a_monitor_capture_that_would_go_through_the_portal_is_refused_by_name() {
        let refused = refuse_monitor_capture_on_wayland("monitor-0");
        if xcap_captures_monitors_through_the_wayland_portal() {
            assert!(
                matches!(refused, Err(CaptureStartError::Unsupported)),
                "a Wayland session must refuse an X11 monitor capture: {refused:?}"
            );
        } else {
            assert!(
                refused.is_ok(),
                "an X11 session must not refuse an X11 monitor capture"
            );
        }
    }
}
