//! The files of the speech model, and where they come from.
//!
//! The model is NVIDIA's `stt_en_fastconformer_hybrid_large_streaming_480ms`, trained on
//! telephone calls among much else, in the ONNX form that the sherpa-onnx project made of
//! it. Photon does not carry it: it is fetched when captions are first wanted.

/// One file of the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    /// SHA-256 of the whole file, in hexadecimal. A file that differs is never read.
    pub sha256: &'static str,
}

/// Finds the words' sounds: nearly all of the model.
pub const ENCODER: ModelFile = ModelFile {
    name: "encoder.int8.onnx",
    url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-streaming-fast-conformer-transducer-en-480ms-int8/resolve/df8ed95e44a70924450381e610770f9d656d1e15/encoder.int8.onnx",
    bytes: 131_507_603,
    sha256: "100c5616929a131b5b3c8c8ab0d83aaba2cdcae163acd8d190b4e5ffa5f7d051",
};

/// Remembers the words so far. The smaller 8-bit form uses an operation tract lacks.
pub const PREDICTOR: ModelFile = ModelFile {
    name: "decoder.onnx",
    url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-streaming-fast-conformer-transducer-en-480ms/resolve/eee6d8e3f81232fdd0fae89d0903fee8ce0109e8/decoder.onnx",
    bytes: 15_753_086,
    sha256: "9d377c50f3a5bfec5094f1054032e7201e471851aaafe8d1487b942ba9aada04",
};

/// Picks the next piece of a word from both.
pub const JOINER: ModelFile = ModelFile {
    name: "joiner.int8.onnx",
    url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-streaming-fast-conformer-transducer-en-480ms-int8/resolve/df8ed95e44a70924450381e610770f9d656d1e15/joiner.int8.onnx",
    bytes: 1_408_182,
    sha256: "d2d8e7290a6a8245a83ed211aa0dd8cdf8effb8a7c64fe392399561111b52f30",
};

/// The pieces of words the model writes with.
pub const PIECES: ModelFile = ModelFile {
    name: "tokens.txt",
    url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-streaming-fast-conformer-transducer-en-480ms-int8/resolve/df8ed95e44a70924450381e610770f9d656d1e15/tokens.txt",
    bytes: 11_896,
    sha256: "618dc110fc2213886b52e063ff42329bbdf37a266ca7705184090fa5f39f3131",
};

/// Every file of the model, the small ones first.
pub const ALL: &[ModelFile] = &[PIECES, JOINER, PREDICTOR, ENCODER];

/// Bytes of the whole model.
#[must_use]
pub fn total() -> u64 {
    ALL.iter().map(|file| file.bytes).sum()
}
