//! Find the `PipeWire` camera that really delivers pictures.

use std::time::{Duration, Instant};

use crate::fake_camera::FakeCameraError;
use crate::pipewire_capture::PipewireCapturer;
use crate::pipewire_nodes::PipewireVideoSource;
use crate::video_source::VideoSource;

/// How long a source has to produce its first frame.
///
/// Generous on purpose. A camera does not start when the format is agreed: an OBSBOT Tiny 2
/// on this machine negotiates in 170ms and then takes a further 1.9 seconds to deliver
/// anything, because the sensor has to wake, expose and settle. A tighter bound would give
/// up on a working camera and fall back for no reason, and the fallback is the worse path
/// -- it cannot be told which format to produce.
///
/// The cost of being generous is bounded: a stream that has actually failed reports an
/// error and is abandoned immediately, so this timeout is only ever waited out by a source
/// that is silent without saying why.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(10);

/// Wait for one frame, or say why it will not come.
///
/// Gives up early when the stream reports an error rather than waiting out the timeout: a
/// stream that has failed will not recover, and every second spent here is a second the
/// camera is not running on the path that would have worked.
fn wait_for_first_frame(capturer: &PipewireCapturer) -> Result<(), String> {
    let deadline = Instant::now().checked_add(FIRST_FRAME_TIMEOUT);
    while deadline.is_some_and(|d| Instant::now() < d) {
        if capturer.try_recv().is_some() {
            return Ok(());
        }
        if capturer.failed() {
            return Err("the stream failed after connecting".to_owned());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let (width, height) = capturer.size();
    if width > 0 && height > 0 {
        return Err(format!(
            "negotiated {width}x{height} and then delivered no frames"
        ));
    }
    Err("negotiated no usable format".to_owned())
}

/// The frame size to ask a `PipeWire` camera for, from a caller's optional width and height.
///
/// A caller that names neither gets [`crate::pipewire_capture::DEFAULT_CAPTURE_SIZE`], which
/// is what this negotiation asked for unconditionally until the size became a parameter. One
/// that names only a width gets that width with the default's height, rather than nothing:
/// half an answer is still a preference, and dropping it silently is how the page's
/// constraints came to have no effect for the life of the project.
pub fn requested_size(width: Option<u32>, height: Option<u32>) -> libspa::utils::Rectangle {
    let default = crate::pipewire_capture::DEFAULT_CAPTURE_SIZE;
    if width.is_none() && height.is_none() {
        return default;
    }
    libspa::utils::Rectangle {
        width: width.unwrap_or(default.width),
        height: height.unwrap_or(default.height),
    }
}

/// Start the first `PipeWire` source that actually delivers a frame.
///
/// A frame, not a format. Negotiating a size proves only that both ends agreed on what a
/// picture would look like, and a stream can do that and then fail on the buffers — which
/// is what an OBSBOT Tiny 2 does here, reporting a perfectly good 1280x720 and then
/// producing nothing at all. Accepting that leaves the camera silently dead: the log says
/// capture started, no frames ever arrive, and the `V4L2` path that would have worked is
/// never tried.
///
/// The cost is one frame, which is consumed to prove the stream is live and cannot be put
/// back. That is a fair price for knowing the difference between a working camera and a
/// convincing impression of one.
pub fn start_pipewire(
    target_fps: u32,
    target_size: libspa::utils::Rectangle,
    target: photon_codec::EncodeTarget,
    preferred_node: Option<u32>,
    wanted_name: Option<&str>,
) -> Result<VideoSource, String> {
    let mut sources = crate::pipewire_nodes::list_video_sources().map_err(|e| e.to_string())?;
    if let Some(name) = wanted_name {
        sources = only_named(sources, name).map_err(|e| e.to_string())?;
    }
    if sources.is_empty() {
        return Err("PipeWire offered no video sources".to_owned());
    }

    // The requested camera first, then the rest as fallbacks.
    //
    // Ordered rather than filtered, deliberately: a user who picked a camera that has since
    // been unplugged should still get a working call, and the alternative -- refusing --
    // trades a wrong camera for no camera. But taking a different one silently is this
    // codebase's oldest sin, so the substitution is logged as a substitution.
    let mut ordered: Vec<&PipewireVideoSource> = sources.iter().collect();
    if let Some(wanted) = preferred_node {
        ordered.sort_by_key(|s| u8::from(s.node_id != wanted));
        if !sources.iter().any(|s| s.node_id == wanted) {
            tracing::warn!(
                wanted_node = wanted,
                "the requested camera is not among PipeWire's sources; using another"
            );
        }
    }

    let mut last_error = String::new();
    for source in ordered {
        match PipewireCapturer::start_at(source.node_id, target_fps, target_size, target) {
            Ok(capturer) => match wait_for_first_frame(&capturer) {
                Ok(()) => {
                    let (width, height) = capturer.size();
                    tracing::info!(
                        node_id = source.node_id,
                        name = %source.description,
                        width,
                        height,
                        "Camera capture started via PipeWire"
                    );
                    return Ok(VideoSource::Pipewire(capturer));
                }
                Err(reason) => {
                    capturer.stop();
                    last_error =
                        format!("node {} ({}): {reason}", source.node_id, source.description);
                    tracing::warn!(reason = %last_error, "Skipping PipeWire source");
                }
            },
            Err(e) => {
                last_error = format!("node {}: {e}", source.node_id);
                tracing::warn!(reason = %last_error, "Skipping PipeWire source");
            }
        }
    }
    Err(last_error)
}

/// Keep only the named source.
///
/// # Errors
///
/// Returns [`FakeCameraError::MissingNode`] when no source has that name; the list is never
/// widened to the sources that are there.
fn only_named(
    sources: Vec<PipewireVideoSource>,
    name: &str,
) -> Result<Vec<PipewireVideoSource>, FakeCameraError> {
    let kept: Vec<_> = sources.into_iter().filter(|s| s.name == name).collect();
    if kept.is_empty() {
        Err(FakeCameraError::MissingNode(name.to_owned()))
    } else {
        Ok(kept)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn source(name: &str) -> PipewireVideoSource {
        PipewireVideoSource {
            node_id: 1,
            name: name.to_owned(),
            description: String::new(),
            device_path: None,
        }
    }

    #[test]
    fn a_missing_pipewire_name_never_widens_to_other_sources() {
        let sources = vec![source("real-webcam")];
        assert_eq!(
            only_named(sources, "fake-cam"),
            Err(FakeCameraError::MissingNode("fake-cam".to_owned()))
        );
    }

    #[test]
    fn the_named_pipewire_source_is_the_only_one_kept() {
        let kept = only_named(vec![source("real-webcam"), source("fake-cam")], "fake-cam")
            .expect("named source is present");
        assert_eq!(kept.len(), 1);
        assert_eq!(kept.first().map(|s| s.name.as_str()), Some("fake-cam"));
    }
}
