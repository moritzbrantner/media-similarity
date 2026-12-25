//! Managed model bundles: which model each role uses, its download, provenance and status.

use std::str::FromStr;

use image_analysis_detection::FaceDetectionPreset;
use image_analysis_embeddings::{FaceEmbeddingPreset, ImageEmbeddingPreset};
use model_runtime::{HuggingFaceModelSpec, ModelTask};

use crate::config::Settings;

mod bundles;
mod provenance;
mod status;

pub use bundles::{download_role_bundle, load_role_bundle};
pub use provenance::{
    record_model_provenance, ModelProvenance, ModelProvenanceFile, PROVENANCE_FILE_NAME,
};
pub use status::{
    model_status, model_status_unverified, model_statuses, model_statuses_unverified,
    warm_model_checksum_cache, ModelOption, ModelRuntimeStatus,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModelRole {
    VisualEmbedding,
    FaceDetection,
    FaceEmbedding,
    AudioTranscription,
}

impl ModelRole {
    pub const ALL: [Self; 4] = [
        Self::VisualEmbedding,
        Self::FaceDetection,
        Self::FaceEmbedding,
        Self::AudioTranscription,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::VisualEmbedding => "visual_embedding",
            Self::FaceDetection => "face_detection",
            Self::FaceEmbedding => "face_embedding",
            Self::AudioTranscription => "audio_transcription",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::VisualEmbedding => "Visual embedding",
            Self::FaceDetection => "Face detection",
            Self::FaceEmbedding => "Face embedding",
            Self::AudioTranscription => "Audio transcription",
        }
    }
}

impl FromStr for ModelRole {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().replace('-', "_").as_str() {
            "visual_embedding" | "visual" => Ok(Self::VisualEmbedding),
            "face_detection" | "face_detector" => Ok(Self::FaceDetection),
            "face_embedding" | "face_embedder" => Ok(Self::FaceEmbedding),
            "audio_transcription" | "audio" | "transcription" | "whisper" => {
                Ok(Self::AudioTranscription)
            }
            other => Err(format!("Unknown model role `{other}`")),
        }
    }
}

pub fn role_spec(role: ModelRole) -> Result<HuggingFaceModelSpec, String> {
    role_spec_for_settings(role, &Settings::default())
}

pub fn role_spec_for_settings(
    role: ModelRole,
    settings: &Settings,
) -> Result<HuggingFaceModelSpec, String> {
    match role {
        ModelRole::VisualEmbedding => Ok(visual_embedding_spec()),
        ModelRole::FaceDetection => Ok(face_detection_spec()),
        ModelRole::FaceEmbedding => Ok(face_embedding_spec()),
        ModelRole::AudioTranscription => Ok(audio_transcription_spec(settings)),
    }
}

/// The error of a model that did not deliver: which stage, which model and why.
pub(crate) fn model_failure(
    role: ModelRole,
    settings: &Settings,
    reason: impl std::fmt::Display,
) -> String {
    let stage = role.as_str().replace('_', " ");
    match role_spec_for_settings(role, settings) {
        Ok(spec) => format!("{stage} with `{}` failed: {reason}", spec.name),
        Err(_) => format!("{stage} failed: {reason}"),
    }
}

/// The reason given when the files of a model are missing or unusable.
pub(crate) fn model_not_available(role: ModelRole, bundle_error: &str) -> String {
    format!(
        "the model is not available ({bundle_error}); download it in the Models panel or with \
         POST /api/models/{}/download",
        role.as_str()
    )
}

pub fn visual_embedding_spec() -> HuggingFaceModelSpec {
    ImageEmbeddingPreset::XenovaClipVitBasePatch32Onnx.model_spec()
}

pub fn face_detection_spec() -> HuggingFaceModelSpec {
    FaceDetectionPreset::OpenCvYuNet.model_spec()
}

pub fn face_embedding_spec() -> HuggingFaceModelSpec {
    FaceEmbeddingPreset::OpenCvSFace.model_spec()
}

pub fn audio_transcription_spec(settings: &Settings) -> HuggingFaceModelSpec {
    audio_transcription_spec_for_model(&settings.audio_transcription_model)
}

pub fn audio_transcription_spec_for_model(model_id: &str) -> HuggingFaceModelSpec {
    HuggingFaceModelSpec::new(model_id, ModelTask::SpeechRecognition)
        .file("config.json")
        .file("generation_config.json")
        .file("tokenizer.json")
        .file("preprocessor_config.json")
        .file("model.safetensors")
}

#[cfg(test)]
mod tests {
    use model_runtime::ModelTask;

    use super::{role_spec, ModelRole};

    #[test]
    fn visual_embedding_role_uses_image_embedding_onnx_task() {
        let spec = role_spec(ModelRole::VisualEmbedding).expect("visual embedding spec");

        assert_eq!(spec.task, ModelTask::ImageEmbedding);
    }
}
