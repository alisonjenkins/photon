//! The person-finding model, run with `tract` (spec 020 T071).

use std::io::Cursor;

use photon_types::media::I420Frame;
use std::sync::Arc;

use tract_onnx::prelude::{
    Datum, Framework, InferenceFact, InferenceModelExt, IntoRunnable, TVec, Tensor,
    TypedRunnableModel, tvec,
};

use crate::grid::{Grid, Plane, byte};
use crate::mask::Mask;
use crate::model::{INPUT_HEIGHT, INPUT_WIDTH, SELFIE_LANDSCAPE_ONNX};
use crate::segmenter::{SegmentError, Segmenter};

type Plan = Arc<TypedRunnableModel>;

/// `MediaPipe` Selfie Segmentation (landscape, 256 x 144), loaded once and run per picture.
///
/// A clone shares the loaded model, so each effect gets its own without loading it again.
#[derive(Clone)]
pub struct TractSegmenter {
    plan: Plan,
}

impl std::fmt::Debug for TractSegmenter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TractSegmenter").finish_non_exhaustive()
    }
}

fn failed(error: impl std::fmt::Display) -> SegmentError {
    SegmentError {
        reason: format!("{error:#}"),
    }
}

impl TractSegmenter {
    /// Parse and optimise the vendored model. Costly (tens of milliseconds): done once, when
    /// an effect is first switched on.
    ///
    /// # Errors
    /// [`SegmentError`] when the model does not load, which a test guards against.
    pub fn load() -> Result<Self, SegmentError> {
        let (width, height) = (size(INPUT_WIDTH), size(INPUT_HEIGHT));
        // The file names its batch `batch_size` inside the graph as well as at the input; its
        // shape notes are dropped so the fixed batch of one set here holds throughout.
        let plan = tract_onnx::onnx()
            .with_ignore_value_info(true)
            .with_ignore_output_shapes(true)
            .model_for_read(&mut Cursor::new(SELFIE_LANDSCAPE_ONNX))
            .and_then(|model| {
                model.with_input_fact(
                    0,
                    InferenceFact::dt_shape(f32::datum_type(), tvec!(1, 3, height, width)),
                )
            })
            .and_then(InferenceModelExt::into_optimized)
            .and_then(IntoRunnable::into_runnable)
            .map_err(failed)?;
        Ok(Self { plan })
    }
}

/// Clears the upper halves of the CPU's vector registers, which tract's AVX kernels leave
/// full (tract-linalg 0.23.12 has no `vzeroupper`).
///
/// Until something clears them, every SSE instruction this thread runs waits on the
/// registers' old contents, and that is what the rest of Photon is compiled to. On a
/// Ryzen it made the compositor two to three times slower for every picture after a run of
/// the model.
#[cfg(target_arch = "x86_64")]
fn leave_avx() {
    fearless_simd::kernel!(
        fn clear(_avx: Avx2) {
            core::arch::x86_64::_mm256_zeroupper();
        }
    );
    if let Some(avx) = fearless_simd::Level::new().as_avx2() {
        clear(avx);
    }
}

#[cfg(not(target_arch = "x86_64"))]
const fn leave_avx() {}

fn size(pixels: u32) -> usize {
    usize::try_from(pixels).unwrap_or(0)
}

impl Segmenter for TractSegmenter {
    fn segment(&mut self, frame: &I420Frame) -> Result<Mask, SegmentError> {
        let (width, height) = (size(INPUT_WIDTH), size(INPUT_HEIGHT));
        let input = Tensor::from_shape(&[1, 3, height, width], &rgb_planes(frame, width, height))
            .map_err(failed)?;
        let outputs = self.plan.run(tvec!(input.into()));
        leave_avx();
        let outputs: TVec<_> = outputs.map_err(failed)?;
        let alpha = outputs
            .first()
            .ok_or_else(|| failed("the model gave no output"))?
            .to_plain_array_view::<f32>()
            .map_err(failed)?
            .iter()
            .map(|&p| byte(p * 255.0))
            .collect();
        Mask::new(INPUT_WIDTH, INPUT_HEIGHT, alpha)
            .ok_or_else(|| failed("the model's output is not 256 x 144"))
    }
}

