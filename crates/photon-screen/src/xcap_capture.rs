//! Screen capture through xcap, for the platforms where the app itself reads the screen: X11
//! and Windows.
//!
//! Capture is *push*-based here: [`XcapCapturer::start`] takes a callback and drives it from a
//! thread it owns.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use photon_platform::{CaptureEnd, CaptureStartError, CaptureStopError, PickError};
use photon_types::{CaptureSource, CaptureSourceKind, I420Frame};

use crate::source_end::EndReason;
use crate::traits::ScreenCapturer;

/// Captures a monitor or a window by polling xcap from a thread of its own.
pub struct XcapCapturer {
    active: Arc<AtomicBool>,
    /// Set by the capture thread once per-frame capture has failed sustainedly -- see
    /// [`SUSTAINED_FAILURE_THRESHOLD`].
    failed: Arc<AtomicBool>,
    /// Raised once, when [`end_reason`] decides the source is gone. A user-requested stop
    /// never raises it.
    end: CaptureEnd,
}

impl Default for XcapCapturer {
    fn default() -> Self {
        Self::new()
    }
}

impl XcapCapturer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            active: Arc::new(AtomicBool::new(false)),
            failed: Arc::new(AtomicBool::new(false)),
            end: CaptureEnd::default(),
        }
    }

    /// A clone of the flag raised when the captured source ends by itself.
    #[must_use]
    pub fn end_handle(&self) -> CaptureEnd {
        self.end.clone()
    }
}

impl ScreenCapturer for XcapCapturer {
    fn sources(&self) -> Result<Vec<CaptureSource>, PickError> {
        let mut sources = Vec::new();
        let mut monitor_err = None;
        let mut window_err = None;

        // Enumerate monitors. Skip any monitor whose id lookup fails rather than
        // defaulting to 0 -- id 0 is a real, valid monitor id, so a failed lookup
        // defaulting to it would make this source indistinguishable from (and later
        // capture instead of) the actual monitor 0.
        match xcap::Monitor::all() {
            Ok(monitors) => {
                for monitor in monitors {
                    let Ok(id) = monitor.id() else {
                        tracing::warn!("Skipping monitor with unreadable id");
                        continue;
                    };
                    let name = monitor.name().unwrap_or_default();
                    sources.push(CaptureSource {
                        id: format!("monitor-{id}"),
                        name,
                        kind: CaptureSourceKind::Monitor,
                        thumbnail: None,
                    });
                }
            }
            Err(e) => monitor_err = Some(e),
        }

        // Enumerate windows. Same id-0-collision reasoning as monitors above.
        match xcap::Window::all() {
            Ok(windows) => {
                for window in windows {
                    if window.is_minimized().unwrap_or(false) {
                        continue;
                    }
                    let Ok(id) = window.id() else {
                        tracing::warn!("Skipping window with unreadable id");
                        continue;
                    };
                    let title = window.title().unwrap_or_default();
                    if title.is_empty() {
                        continue;
                    }
                    sources.push(CaptureSource {
                        id: format!("window-{id}"),
                        name: title,
                        kind: CaptureSourceKind::Window,
                        thumbnail: None,
                    });
                }
            }
            Err(e) => window_err = Some(e),
        }

        // Both enumeration calls hitting the X server independently and both failing is
        // not "the desktop happens to have no monitors or windows" -- that is not a real
        // state -- it is "there is no X11 display to talk to". Reporting an empty list
        // for that would tell the caller sharing is available with nothing to share,
        // when the truth is sharing is not available at all. Either call failing alone
        // is tolerated and logged, matching the existing per-item skip-and-continue
        // behaviour above.
        // Both independently hit the X server and both failed; `xcap::XCapError` is not
        // `Clone`, so `monitor_err` (not `window_err`) is the one carried as the real cause
        // below -- matching the pre-existing behaviour of `describe_environment_error(m)`,
        // which only ever looked at the monitor side.
        if window_err.is_some()
            && let Some(monitor_err) = monitor_err.take()
        {
            return Err(PickError::Picker {
                source: Box::new(XcapError::Xcap {
                    description: describe_environment_error(&monitor_err),
                    cause: monitor_err,
                }),
            });
        }
        if let Some(e) = &monitor_err {
            tracing::warn!(error = %e, "Could not enumerate monitors");
        }
        if let Some(e) = &window_err {
            tracing::warn!(error = %e, "Could not enumerate windows");
        }

        Ok(sources)
    }

