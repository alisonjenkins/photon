//! The camera's background effect on this machine (spec 020 lane C1): the vendored person
//! model run by tract, then the CPU compositor.
//!
//! The model is loaded the first time any effect is made, not at start, and kept for the
//! rest of the run: each effect gets a clone that shares it. The model runs at most 15
//! times a second and not while the picture is still ([`MaskCadence`]); every picture is
//! composited with the latest mask.

use std::sync::{Arc, OnceLock};

use photon_api::camera_effects::{BlurStrength, Rgb};
use photon_camera_effects::{
    Background, CpuCompositor, MaskCadence, SegmentError, TractSegmenter, cover,
};
use photon_platform::camera_effect::{
    Backdrop, CameraEffectBackends, EffectError, FrameEffect, InFront,
};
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
    fn effect(
        &self,
        backdrop: &Backdrop,
        in_front: InFront,
    ) -> Result<Box<dyn FrameEffect>, EffectError> {
        let everyone = in_front == InFront::Everyone;
        Ok(Box::new(NativeEffect {
            cadence: MaskCadence::new(self.segmenter()?).keeping_everyone(everyone),
            compositor: CpuCompositor::new(),
            backdrop: backdrop.clone(),
            fitted: None,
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
    /// A picture backdrop at the camera's size, scaled when the size changes rather than on
    /// every frame.
    fitted: Option<I420Frame>,
}

impl NativeEffect {
    /// Scale a picture backdrop to `size` unless it already is. Kept as `None` for the other
    /// backdrops, and for a size it cannot be scaled to.
    fn fit(&mut self, size: (u32, u32)) {
        let fits = |fitted: &I420Frame| (fitted.width(), fitted.height()) == size;
        if self.fitted.as_ref().is_some_and(fits) {
            return;
        }
        self.fitted = match &self.backdrop {
            Backdrop::Picture(picture) => cover(picture, size.0, size.1),
            Backdrop::Blur { .. } | Backdrop::Colour { .. } => None,
        };
    }
}

impl FrameEffect for NativeEffect {
    fn apply(&mut self, frame: &mut I420Frame) -> Result<(), EffectError> {
        self.fit((frame.width(), frame.height()));
        let Some(mask) = self.cadence.mask_for(frame).map_err(backend)? else {
            return Ok(());
        };
        let background = match &self.backdrop {
            Backdrop::Blur { strong: true } => Background::Blur(BlurStrength::Strong),
            Backdrop::Blur { strong: false } => Background::Blur(BlurStrength::Light),
            &Backdrop::Colour { red, green, blue } => Background::Colour(Rgb { red, green, blue }),
            Backdrop::Picture(picture) => {
                Background::Picture(self.fitted.as_ref().unwrap_or(picture))
            }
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
    clippy::suboptimal_flops,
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
            let mut effect = backends.effect(&backdrop, InFront::Nearest).unwrap();
            let mut frame = flat(90, 320, 180);
            effect.apply(&mut frame).unwrap();
            assert_eq!((frame.width(), frame.height()), (320, 180));
        }
    }

    /// A drawn head and shoulders centred at `centre` across a plain wall, 640x360, as a
    /// decoded camera JPEG arrives: with no time on it.
    fn person_at(centre: f32) -> I420Frame {
        let (width, height) = (640usize, 360usize);
        let shade = |x: f32, y: f32| {
            let head = ((x - centre) / 55.0).powi(2) + ((y - 130.0) / 70.0).powi(2) <= 1.0;
            let body = y >= 200.0 && (x - centre).abs() <= (y - 200.0).mul_add(1.2, 60.0);
            if head {
                170
            } else if body {
                60
            } else {
                150
            }
        };
        let luma: Vec<u8> = (0..width * height)
            .map(|at| shade(index(at % width), index(at / width)))
            .collect();
        let chroma = vec![128u8; (width / 2) * (height / 2)];
        I420Frame::from_planes(640, 360, &luma, &chroma, &chroma, 0).unwrap()
    }

    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "small test values"
    )]
    const fn index(at: usize) -> f32 {
        at as f32
    }

    fn luma_at(frame: &I420Frame, x: usize, y: usize) -> u8 {
        frame.y()[y * frame.y_stride() + x]
    }

    /// Alison's report (2026-12-21): the cut-out stayed where she first sat. Decoded camera
    /// pictures carry no time, and the effect read them all as the same moment.
    #[test]
    fn the_cut_out_follows_the_person_across_untimed_camera_pictures() {
        use photon_core::camera_effect::{CameraEffectControl, CameraEffectRunner};

        let control = Arc::new(CameraEffectControl::default());
        control.set_backends(Arc::new(NativeCameraEffects::default()));
        control.set(Some(Backdrop::Colour {
            red: 255,
            green: 255,
            blue: 255,
        }));
        let mut runner = CameraEffectRunner::new(control);
        assert!(runner.refresh());
        let start = std::time::Instant::now();
        let mut first = person_at(200.0);
        runner.apply(&mut first, start);
        let mut moved = person_at(440.0);
        runner.apply(&mut moved, start + std::time::Duration::from_millis(100));

        let (now_there, was_there) = (luma_at(&moved, 440, 300), luma_at(&moved, 200, 300));
        assert!(
            u16::from(now_there) + 50 < u16::from(was_there),
            "the person's new place is kept ({now_there}) and their old place is wall ({was_there})"
        );
    }

    #[test]
    fn an_empty_room_replaced_with_a_colour_becomes_that_colour() {
        let backends = NativeCameraEffects::default();
        let mut effect = backends
            .effect(
                &Backdrop::Colour {
                    red: 255,
                    green: 255,
                    blue: 255,
                },
                InFront::Nearest,
            )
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

    #[test]
    fn a_picture_is_fitted_again_when_the_camera_changes_size() {
        let mut effect = NativeEffect {
            cadence: MaskCadence::new(TractSegmenter::load().unwrap()),
            compositor: CpuCompositor::new(),
            backdrop: Backdrop::Picture(Arc::new(flat(200, 64, 36))),
            fitted: None,
        };
        for (width, height) in [(320, 180), (320, 180), (160, 120)] {
            let mut frame = flat(60, width, height);
            effect.apply(&mut frame).unwrap();
            let fitted = effect.fitted.as_ref().unwrap();
            assert_eq!((fitted.width(), fitted.height()), (width, height));
            assert!(luma_at(&frame, 0, 0) > 190, "the wall shows the picture");
        }
    }
}
