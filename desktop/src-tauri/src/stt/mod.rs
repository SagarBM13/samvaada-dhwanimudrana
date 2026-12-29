pub mod bleed;
pub mod processor;
pub mod text;
pub mod vad;

pub use processor::SttProcessor;

use crate::download::ModelFile;

/// Whisper model used for live and final transcription. Downloaded once on
/// first launch; transcription is fully offline afterwards.
pub const MODEL_ID: &str = "ggml-large-v3-turbo-q5_0";
pub const MODEL_FILE_NAME: &str = "ggml-large-v3-turbo-q5_0.bin";
pub const MODEL: ModelFile = ModelFile {
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
    sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    size_bytes: 574_041_195,
};