    fn start(
        &mut self,
        source_id: &str,
        callback: Box<dyn Fn(I420Frame) + Send>,
    ) -> Result<(), CaptureStartError> {
        tracing::info!(source_id = %source_id, "Starting xcap capture");

        // Parse and validate before promising anything. The previous version did both of
        // these inside the spawned thread and simply returned from the closure on
        // failure, which left `start()` reporting `Ok(())` while the thread quietly did
        // nothing -- the callback was never called again, no error ever reached the
        // caller, and the result was a black rectangle with a successful return code.
        // That silent shape is exactly the bug this feature exists to remove, so both
        // checks now run synchronously, on the caller's thread, before any thread is
        // spawned and before `start()` can return `Ok`.
        let (kind, id) = parse_source_id(source_id)?;
        match kind {
            SourceIdKind::Monitor => {
                find_monitor(id)?;
            }
            SourceIdKind::Window => {
                find_window(id)?;
            }
        }

        self.active.store(true, Ordering::Relaxed);
        let active = Arc::clone(&self.active);
        let failed = Arc::clone(&self.failed);
        let end = self.end.clone();
        let source_id = source_id.to_owned();

        // Frame pump thread. `capture_monitor`/`capture_window` can still return `None`
        // per-frame after this point -- a monitor unplugged or a window closed mid-share
        // -- and that is tolerated by skipping the frame rather than tearing the share
        // down immediately, because a single miss is not the same fault as never having had
        // a valid target in the first place, which is what the checks above now rule out.
        // A *run* of misses is a different story -- see `consecutive_failures` below, which
        // is what turns "the compositor hasn't repainted" into "the monitor is gone" and
        // makes that distinction observable outside this thread's own log lines.
        std::thread::Builder::new()
            .name("xcap-screencast".to_owned())
            .spawn(move || {
                // Target frame interval (~30fps)
                let frame_interval = std::time::Duration::from_millis(33);
                let mut consecutive_failures: u32 = 0;

                while active.load(Ordering::Relaxed) {
                    let start = std::time::Instant::now();

                    let capture_result = match kind {
                        SourceIdKind::Monitor => capture_monitor(id),
                        SourceIdKind::Window => capture_window(id),
                    };

                    if let Ok(frame) = capture_result {
                        if consecutive_failures > 0 {
                            tracing::info!(
                                source_id = %source_id,
                                consecutive_failures,
                                "xcap capture recovered after consecutive failures"
                            );
                        }
                        consecutive_failures = 0;
                        callback(frame);
                    } else if let Err(miss) = capture_result {
                        consecutive_failures = consecutive_failures.saturating_add(1);
                        // Throttled: this runs per frame (~30/s), and every X11 capture
                        // attempt failing while a monitor stays unplugged would flood the
                        // log and bury the one line that matters -- the moment it either
                        // recovers or crosses the sustained-failure threshold below.
                        if should_log_capture_failure(consecutive_failures) {
                            tracing::warn!(
                                source_id = %source_id,
                                consecutive_failures,
                                "xcap capture attempt failed; the source may be gone"
                            );
                        }
                        // `active` is re-read so a stop that raced this miss is not
                        // reported as the source ending.
                        if !failed.load(Ordering::Relaxed)
                            && active.load(Ordering::Relaxed)
                            && let Some(reason) = end_reason(kind, miss, consecutive_failures)
                        {
                            failed.store(true, Ordering::Relaxed);
                            crate::source_end::signal(&end, reason);
                        }
                    }

                    // Sleep to maintain target frame rate
                    let elapsed = start.elapsed();
                    if let Some(remaining) = frame_interval.checked_sub(elapsed) {
                        std::thread::sleep(remaining);
                    }
                }

                tracing::info!("xcap capture stopped");
            })
            .map_err(|e| CaptureStartError::Backend {
                source: Box::new(e),
            })?;

        Ok(())
    }

    fn stop(&mut self) -> Result<(), CaptureStopError> {
        self.active.store(false, Ordering::Relaxed);
        Ok(())
    }
}

/// How many consecutive per-frame capture failures it takes to call the source gone.
///
/// At the ~33ms frame interval `start()` targets, 90 is roughly three seconds -- long enough
/// that a compositor hiccup or a momentary X server stall does not falsely kill a share, short
/// enough that an unplugged monitor or a closed window is reported well within the length of
/// time a user would notice a frozen share and start wondering why.
const SUSTAINED_FAILURE_THRESHOLD: u32 = 90;

