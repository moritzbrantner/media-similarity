//! What the API and the readiness checks report about each model role.

use std::path::PathBuf;

use model_runtime::{HuggingFaceModelSpec, ModelRuntimeError};
use serde::Serialize;

use super::bundles::{
    bundle_store, normalize_onnx_role_bundle, validate_onnx_role_bundle, validate_role_bundle,
};
use super::provenance::{bundle_provenance, ChecksumVerification, ModelProvenance};
use super::{
    audio_transcription_spec, face_detection_spec, face_embedding_spec, visual_embedding_spec,
    ModelRole,
};
use crate::config::Settings;

#[derive(Clone, Debug, Serialize)]
pub struct ModelRuntimeStatus {
    pub role: String,
    pub label: String,
    pub configured: String,
    pub cached: bool,
    pub active: bool,
    pub blocking: bool,
    pub required_action: Option<&'static str>,
    pub bundle_path: Option<String>,
    pub detail: Option<String>,
    pub options: Vec<ModelOption>,
    /// Recorded `<bundle root>/provenance.json`, if a download wrote one.
    pub provenance: Option<ModelProvenance>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    pub cached: bool,
    pub configured: bool,
}

/// Full status for every role, verifying cached files against recorded
/// provenance. Can hash whole bundles on a cold cache: call it from a
/// blocking context, never directly on an async worker.
pub fn model_statuses(settings: &Settings) -> Vec<ModelRuntimeStatus> {
    ModelRole::ALL
        .into_iter()
        .map(|role| model_status(role, settings))
        .collect()
}

/// Full status for one role; see [`model_statuses`] for the hashing cost.
pub fn model_status(role: ModelRole, settings: &Settings) -> ModelRuntimeStatus {
    model_status_with(role, settings, ChecksumVerification::Full)
}

/// Cheap status for readiness and preflight checks: same availability fields
/// and recorded provenance, but never hashes files. A checksum mismatch is
/// reported only when an earlier full status call already found it.
pub fn model_statuses_unverified(settings: &Settings) -> Vec<ModelRuntimeStatus> {
    ModelRole::ALL
        .into_iter()
        .map(|role| model_status_unverified(role, settings))
        .collect()
}

/// Cheap status for one role; see [`model_statuses_unverified`].
pub fn model_status_unverified(role: ModelRole, settings: &Settings) -> ModelRuntimeStatus {
    model_status_with(role, settings, ChecksumVerification::CachedOnly)
}

/// Hash every recorded bundle file once so later full status calls are served
/// from the hash cache. Intended for a background blocking task at startup.
pub fn warm_model_checksum_cache(settings: &Settings) {
    let _ = model_statuses(settings);
}

fn model_status_with(
    role: ModelRole,
    settings: &Settings,
    verification: ChecksumVerification,
) -> ModelRuntimeStatus {
    match role {
        ModelRole::VisualEmbedding => bundle_model_status(
            role,
            settings,
            visual_embedding_spec(),
            settings.visual_embedding_enabled,
            fallback_path(&settings.visual_embedding_model_path),
            verification,
        ),
        ModelRole::FaceDetection => bundle_model_status(
            role,
            settings,
            face_detection_spec(),
            settings.face_analysis_enabled,
            fallback_path(&settings.face_detection_model_path),
            verification,
        ),
        ModelRole::FaceEmbedding => bundle_model_status(
            role,
            settings,
            face_embedding_spec(),
            settings.face_analysis_enabled,
            fallback_path(&settings.face_embedding_model_path),
            verification,
        ),
        ModelRole::AudioTranscription => audio_model_status(settings, verification),
    }
}

