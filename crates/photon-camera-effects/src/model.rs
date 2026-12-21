//! The vendored person-finding model (spec 020, lane C1).
//!
//! `MediaPipe` Selfie Segmentation, landscape variant, as float32 ONNX. Where it comes from,
//! its licence and its hash are recorded in `models/README.md`. The bytes are part of the
//! binary; the segmenter parses them only when an effect is first switched on in a call.

/// The model file, `models/selfie_segmentation_landscape.onnx`.
pub const SELFIE_LANDSCAPE_ONNX: &[u8] =
    include_bytes!("../models/selfie_segmentation_landscape.onnx");

/// The width of the picture the model takes, in pixels.
pub const INPUT_WIDTH: u32 = 256;

/// The height of the picture the model takes, in pixels.
pub const INPUT_HEIGHT: u32 = 144;

/// The name of the model's input: float32 `[batch, 3, 144, 256]`, RGB scaled to 0..1.
pub const INPUT_NAME: &str = "pixel_values";

/// The name of the model's output: float32 `[batch, 1, 144, 256]`, person probability.
pub const OUTPUT_NAME: &str = "alphas";

#[cfg(test)]
mod tests {
    use sha2::Digest;
    use sha2::Sha256;

    use super::*;

    /// The SHA-256 recorded in `models/README.md`.
    const RECORDED_SHA256: &str =
        "7a0adcfdb1715d3b0ff0f61486d8a181c33f4a208343a5abfccbc6540e872d24";

    fn hex(bytes: &[u8]) -> String {
        use std::fmt::Write as _;
        bytes.iter().fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
    }

    #[test]
    fn the_model_is_the_recorded_file() {
        assert_eq!(SELFIE_LANDSCAPE_ONNX.len(), 462_338);
        assert_eq!(hex(&Sha256::digest(SELFIE_LANDSCAPE_ONNX)), RECORDED_SHA256);
    }

    #[test]
    fn the_readme_records_the_same_hash() {
        let readme = include_str!("../models/README.md");
        assert!(readme.contains(RECORDED_SHA256));
    }

    #[test]
    fn the_input_and_output_names_are_in_the_graph() {
        // The ONNX protobuf stores names as plain strings, so a renamed input or output
        // shows up here before the segmenter fails to find it.
        let has = |needle: &[u8]| {
            SELFIE_LANDSCAPE_ONNX
                .windows(needle.len())
                .any(|window| window == needle)
        };
        assert!(has(INPUT_NAME.as_bytes()));
        assert!(has(OUTPUT_NAME.as_bytes()));
    }
}