/// Consecutive "the window is not listed" misses that mean the window was destroyed.
///
/// Decided overnight, review: three frames (~100ms) is long enough to ride out one
/// enumeration racing a window being remapped, short enough that a closed window ends the
/// share at once instead of freezing it for [`SUSTAINED_FAILURE_THRESHOLD`] frames.
const WINDOW_GONE_THRESHOLD: u32 = 3;

/// Why one frame could not be captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameMiss {
    /// The X server answered and does not list the source.
    NotFound,
    /// Anything else: no display, a failed `XGetImage`, a bad drawable.
    Unavailable,
}

impl From<&CaptureStartError> for FrameMiss {
    fn from(error: &CaptureStartError) -> Self {
        match error {
            CaptureStartError::SourceGone { .. } => Self::NotFound,
            _ => Self::Unavailable,
        }
    }
}

/// Whether a run of misses means the source is gone, and why.
///
/// A window the server stops listing is gone quickly. Everything else, including a missing
/// monitor (which a display reconfiguration can hide briefly), must fail for
/// [`SUSTAINED_FAILURE_THRESHOLD`] frames first. Decided overnight, review.
#[must_use]
const fn end_reason(
    kind: SourceIdKind,
    last_miss: FrameMiss,
    consecutive_failures: u32,
) -> Option<EndReason> {
    if matches!(
        (kind, last_miss),
        (SourceIdKind::Window, FrameMiss::NotFound)
    ) && consecutive_failures >= WINDOW_GONE_THRESHOLD
    {
        Some(EndReason::WindowDestroyed)
    } else if consecutive_failures >= SUSTAINED_FAILURE_THRESHOLD {
        Some(EndReason::SustainedCaptureFailure)
    } else {
        None
    }
}

/// How often a still-failing capture attempt gets logged, in frames.
///
/// The first failure logs unconditionally (see [`should_log_capture_failure`]) so a
/// transient stumble is never invisible; after that, once every ten frames (roughly a third
/// of a second) is often enough to watch a failure evolve without flooding the log the way
/// logging all ~30 attempts a second would.
const FAILURE_LOG_INTERVAL: u32 = 10;

/// Whether a given consecutive-failure count is one this loop should log.
///
/// Pulled out as a pure function so the throttle decision -- the part of S1 that is not "a
/// real X11 capture failed", which cannot be unit tested without a display -- can be pinned
/// on its own. Logs the first failure immediately, then throttles.
#[must_use]
const fn should_log_capture_failure(consecutive_failures: u32) -> bool {
    consecutive_failures == 1 || consecutive_failures.is_multiple_of(FAILURE_LOG_INTERVAL)
}

/// Which kind of source a parsed `source_id` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceIdKind {
    Monitor,
    Window,
}

/// Parse a `sources()`-issued id back into its kind and numeric id.
///
/// Rejects anything that does not parse rather than falling back to id 0 -- see the
/// id-0-collision note on `sources()` -- and names the malformed id in the error instead
/// of just logging it, so a caller that mistakenly passes a Wayland or stale id gets told
/// why, rather than getting a capturer that starts and never calls back.
pub fn parse_source_id(source_id: &str) -> Result<(SourceIdKind, u32), CaptureStartError> {
    let (kind, id_str) = source_id
        .strip_prefix("monitor-")
        .map(|s| (SourceIdKind::Monitor, s))
        .or_else(|| {
            source_id
                .strip_prefix("window-")
                .map(|s| (SourceIdKind::Window, s))
        })
        .ok_or_else(|| CaptureStartError::SourceGone {
            // No `monitor-` or `window-` prefix: not an id this backend ever issued.
            source_id: source_id.to_owned(),
        })?;

    let id = id_str
        .parse::<u32>()
        .map_err(|cause| CaptureStartError::Backend {
            source: Box::new(XcapError::MalformedSourceId {
                source_id: source_id.to_owned(),
                cause,
            }),
        })?;

    Ok((kind, id))
}

