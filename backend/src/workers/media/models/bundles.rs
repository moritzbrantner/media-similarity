//! Loading, downloading, repairing and validating cached model bundles.

use std::path::{Path, PathBuf};

use model_runtime::{
    HuggingFaceDownloader, ModelBundle, ModelBundleFile, ModelBundleStore, ModelRuntimeError,
    ModelTask,
};

use super::{role_spec_for_settings, ModelRole};
use crate::config::Settings;

pub fn bundle_store(settings: &Settings) -> ModelBundleStore {
    ModelBundleStore::new(settings.model_bundle_dir.clone()).downloader(model_downloader(settings))
}

pub fn model_downloader(settings: &Settings) -> HuggingFaceDownloader {
    let mut downloader = HuggingFaceDownloader::new().progress(false).max_retries(2);
    if let Some(cache_dir) = &settings.model_hf_cache_dir {
        downloader = downloader.cache_dir(cache_dir.clone());
    }
    if let Some(token) = &settings.model_hf_token {
        downloader = downloader.token(token.clone());
    }
    downloader
}

pub fn load_role_bundle(role: ModelRole, settings: &Settings) -> Result<ModelBundle, String> {
    let spec = role_spec_for_settings(role, settings)?;
    let revision = spec.revision_value().unwrap_or("main");
    bundle_store(settings)
        .load(&spec.name, revision)
        .and_then(|bundle| normalize_onnx_role_bundle(bundle, role))
        .and_then(|bundle| validate_role_bundle(bundle, role))
        .map_err(|error| error.to_string())
}

pub fn download_role_bundle(role: ModelRole, settings: &Settings) -> Result<ModelBundle, String> {
    let spec = role_spec_for_settings(role, settings)?;
    if let Ok(bundle) = load_role_bundle(role, settings) {
        return Ok(bundle);
    }
    bundle_store(settings)
        .overwrite(true)
        .download(&spec)
        .and_then(|bundle| normalize_onnx_role_bundle(bundle, role))
        .and_then(|bundle| validate_role_bundle(bundle, role))
        .map_err(|error| error.to_string())
}

pub(super) fn normalize_onnx_role_bundle(
    mut bundle: ModelBundle,
    role: ModelRole,
) -> model_runtime::Result<ModelBundle> {
    if role == ModelRole::AudioTranscription {
        return Ok(bundle);
    }

    let task = onnx_role_task(role);
    let mut changed = false;
    if bundle.manifest.task != task {
        bundle.manifest.task = task;
        changed = true;
    }
    if ensure_default_face_config(&mut bundle, role)? {
        changed = true;
    }
    if changed {
        let encoded = serde_json::to_vec_pretty(&bundle.manifest).map_err(|error| {
            model_runtime::ModelRuntimeError::Source(format!(
                "failed to encode normalized model manifest: {error}"
            ))
        })?;
        std::fs::write(bundle.manifest_path(), encoded)?;
    }
    Ok(bundle)
}

