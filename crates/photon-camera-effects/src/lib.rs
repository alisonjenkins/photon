//! The camera's background effects (spec 020, lane C1).
//!
//! A segmenter says where the person is as a small [`Mask`]; the [`CpuCompositor`] sharpens
//! that mask against the frame's own edges and puts a blurred, plain or pictured background
//! behind the person, in place, on the I420 frame the encoder is about to take. It is pure
//! Rust with no `unsafe`, so it builds for the browser too.

// `mul_add` is a single instruction only where the target has FMA; on baseline x86-64 and
// wasm it is a library call, several times slower than a multiply and an add, on every
// pixel of every frame.
#![allow(
    clippy::suboptimal_flops,
    reason = "mul_add is a library call without FMA, and this runs per pixel"
)]

pub mod compositor;
mod grid;
mod guided;
pub mod mask;
pub mod model;
pub mod segmenter;
pub mod tract;

pub use compositor::{Background, CpuCompositor, cover};
pub use mask::Mask;
pub use segmenter::{MaskCadence, SegmentError, Segmenter};
pub use tract::TractSegmenter;
