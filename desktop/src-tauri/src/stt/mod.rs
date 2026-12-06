pub mod buffer;
pub mod processor;

pub use processor::SttProcessor;

use crate::download::ModelFile;

/// Whisper model used for live and final transcription. Downloaded once on
/// first launch; transcription is fully offline afterwards.
pub const MODEL_ID: &str = "ggml-small-q5_1";
pub const MODEL_FILE_NAME: &str = "ggml-small-q5_1.bin";
pub const MODEL: ModelFile = ModelFile {
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
    sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    size_bytes: 190_085_487,
};