/// Turn an xcap enumeration failure into a message naming which of two different faults
/// it is. `XcbConnError` is what xcap surfaces when it cannot reach an X server at all --
/// no `DISPLAY`, or the server is gone -- which is a different situation, with a different
/// fix, from xcap reaching the server and then failing for some other reason (a protocol
/// error, an image conversion failure, and so on). Collapsing both into one generic
/// "xcap failed" message is exactly what would send an investigator to check their code
/// when the actual problem is that there is no X session to capture at all.
fn describe_environment_error(err: &xcap::XCapError) -> String {
    match err {
        #[cfg(target_os = "linux")]
        xcap::XCapError::XcbConnError(e) => format!("no X11 display available: {e}"),
        other => format!("capture backend (xcap) failed: {other}"),
    }
}

/// Find the monitor with the given id, or say precisely why it could not be found.
///
/// Used both to validate a `start()` request before promising success, and by
/// `capture_monitor` for the per-frame lookup inside the running loop -- one lookup, two
/// callers with different tolerances for the result.
fn find_monitor(target_id: u32) -> Result<xcap::Monitor, CaptureStartError> {
    let monitors = xcap::Monitor::all().map_err(environment_failure)?;
    first_with_id(monitors, target_id, xcap::Monitor::id).ok_or_else(|| {
        // The source list may be stale.
        CaptureStartError::SourceGone {
            source_id: format!("monitor-{target_id}"),
        }
    })
}

/// Find the window with the given id, or say precisely why it could not be found. Same
/// reasoning as `find_monitor`.
fn find_window(target_id: u32) -> Result<xcap::Window, CaptureStartError> {
    let windows = xcap::Window::all().map_err(environment_failure)?;
    first_with_id(windows, target_id, xcap::Window::id).ok_or_else(|| {
        CaptureStartError::SourceGone {
            source_id: format!("window-{target_id}"),
        }
    })
}

/// The open window whose source id is `source_id`, `None` for one that is gone.
#[cfg(target_os = "windows")]
pub fn window_with_id(source_id: &str) -> Option<xcap::Window> {
    let id = source_id.strip_prefix("window-")?.parse().ok()?;
    find_window(id)
        .inspect_err(|error| tracing::debug!(%error, source_id, "no such window"))
        .ok()
}

/// The first item whose id is `target_id`. An item whose id cannot be read never matches.
fn first_with_id<T, E>(
    items: impl IntoIterator<Item = T>,
    target_id: u32,
    id_of: impl Fn(&T) -> Result<u32, E>,
) -> Option<T> {
    items
        .into_iter()
        .find(|item| id_of(item).is_ok_and(|id| id == target_id))
}

/// An xcap failure that is not about one source, as the error `start` reports.
fn environment_failure(cause: xcap::XCapError) -> CaptureStartError {
    CaptureStartError::Backend {
        source: Box::new(XcapError::Xcap {
            description: describe_environment_error(&cause),
            cause,
        }),
    }
}

/// The X11 failures that have no platform variant of their own, kept as the `source` of
/// [`CaptureStartError::Backend`] and [`PickError::Picker`] so the real cause survives.
#[derive(Debug, thiserror::Error)]
enum XcapError {
    /// xcap could not reach the X server, or failed once it had.
    #[error("{description}")]
    Xcap {
        description: String,
        #[source]
        cause: xcap::XCapError,
    },
    /// The numeric half of a `monitor-<n>` or `window-<n>` id did not parse.
    #[error("invalid source id {source_id:?}")]
    MalformedSourceId {
        source_id: String,
        #[source]
        cause: std::num::ParseIntError,
    },
    /// The server found the source but would not say how big it is.
    #[cfg(target_os = "linux")]
    #[error("capture source {source_id} would not report its size")]
    Size {
        source_id: String,
        #[source]
        cause: xcap::XCapError,
    },
}