fn ensure_default_face_config(
    bundle: &mut ModelBundle,
    role: ModelRole,
) -> model_runtime::Result<bool> {
    if !matches!(role, ModelRole::FaceDetection | ModelRole::FaceEmbedding) {
        return Ok(false);
    }

    let relative_path = bundle
        .manifest
        .files
        .get("config.json")
        .map(|file| PathBuf::from(&file.local_path))
        .unwrap_or_else(|| Path::new("files").join("config.json"));
    let path = bundle.root.join(&relative_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut changed = false;
    if !path.is_file() {
        std::fs::write(&path, b"{}\n")?;
        changed = true;
    }

    let size_bytes = std::fs::metadata(&path)?.len();
    match bundle.manifest.files.get("config.json") {
        Some(file) if file.size_bytes == size_bytes => Ok(changed),
        _ => {
            bundle.manifest.files.insert(
                "config.json".to_string(),
                ModelBundleFile {
                    remote_path: "config.json".to_string(),
                    local_path: path_to_manifest_string(&relative_path),
                    size_bytes,
                },
            );
            Ok(true)
        }
    }
}

pub(super) fn validate_onnx_role_bundle(
    bundle: ModelBundle,
    role: ModelRole,
) -> model_runtime::Result<ModelBundle> {
    if role == ModelRole::AudioTranscription {
        return Ok(bundle);
    }

    for (remote_path, file) in &bundle.manifest.files {
        let local_path = bundle.root.join(&file.local_path);
        if !local_path.is_file() {
            return Err(ModelRuntimeError::Source(format!(
                "model bundle `{}` is missing cached file `{remote_path}` at {}",
                bundle.manifest.name,
                local_path.display()
            )));
        }
    }

    let onnx_count = bundle
        .manifest
        .files
        .values()
        .filter(|file| {
            Path::new(&file.remote_path)
                .extension()
                .and_then(|value| value.to_str())
                == Some("onnx")
        })
        .count();
    if onnx_count != 1 {
        return Err(ModelRuntimeError::Source(format!(
            "model bundle `{}` must contain exactly one `.onnx` model file, found {onnx_count}",
            bundle.manifest.name
        )));
    }

    Ok(bundle)
}

pub(super) fn validate_role_bundle(
    bundle: ModelBundle,
    role: ModelRole,
) -> model_runtime::Result<ModelBundle> {
    if role == ModelRole::AudioTranscription {
        return validate_audio_transcription_bundle(bundle);
    }

    validate_onnx_role_bundle(bundle, role)
}

fn validate_audio_transcription_bundle(bundle: ModelBundle) -> model_runtime::Result<ModelBundle> {
    if bundle.manifest.task != ModelTask::SpeechRecognition {
        return Err(ModelRuntimeError::Source(format!(
            "native ASR model bundle `{}` must use speech_recognition task",
            bundle.manifest.name
        )));
    }
    for remote_path in [
        "config.json",
        "generation_config.json",
        "tokenizer.json",
        "preprocessor_config.json",
        "model.safetensors",
    ] {
        match bundle.file_path(remote_path) {
            Some(path) if path.is_file() => {}
            Some(path) => {
                return Err(ModelRuntimeError::Source(format!(
                    "native ASR model bundle `{}` is missing cached file `{remote_path}` at {}",
                    bundle.manifest.name,
                    path.display()
                )));
            }
            None => {
                return Err(ModelRuntimeError::Source(format!(
                    "native ASR model bundle `{}` is missing manifest entry `{remote_path}`",
                    bundle.manifest.name
                )));
            }
        }
    }
    Ok(bundle)
}

fn onnx_role_task(role: ModelRole) -> ModelTask {
    match role {
        ModelRole::VisualEmbedding => ModelTask::ImageEmbedding,
        ModelRole::FaceDetection => ModelTask::FaceDetection,
        ModelRole::FaceEmbedding => ModelTask::FaceEmbedding,
        ModelRole::AudioTranscription => {
            ModelTask::Custom(ModelRole::AudioTranscription.as_str().to_string())
        }
    }
}

fn path_to_manifest_string(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use model_runtime::{ModelBundle, ModelBundleFile, ModelBundleManifest, ModelTask};

    use super::{normalize_onnx_role_bundle, ModelRole};

    #[test]
    fn normalize_visual_bundle_repairs_legacy_role_task() {
        let root = std::env::temp_dir().join(format!(
            "image-sim-model-task-normalize-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create bundle root");
        let manifest = ModelBundleManifest {
            schema_version: 1,
            name: "xenova-clip-vit-base-patch32-onnx".to_string(),
            repo_id: "Xenova/clip-vit-base-patch32".to_string(),
            revision: "main".to_string(),
            task: ModelTask::Custom("visual_embedding".to_string()),
            files: BTreeMap::new(),
        };
        std::fs::write(
            root.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).expect("encode manifest"),
        )
        .expect("write manifest");
        let bundle = ModelBundle { root, manifest };

        let bundle =
            normalize_onnx_role_bundle(bundle, ModelRole::VisualEmbedding).expect("normalize");

        assert_eq!(bundle.manifest.task, ModelTask::ImageEmbedding);
    }

    #[test]
    fn normalize_face_detection_bundle_adds_default_config() {
        let root = std::env::temp_dir().join(format!(
            "image-sim-face-config-normalize-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("files")).expect("create bundle files");
        std::fs::write(root.join("files/model.onnx"), b"model").expect("write model");
        let manifest = ModelBundleManifest {
            schema_version: 1,
            name: "opencv-yunet-onnx".to_string(),
            repo_id: "opencv/face_detection_yunet".to_string(),
            revision: "main".to_string(),
            task: ModelTask::FaceDetection,
            files: BTreeMap::from([(
                "face_detection_yunet_2023mar.onnx".to_string(),
                ModelBundleFile {
                    remote_path: "face_detection_yunet_2023mar.onnx".to_string(),
                    local_path: "files/model.onnx".to_string(),
                    size_bytes: 5,
                },
            )]),
        };
        let bundle = ModelBundle { root, manifest };

        let bundle =
            normalize_onnx_role_bundle(bundle, ModelRole::FaceDetection).expect("normalize");

        let config_path = bundle.file_path("config.json").expect("config path");
        assert!(config_path.is_file());
        assert_eq!(
            std::fs::read_to_string(config_path).expect("read config"),
            "{}\n"
        );
    }
}
