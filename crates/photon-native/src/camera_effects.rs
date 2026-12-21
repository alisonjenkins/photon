//! The camera's background effect on this machine (spec 020 lane C1): the vendored person
//! model run by tract, then the CPU compositor.
//!
//! The model is loaded the first time any effect is made, not at start, and kept for the
//! rest of the run: each effect gets a clone that shares it. The model runs at most 15
//! times a second and not while the picture is still ([`MaskCadence`]); every picture is
//! composited with the latest mask.

use std::sync::{Arc, OnceLock};

use photon_api::camera_effects::{BlurStrength, Rgb};
use photon_camera_effects::{Background, CpuCompositor, MaskCadence, SegmentError, TractSegmenter};
use photon_platform::camera_effect::{Backdrop, CameraEffectBackends, EffectError, FrameEffect};
use photon_types::I420Frame;

/// Makes the camera's effects, loading the model once.
#[derive(Debug, Default)]
pub struct NativeCameraEffects {
    model: OnceLock<Result<TractSegmenter, SegmentError>>,
}

impl NativeCameraEffects {
    /// The one this process shares between calls, so the model is loaded once per run.
    #[must_use]
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<NativeCameraEffects>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(Arc::default))
    }

    fn segmenter(&self) -> Result<TractSegmenter, EffectError> {
        self.model
            .get_or_init(|| {
                let loaded = TractSegmenter::load();
                match &loaded {
                    Ok(_) => tracing::info!("camera.effect model loaded"),
                    Err(error) => tracing::warn!(%error, "camera.effect model did not load"),
                }
                loaded
            })
            .clone()
            .map_err(backend)
    }
}

impl CameraEffectBackends for NativeCameraEffects {
    fn effect(&self, backdrop: &Backdrop) -> Result<Box<dyn FrameEffect>, EffectError> {
        Ok(Box::new(NativeEffect {
            cadence: MaskCadence::new(self.segmenter()?),
            compositor: CpuCompositor::new(),
            backdrop: backdrop.clone(),
        }))
    }
}

fn backend(error: SegmentError) -> EffectError {
    EffectError::Backend {
        source: Box::new(error),
    }
}

/// One backdrop behind the person, for one camera.
struct NativeEffect {
    cadence: MaskCadence<TractSegmenter>,
    compositor: CpuCompositor,
    backdrop: Backdrop,
}

impl FrameEffect for NativeEffect {
    fn apply(&mut self, frame: &mut I420Frame) -> Result<(), EffectError> {
        let Some(mask) = self.cadence.mask_for(frame).map_err(backend)? else {
            return Ok(());
        };
        let background = match &self.backdrop {
            Backdrop::Blur { strong: true } => Background::Blur(BlurStrength::Strong),
            Backdrop::Blur { strong: false } => Background::Blur(BlurStrength::Light),
            &Backdrop::Colour { red, green, blue } => Background::Colour(Rgb { red, green, blue }),
            Backdrop::Picture(picture) => Background::Picture(picture),
        };
        self.compositor.composite(frame, mask, &background);
        Ok(())
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use super::*;

    /// A flat grey picture, the given brightness.
    fn flat(luma: u8, width: u32, height: u32) -> I420Frame {
        let pixels = usize::try_from(width * height).unwrap();
        let y = vec![luma; pixels];
        let uv = vec![128; pixels / 4];
        I420Frame::from_planes(width, height, &y, &uv, &uv, 0).unwrap()
    }

    #[test]
    fn every_backdrop_makes_an_effect_that_runs_and_keeps_the_size() {
        let backends = NativeCameraEffects::default();
        let picture = Arc::new(flat(200, 64, 36));
        for backdrop in [
            Backdrop::Blur { strong: false },
            Backdrop::Blur { strong: true },
            Backdrop::Colour {
                red: 0,
                green: 255,
                blue: 0,
            },
            Backdrop::Picture(picture),
        ] {
            let mut effect = backends.effect(&backdrop).unwrap();
            let mut frame = flat(90, 320, 180);
            effect.apply(&mut frame).unwrap();
            assert_eq!((frame.width(), frame.height()), (320, 180));
        }
    }

    #[test]
    fn an_empty_room_replaced_with_a_colour_becomes_that_colour() {
        let backends = NativeCameraEffects::default();
        let mut effect = backends
            .effect(&Backdrop::Colour {
                red: 255,
                green: 255,
                blue: 255,
            })
            .unwrap();
        let mut frame = flat(60, 320, 180);
        effect.apply(&mut frame).unwrap();
        let mean = frame.y().iter().map(|&v| u32::from(v)).sum::<u32>()
            / u32::try_from(frame.y().len()).unwrap();
        assert!(
            mean > 200,
            "the wall is replaced with white, mean luma {mean}"
        );
    }
}