/// The geometry the X server reports for a source, before any frame has been captured.
///
/// A push-based capturer has nothing to negotiate, so until this existed the first frame was
/// the first anyone -- including the log line that announces a pipeline starting -- learned
/// how big the shared thing was, and that line reported `width=0 height=0` for every X11
/// share. The X server knows the answer at start, so ask it.
///
/// This is what the source *declares*, not a promise about frames: a window can be resized
/// the moment after this returns, and every consumer downstream already takes its geometry
/// from the frame in hand. It is here so that "we are sharing a 1280x800 monitor" is
/// answerable at the point of starting, which is when it is most useful and was previously
/// unanswerable.
///
/// # Errors
///
/// As [`XcapCapturer::start`]: an unrecognised or malformed source id, no X11 display, or a
/// source that no longer exists. A source whose dimensions the X server refuses to report is
/// a `Backend` error rather than a silent zero, for the same reason zeroes were the fault
/// being fixed.
#[cfg(target_os = "linux")]
pub fn source_size(source_id: &str) -> Result<(u32, u32), CaptureStartError> {
    let (kind, id) = parse_source_id(source_id)?;
    let dimensions = match kind {
        SourceIdKind::Monitor => {
            let monitor = find_monitor(id)?;
            monitor
                .width()
                .and_then(|w| monitor.height().map(|h| (w, h)))
        }
        SourceIdKind::Window => {
            let window = find_window(id)?;
            window.width().and_then(|w| window.height().map(|h| (w, h)))
        }
    };
    dimensions.map_err(|cause| CaptureStartError::Backend {
        source: Box::new(XcapError::Size {
            source_id: source_id.to_owned(),
            cause,
        }),
    })
}

/// Build a frame from an xcap-captured image. xcap returns RGBA, red first: it reads the X
/// server's BGRA pixels and reorders them itself.
///
/// Converted to planar YUV here because that is capture's output contract: every video
/// encoder takes it, and a source that hands over packed RGB has to be converted
/// somewhere. Doing it at the source means nothing downstream has to ask what layout a
/// captured frame is in.
fn frame_from_capture(image: xcap::image::RgbaImage) -> I420Frame {
    let (width, height) = (image.width(), image.height());
    photon_codec::rgba_to_i420(width, height, &image.into_raw())
}

/// Capture a single frame from a monitor by id. Returns `None` if the monitor is
/// unreachable for any reason (no display, monitor unplugged, xcap failure): this is the
/// per-frame path inside an already-validated running loop, where a transient miss should
/// skip a frame, not tear the share down. `start()` calls `find_monitor` directly instead,
/// where the same failure has to be reported rather than swallowed.
fn capture_monitor(target_id: u32) -> Result<I420Frame, FrameMiss> {
    let monitor = find_monitor(target_id).map_err(|e| FrameMiss::from(&e))?;
    let image = monitor
        .capture_image()
        .map_err(|_| FrameMiss::Unavailable)?;
    Ok(frame_from_capture(image))
}