fn bundle_model_status(
    role: ModelRole,
    settings: &Settings,
    spec: HuggingFaceModelSpec,
    enabled: bool,
    fallback_path: Option<PathBuf>,
    verification: ChecksumVerification,
) -> ModelRuntimeStatus {
    let store = bundle_store(settings);
    let revision = spec.revision_value().unwrap_or("main");
    let bundle = store
        .load(&spec.name, revision)
        .and_then(|bundle| normalize_onnx_role_bundle(bundle, role))
        .and_then(|bundle| validate_onnx_role_bundle(bundle, role));
    let bundle_error = match &bundle {
        Err(ModelRuntimeError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => Some(error.to_string()),
        Ok(_) => None,
    };
    let bundle = bundle.ok();
    let fallback_cached = fallback_path
        .as_ref()
        .map(|path| path.is_file())
        .unwrap_or(false);
    let cached = bundle.is_some() || fallback_cached;
    let bundle_path = bundle
        .as_ref()
        .map(|bundle| bundle.root.to_string_lossy().to_string())
        .or_else(|| fallback_path.map(|path| path.to_string_lossy().to_string()));
    let (provenance, provenance_note) = bundle
        .as_ref()
        .map(|bundle| bundle_provenance(bundle, verification))
        .unwrap_or((None, None));
    let detail = if bundle.is_some() {
        Some(format!("Using model bundle `{}`", spec.name))
    } else if fallback_cached {
        Some("Using legacy path-based model configuration".to_string())
    } else if let Some(error) = bundle_error {
        Some(format!(
            "Model bundle `{}` is malformed or incomplete in {}: {error}",
            spec.name,
            settings.model_bundle_dir.display()
        ))
    } else if enabled {
        Some(format!(
            "Model bundle `{}` is not cached in {}",
            spec.name,
            settings.model_bundle_dir.display()
        ))
    } else {
        Some("Role is disabled by configuration".to_string())
    };
    let detail = join_detail(detail, provenance_note);
    let missing_enabled_model = enabled && !cached;

    let blocking = matches!(
        role,
        ModelRole::VisualEmbedding | ModelRole::FaceDetection | ModelRole::FaceEmbedding
    ) && missing_enabled_model;

    ModelRuntimeStatus {
        role: role.as_str().to_string(),
        label: role.label().to_string(),
        configured: spec.name.clone(),
        cached,
        active: enabled && cached,
        blocking,
        required_action: missing_enabled_model.then_some("download"),
        bundle_path,
        detail,
        options: vec![ModelOption {
            id: spec.name.clone(),
            label: spec.repo_id_value().unwrap_or(&spec.name).to_string(),
            cached,
            configured: true,
        }],
        provenance,
    }
}

fn audio_model_status(
    settings: &Settings,
    verification: ChecksumVerification,
) -> ModelRuntimeStatus {
    let spec = audio_transcription_spec(settings);
    let store = bundle_store(settings);
    let revision = spec.revision_value().unwrap_or("main");
    let bundle = store
        .load(&spec.name, revision)
        .and_then(|bundle| validate_role_bundle(bundle, ModelRole::AudioTranscription));
    let bundle_error = match &bundle {
        Err(ModelRuntimeError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => Some(error.to_string()),
        Ok(_) => None,
    };
    let bundle = bundle.ok();
    let cached = bundle.is_some();
    let (provenance, provenance_note) = bundle
        .as_ref()
        .map(|bundle| bundle_provenance(bundle, verification))
        .unwrap_or((None, None));
    let missing_enabled_model = settings.audio_transcription_enabled && !cached;
    ModelRuntimeStatus {
        role: ModelRole::AudioTranscription.as_str().to_string(),
        label: ModelRole::AudioTranscription.label().to_string(),
        configured: spec.name.clone(),
        cached,
        active: settings.audio_transcription_enabled && cached,
        blocking: missing_enabled_model,
        required_action: missing_enabled_model.then_some("download"),
        bundle_path: bundle
            .as_ref()
            .map(|bundle| bundle.root.to_string_lossy().to_string()),
        detail: join_detail(
            if cached {
                Some(format!("Using native ASR model bundle `{}`", spec.name))
            } else if let Some(error) = bundle_error {
                Some(format!(
                    "Native ASR model bundle `{}` is malformed or incomplete in {}: {error}",
                    spec.name,
                    settings.model_bundle_dir.display()
                ))
            } else if settings.audio_transcription_enabled {
                Some(format!(
                "Native ASR model bundle `{}` is not cached in {}; download it before enabling transcription",
                spec.name,
                settings.model_bundle_dir.display()
            ))
            } else if !settings.audio_transcription_enabled {
                Some("Role is disabled by configuration".to_string())
            } else {
                None
            },
            provenance_note,
        ),
        options: vec![ModelOption {
            id: spec.name.clone(),
            label: spec.repo_id_value().unwrap_or(&spec.name).to_string(),
            cached,
            configured: true,
        }],
        provenance,
    }
}

fn fallback_path(path: &std::path::Path) -> Option<PathBuf> {
    path.is_file().then(|| path.to_path_buf())
}

fn join_detail(detail: Option<String>, note: Option<String>) -> Option<String> {
    match (detail, note) {
        (Some(detail), Some(note)) => Some(format!("{detail}; {note}")),
        (detail, note) => detail.or(note),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use model_runtime::{ModelBundleFile, ModelBundleManifest, ModelTask};

    use super::{model_status, ModelRole};
    use crate::config::Settings;

    #[test]
    fn missing_enabled_visual_model_is_blocking_and_downloadable() {
        let root =
            std::env::temp_dir().join(format!("image-sim-model-status-{}", std::process::id()));
        let settings = Settings {
            model_bundle_dir: root.join("bundles"),
            visual_embedding_enabled: true,
            visual_embedding_model_path: root.join("missing-model.onnx"),
            visual_embedding_preprocessor_path: root.join("missing-preprocessor.json"),
            ..Settings::default()
        };

        let status = model_status(ModelRole::VisualEmbedding, &settings);

        assert_eq!(status.role, "visual_embedding");
        assert!(!status.cached);
        assert!(!status.active);
        assert!(status.blocking);
        assert_eq!(status.required_action, Some("download"));
    }

    #[test]
    fn missing_enabled_audio_transcription_bundle_is_blocking_and_downloadable() {
        let root = std::env::temp_dir().join(format!(
            "audio-transcription-model-status-{}",
            std::process::id()
        ));
        let settings = Settings {
            model_bundle_dir: root.join("bundles"),
            audio_transcription_enabled: true,
            ..Settings::default()
        };

        let status = model_status(ModelRole::AudioTranscription, &settings);

        assert_eq!(status.role, "audio_transcription");
        assert_eq!(status.configured, "openai/whisper-large-v3-turbo");
        assert!(!status.cached);
        assert!(!status.active);
        assert!(status.blocking);
        assert_eq!(status.required_action, Some("download"));
        assert_eq!(status.options.len(), 1);
        assert_eq!(status.options[0].id, "openai/whisper-large-v3-turbo");
    }

    #[test]
    fn disabled_missing_visual_model_is_not_blocking() {
        let root = std::env::temp_dir().join(format!(
            "image-sim-model-status-disabled-{}",
            std::process::id()
        ));
        let settings = Settings {
            model_bundle_dir: root.join("bundles"),
            visual_embedding_enabled: false,
            visual_embedding_model_path: root.join("missing-model.onnx"),
            visual_embedding_preprocessor_path: root.join("missing-preprocessor.json"),
            ..Settings::default()
        };

        let status = model_status(ModelRole::VisualEmbedding, &settings);

        assert!(!status.cached);
        assert!(!status.active);
        assert!(!status.blocking);
        assert_eq!(status.required_action, None);
    }

    #[test]
    fn missing_bundle_file_is_not_reported_as_cached() {
        let root = std::env::temp_dir().join(format!(
            "image-sim-missing-bundle-file-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let bundle_root = root.join("bundles/opencv-yunet-onnx/main");
        std::fs::create_dir_all(bundle_root.join("files")).expect("create bundle files");
        std::fs::write(bundle_root.join("files/config.json"), b"{}").expect("write config");
        let manifest = ModelBundleManifest {
            schema_version: 1,
            name: "opencv-yunet-onnx".to_string(),
            repo_id: "opencv/face_detection_yunet".to_string(),
            revision: "main".to_string(),
            task: ModelTask::FaceDetection,
            files: BTreeMap::from([
                (
                    "config.json".to_string(),
                    ModelBundleFile {
                        remote_path: "config.json".to_string(),
                        local_path: "files/config.json".to_string(),
                        size_bytes: 2,
                    },
                ),
                (
                    "face_detection_yunet_2023mar.onnx".to_string(),
                    ModelBundleFile {
                        remote_path: "face_detection_yunet_2023mar.onnx".to_string(),
                        local_path: "files/missing.onnx".to_string(),
                        size_bytes: 5,
                    },
                ),
            ]),
        };
        std::fs::write(
            bundle_root.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).expect("encode manifest"),
        )
        .expect("write manifest");
        let settings = Settings {
            model_bundle_dir: root.join("bundles"),
            face_analysis_enabled: true,
            face_detection_model_path: root.join("missing-legacy-face-detector.onnx"),
            ..Settings::default()
        };

        let status = model_status(ModelRole::FaceDetection, &settings);

        assert!(!status.cached);
        assert!(!status.active);
        assert_eq!(status.required_action, Some("download"));
        assert!(status
            .detail
            .expect("detail")
            .contains("missing cached file"));
    }
}