/// `frame` shrunk to `width` x `height` as the model takes it: red, green and blue planes
/// one after the other, each 0..1, from studio-range BT.601.
fn rgb_planes(frame: &I420Frame, width: usize, height: usize) -> Vec<f32> {
    let luma_size = (size(frame.width()), size(frame.height()));
    let chroma_size = (luma_size.0.div_ceil(2), luma_size.1.div_ceil(2));
    let plane = |bytes, (w, h): (usize, usize), stride| Plane {
        bytes,
        width: w,
        height: h,
        stride,
    };
    let y = Grid::area(plane(frame.y(), luma_size, frame.y_stride()), width, height);
    let u = Grid::area(
        plane(frame.u(), chroma_size, frame.uv_stride()),
        width,
        height,
    );
    let v = Grid::area(
        plane(frame.v(), chroma_size, frame.uv_stride()),
        width,
        height,
    );
    let luma = y.map(|y| (y - 16.0) * 1.164);
    let red = luma.zip(&v, |l, v| l + 1.596 * (v - 128.0));
    let green = luma
        .zip(&u, |l, u| l - 0.392 * (u - 128.0))
        .zip(&v, |g, v| g - 0.813 * (v - 128.0));
    let blue = luma.zip(&u, |l, u| l + 2.017 * (u - 128.0));
    let unit = |grid: Grid| grid.map(|c| (c / 255.0).clamp(0.0, 1.0));
    let mut out = Vec::with_capacity(width.saturating_mul(height).saturating_mul(3));
    for grid in [unit(red), unit(green), unit(blue)] {
        out.extend(grid.values());
    }
    out
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_precision_loss,
    clippy::indexing_slicing,
    clippy::integer_division,
    clippy::integer_division_remainder_used,
    clippy::cast_possible_truncation,
    reason = "tests build fixed frames and fail loudly"
)]
mod tests {
    use photon_types::media::I420Frame;

    use super::TractSegmenter;
    use crate::segmenter::Segmenter;

    fn flat(width: u32, height: u32, y: u8) -> I420Frame {
        let luma = vec![y; (width * height) as usize];
        let chroma = vec![128; (width.div_ceil(2) * height.div_ceil(2)) as usize];
        I420Frame::from_planes(width, height, &luma, &chroma, &chroma, 0).expect("valid frame")
    }

    #[test]
    fn the_vendored_model_loads_and_answers_at_its_own_size() {
        let mut segmenter = TractSegmenter::load().expect("the model loads");
        let mask = segmenter.segment(&flat(1280, 720, 120)).expect("runs");
        assert_eq!((mask.width(), mask.height()), (256, 144));
    }

    /// A drawn head and shoulders in front of a plain wall, with the shape they cover.
    fn silhouette() -> (I420Frame, impl Fn(f32, f32) -> bool) {
        let (width, height) = (640usize, 360usize);
        let person = |x: f32, y: f32| {
            let head = ((x - 320.0) / 55.0).powi(2) + ((y - 130.0) / 70.0).powi(2) <= 1.0;
            let body = y >= 200.0 && (x - 320.0).abs() <= (y - 200.0).mul_add(1.2, 60.0);
            (head, body)
        };
        let mut luma = vec![150u8; width * height];
        for (at, pixel) in luma.iter_mut().enumerate() {
            match person((at % width) as f32, (at / width) as f32) {
                (true, _) => *pixel = 170,
                (false, true) => *pixel = 60,
                (false, false) => {}
            }
        }
        let (half_w, half_h) = (width / 2, height / 2);
        let mut u = vec![128u8; half_w * half_h];
        let mut v = vec![128u8; half_w * half_h];
        for at in 0..half_w * half_h {
            let (x, y) = (((at % half_w) * 2) as f32, ((at / half_w) * 2) as f32);
            match person(x, y) {
                (true, _) => (u[at], v[at]) = (110, 155),
                (false, true) => (u[at], v[at]) = (140, 120),
                (false, false) => {}
            }
        }
        let frame = I420Frame::from_planes(width as u32, height as u32, &luma, &u, &v, 0)
            .expect("valid frame");
        (frame, move |x, y| {
            let (head, body) = person(x, y);
            head || body
        })
    }

    /// The person the model finds overlaps the drawn one almost exactly (intersection over union, T071).
    #[test]
    fn the_person_found_matches_the_person_drawn() {
        let (frame, drawn) = silhouette();
        let mut segmenter = TractSegmenter::load().expect("the model loads");
        let mask = segmenter.segment(&frame).expect("runs");
        let (mut both, mut either) = (0u32, 0u32);
        for (at, &alpha) in mask.alpha().iter().enumerate() {
            // Each mask pixel covers 2.5 x 2.5 frame pixels; test its centre.
            let x = ((at % 256) as f32 + 0.5) * 2.5;
            let y = ((at / 256) as f32 + 0.5) * 2.5;
            let (found, there) = (alpha >= 128, drawn(x, y));
            both += u32::from(found && there);
            either += u32::from(found || there);
        }
        let iou = f64::from(both) / f64::from(either.max(1));
        assert!(iou >= 0.85, "IoU {iou:.3}");
    }

    /// An empty grey wall has nobody in it.
    #[test]
    fn an_empty_wall_is_background() {
        let mut segmenter = TractSegmenter::load().expect("the model loads");
        let mask = segmenter.segment(&flat(640, 360, 150)).expect("runs");
        let mean =
            mask.alpha().iter().map(|&a| f64::from(a)).sum::<f64>() / mask.alpha().len() as f64;
        assert!(mean < 64.0, "mean alpha {mean}");
    }
}