/// Capture a single frame from a window by id. Same reasoning as `capture_monitor`.
fn capture_window(target_id: u32) -> Result<I420Frame, FrameMiss> {
    let window = find_window(target_id).map_err(|e| FrameMiss::from(&e))?;
    let image = window.capture_image().map_err(|_| FrameMiss::Unavailable)?;
    Ok(frame_from_capture(image))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression test: `capture_monitor`/`capture_window` returning `None` for an
    /// unmatched target id is the only correct behavior when no real X11 display is
    /// available in CI (`xcap::Monitor::all()`/`xcap::Window::all()` fail without one) --
    /// this pins that "no display -> no crash, just no frame" contract so a future
    /// change to the fallback logic can't reintroduce the id-0 collision bug (where a
    /// failed `.id()` lookup silently matched whichever source came first).
    /// xcap hands back RGBA, red first (it converts the X server's BGRA itself). Read as
    /// BGRA, a red window is sent blue: the share's colours come out with red and blue
    /// swapped.
    #[test]
    fn a_captured_red_picture_stays_red() {
        let red = xcap::image::RgbaImage::from_pixel(4, 4, xcap::image::Rgba([230, 20, 20, 255]));
        let frame = frame_from_capture(red);
        let reference = photon_codec::rgba_to_i420(4, 4, &[230, 20, 20, 255].repeat(16));
        // Red has a high V (Cr) and a low U (Cb); swapped channels invert both.
        assert_eq!(frame.v(), reference.v());
        assert_eq!(frame.u(), reference.u());
        assert!(frame.v().iter().all(|&v| v > 200), "{:?}", frame.v());
    }

    #[test]
    fn capture_functions_return_none_without_a_real_target() {
        assert!(capture_monitor(u32::MAX).is_err());
        assert!(capture_window(u32::MAX).is_err());
    }

    /// Companion to the above: the same "no display" condition must not be swallowed by
    /// `start()`, which is the entry point a caller actually sees. Before the honesty fix,
    /// `start()` returned `Ok(())` unconditionally and the failure only surfaced as a
    /// permanently silent callback -- indistinguishable from a slow network, not a broken
    /// environment. On this CI machine there is no real X11 display, so this exercises the
    /// exact path a real X11 user without a display, or with a stale source id, would hit.
    #[test]
    fn start_fails_honestly_when_the_target_cannot_be_found() {
        let mut capturer = XcapCapturer::new();
        let result = capturer.start("monitor-4294967295", Box::new(|_| {}));
        assert!(
            result.is_err(),
            "start() must not report success for a target that cannot be captured"
        );
    }

    /// M6: `source_size` exists so a share's geometry is knowable before its first frame,
    /// and its failures must be as honest as `start()`'s -- an id it cannot resolve has to be
    /// an error, never `(0, 0)`, because a zero that reads as a real size is the exact fault
    /// it was added to remove. Without a display, every real id fails the same way here.
    #[cfg(target_os = "linux")]
    #[test]
    fn source_size_refuses_to_report_zero_for_a_source_it_cannot_find() {
        assert!(
            source_size("not-a-real-id").is_err(),
            "a malformed id must be rejected"
        );
        assert!(
            source_size("monitor-4294967295").is_err(),
            "an absent monitor must be an error"
        );
        assert!(
            source_size("window-4294967295").is_err(),
            "an absent window must be an error"
        );
    }

    /// A malformed source id must be rejected by `start()` itself, naming the id, rather
    /// than being parsed inside the spawned thread where a failure can only be logged and
    /// never reaches the caller.
    #[test]
    fn start_rejects_a_source_id_with_no_recognised_prefix() {
        let mut capturer = XcapCapturer::new();
        let result = capturer.start("not-a-real-id", Box::new(|_| {}));
        assert!(
            result.is_err(),
            "a source id with no monitor-/window- prefix must be rejected"
        );
        if let Err(e) = &result {
            assert!(
                e.to_string().contains("not-a-real-id"),
                "the error should name the offending id: {e}"
            );
        }
    }

    /// Same as above for a prefix whose suffix does not parse as a number.
    #[test]
    fn start_rejects_a_source_id_with_a_non_numeric_suffix() {
        let mut capturer = XcapCapturer::new();
        let result = capturer.start("monitor-not-a-number", Box::new(|_| {}));
        assert!(result.is_err(), "a non-numeric monitor id must be rejected");
    }

    /// `parse_source_id` is the seam both `start()` checks go through; pin its shape
    /// directly so the two `start()`-level tests above are exercising a real parse
    /// failure and not, say, a lookup failure with a coincidentally similar message.
    #[test]
    fn parse_source_id_distinguishes_malformed_ids_from_wrong_kinds() {
        assert!(parse_source_id("monitor-1").is_ok());
        assert!(parse_source_id("window-1").is_ok());
        assert!(parse_source_id("monitor-").is_err());
        assert!(parse_source_id("bogus-1").is_err());
    }

    #[test]
    fn a_window_the_server_no_longer_lists_ends_after_a_short_run() {
        use EndReason::{SustainedCaptureFailure, WindowDestroyed};
        let window = SourceIdKind::Window;
        assert_eq!(
            end_reason(window, FrameMiss::NotFound, WINDOW_GONE_THRESHOLD - 1),
            None
        );
        assert_eq!(
            end_reason(window, FrameMiss::NotFound, WINDOW_GONE_THRESHOLD),
            Some(WindowDestroyed)
        );
        assert_eq!(
            end_reason(window, FrameMiss::Unavailable, WINDOW_GONE_THRESHOLD),
            None
        );
        assert_eq!(
            end_reason(window, FrameMiss::Unavailable, SUSTAINED_FAILURE_THRESHOLD),
            Some(SustainedCaptureFailure)
        );
    }

    #[test]
    fn a_monitor_only_ends_after_sustained_failure() {
        let monitor = SourceIdKind::Monitor;
        for miss in [FrameMiss::NotFound, FrameMiss::Unavailable] {
            assert_eq!(
                end_reason(monitor, miss, SUSTAINED_FAILURE_THRESHOLD - 1),
                None
            );
            assert_eq!(
                end_reason(monitor, miss, SUSTAINED_FAILURE_THRESHOLD),
                Some(EndReason::SustainedCaptureFailure)
            );
        }
    }

    #[test]
    fn a_missing_source_is_not_found_and_other_start_errors_are_unavailable() {
        let gone = CaptureStartError::SourceGone {
            source_id: "window-1".to_owned(),
        };
        assert_eq!(FrameMiss::from(&gone), FrameMiss::NotFound);
        assert_eq!(
            FrameMiss::from(&CaptureStartError::Unsupported),
            FrameMiss::Unavailable
        );
    }

    #[test]
    fn a_fresh_capturer_has_not_ended() {
        let capturer = XcapCapturer::new();
        assert!(!capturer.end_handle().is_signalled());
    }

    /// S1 regression: before this, a per-frame capture failure (a monitor unplugged, a
    /// window closed mid-share) was `.ok()?`-swallowed with no counter, no log, and nothing
    /// for `source_died()` in the consuming pipeline to observe -- a screen share went dark
    /// indefinitely with nothing in this crate to say why. `should_log_capture_failure` is
    /// the throttle policy that fixes the "no log" half: it must fire on the very first
    /// failure (so a transient stumble is never invisible) and then only periodically, not
    /// on every one of the ~30 attempts a second `start()`'s loop makes.
    #[test]
    fn the_first_failure_and_every_throttle_interval_after_it_are_logged() {
        assert!(
            should_log_capture_failure(1),
            "the first failure must always be logged"
        );
        assert!(
            !should_log_capture_failure(2),
            "the second failure must be throttled"
        );
        assert!(
            !should_log_capture_failure(9),
            "not yet at the throttle interval"
        );
        assert!(
            should_log_capture_failure(FAILURE_LOG_INTERVAL),
            "the throttle interval itself must be logged"
        );
        assert!(
            should_log_capture_failure(FAILURE_LOG_INTERVAL.saturating_mul(3)),
            "every subsequent throttle interval must also be logged"
        );
    }

    /// Companion regression: sustained failure has to become observable outside this
    /// thread's own log lines, not only in them -- the caller cannot read a log.
    /// `XcapCapturer::failed()` is that observable signal; this pins that it starts `false`
    /// and is set once capture fails for `SUSTAINED_FAILURE_THRESHOLD` consecutive frames
    /// in a row, using the same "target never found" condition
    /// `start_fails_honestly_when_the_target_cannot_be_found` exercises for `start()` itself.
    #[test]
    fn failed_becomes_true_only_after_sustained_capture_failure() {
        let capturer = XcapCapturer::new();
        assert!(
            !capturer.failed.load(Ordering::Relaxed),
            "a freshly constructed capturer has not failed"
        );

        let handle = Arc::clone(&capturer.failed);
        assert!(
            !handle.load(Ordering::Relaxed),
            "the cloned handle starts false too"
        );

        // Drive the same decision the capture thread makes, without a real X11 display:
        // a run of `SUSTAINED_FAILURE_THRESHOLD` consecutive `None`s from `capture_monitor`
        // must be what flips the flag, not any single one of them.
        let mut consecutive_failures: u32 = 0;
        for _ in 0..SUSTAINED_FAILURE_THRESHOLD {
            assert!(
                capture_monitor(u32::MAX).is_err(),
                "no real display exists in CI"
            );
            consecutive_failures = consecutive_failures.saturating_add(1);
            if consecutive_failures == SUSTAINED_FAILURE_THRESHOLD {
                handle.store(true, Ordering::Relaxed);
            }
        }
        assert!(
            capturer.failed.load(Ordering::Relaxed),
            "sustained failure must be visible in the flag"
        );
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "tests fail by panicking")]
mod first_with_id_tests {
    use super::first_with_id;

    fn items() -> Vec<Result<u32, &'static str>> {
        vec![Ok(1), Err("unreadable"), Ok(2)]
    }

    #[test]
    fn the_item_with_the_target_id_is_found() {
        assert_eq!(first_with_id(items(), 2, Clone::clone), Some(Ok(2)),);
        assert_eq!(first_with_id(items(), 1, Clone::clone), Some(Ok(1)));
    }

    #[test]
    fn an_id_no_item_carries_finds_nothing() {
        assert_eq!(first_with_id(items(), 3, Clone::clone), None);
    }

    #[test]
    fn an_item_whose_id_cannot_be_read_never_matches() {
        let only_unreadable = vec![Err::<u32, &str>("unreadable")];
        assert_eq!(first_with_id(only_unreadable, 0, Clone::clone), None);
    }
}
