use image::RgbImage;
use image_analysis_core::{ImagePixelFormat, ImageView};
use image_analysis_embeddings::{ImageEmbedderBackend, OnnxImageEmbedder};
use model_runtime::{ModelBundle, ModelBundleFile, ModelBundleManifest, ModelTask};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::Duration;

use crate::config::Settings;
use crate::workers::media::embedder::ImageEmbedder;
use crate::workers::media::media::MediaFrame;
use crate::workers::media::models::{load_role_bundle, model_not_available, ModelRole};

const ONNX_EMBEDDING_TIMEOUT: Duration = Duration::from_secs(30);

/// Loading the ONNX Runtime library can hang when it is missing, so a timeout points there too.
pub(crate) const ONNX_TIMEOUT_HINT: &str =
    "if this happens every time, check that the ONNX Runtime library is installed or named in \
     ORT_DYLIB_PATH";

/// Every error of this stage starts with these words, so callers can recognise it.
pub const VISUAL_EMBEDDING_STAGE: &str = "visual embedding";

/// The error for work that needs visual vectors while the stage is switched off.
pub fn visual_embedding_switched_off() -> String {
    format!(
        "{VISUAL_EMBEDDING_STAGE} is switched off, so media cannot be compared by appearance; \
         switch it on with VISUAL_EMBEDDING_ENABLED or in the Models panel"
    )
}

pub trait VisualEmbeddingBackend: Send + Sync {
    fn model_name(&self) -> &str;
    fn vector_size(&self) -> usize;
    fn embed_image(&self, image: &RgbImage) -> Result<Vec<f32>, String>;

    fn embed_media(&self, frames: &[MediaFrame], motion_weight: f32) -> Result<Vec<f32>, String> {
        if frames.is_empty() {
            return Err(format!(
                "{VISUAL_EMBEDDING_STAGE} with `{}` failed: there is no frame to embed",
                self.model_name()
            ));
        }
        if frames.len() == 1 {
            return self.embed_image(&frames[0].image);
        }

        let mut vector = vec![0.0_f32; self.vector_size()];
        let total_weight = frames
            .iter()
            .map(|frame| frame.delay_ms.max(1) as f32)
            .sum::<f32>();
        for frame in frames {
            let frame_vector = self.embed_image(&frame.image)?;
            let weight = frame.delay_ms.max(1) as f32 / total_weight;
            for (index, value) in frame_vector.into_iter().enumerate().take(vector.len()) {
                vector[index] += value * weight;
            }
        }

        if motion_weight > 0.0 {
            let motion = LegacyColorEmbedder::new("motion", self.vector_size())
                .embed_media(frames, motion_weight)?;
            let motion_weight = motion_weight.clamp(0.0, 1.0);
            let content_weight = 1.0 - motion_weight;
            for index in 0..vector.len() {
                vector[index] = vector[index] * content_weight + motion[index] * motion_weight;
            }
        }

        normalize(&mut vector);
        Ok(vector)
    }
}

/// Colour statistics instead of a model. Only diagnostics, benchmarks and tests may use it for
/// whole results; the service never puts it in the place of the configured model.
#[derive(Clone, Debug)]
pub struct LegacyColorEmbedder {
    model_name: String,
    inner: ImageEmbedder,
    vector_size: usize,
}

impl LegacyColorEmbedder {
    pub fn new(model_name: impl Into<String>, vector_size: usize) -> Self {
        let model_name = model_name.into();
        Self {
            inner: ImageEmbedder::new(model_name.clone(), vector_size),
            model_name,
            vector_size,
        }
    }
}

impl VisualEmbeddingBackend for LegacyColorEmbedder {
    fn model_name(&self) -> &str {
        &self.model_name
    }

    fn vector_size(&self) -> usize {
        self.vector_size
    }

    fn embed_image(&self, image: &RgbImage) -> Result<Vec<f32>, String> {
        Ok(self.inner.encode(image))
    }

    fn embed_media(&self, frames: &[MediaFrame], motion_weight: f32) -> Result<Vec<f32>, String> {
        Ok(self.inner.encode_media(frames, motion_weight))
    }
}

type VisualRunner = OnnxImageEmbedder<runtime_onnx::OnnxSession>;

/// The configured ONNX model. It is loaded on first use; a failed load is tried again on the
/// next call, so a model that is downloaded or repaired later works without a restart.
pub struct OnnxVisualEmbedder {
    model_name: String,
    settings: Settings,
    runner: Mutex<Option<VisualRunner>>,
}

impl OnnxVisualEmbedder {
    pub fn new(settings: &Settings) -> Self {
        Self {
            model_name: settings.clip_model_name.clone(),
            settings: settings.clone(),
            runner: Mutex::new(None),
        }
    }

    fn load_runner(&self) -> Result<VisualRunner, String> {
        let model_path = &self.settings.visual_embedding_model_path;
        let preprocessor_path = &self.settings.visual_embedding_preprocessor_path;
        let bundle = match load_role_bundle(ModelRole::VisualEmbedding, &self.settings) {
            Ok(bundle) => bundle,
            Err(_) if model_path.is_file() && preprocessor_path.is_file() => {
                legacy_visual_embedding_bundle(
                    model_path,
                    preprocessor_path,
                    self.settings.visual_embedding_vector_size,
                )
            }
            Err(bundle_error) => {
                return Err(model_not_available(
                    ModelRole::VisualEmbedding,
                    &bundle_error,
                ))
            }
        };
        OnnxImageEmbedder::from_bundle(bundle)
            .map_err(|error| format!("the model could not be loaded: {error}"))
    }

    fn run(&self, image: &RgbImage) -> Result<Vec<f32>, String> {
        let view = rgb_image_view(image)?;
        let mut runner = self
            .runner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut loaded = match runner.take() {
            Some(loaded) => loaded,
            None => self.load_runner()?,
        };
        // Taken out while it runs: after a panic the next call loads a fresh session.
        let embedding = loaded.embed_image(&view);
        *runner = Some(loaded);
        embedding
            .map(|embedding| embedding.vector)
            .map_err(|error| error.to_string())
    }
}

impl VisualEmbeddingBackend for OnnxVisualEmbedder {
    fn model_name(&self) -> &str {
        &self.model_name
    }

    fn vector_size(&self) -> usize {
        self.settings.visual_embedding_vector_size
    }

    fn embed_image(&self, image: &RgbImage) -> Result<Vec<f32>, String> {
        self.run(image).map_err(|reason| {
            format!(
                "{VISUAL_EMBEDDING_STAGE} with `{}` failed: {reason}",
                self.model_name
            )
        })
    }
}

/// Limits how long callers wait for a model. A call that exceeds the limit cannot be stopped, so
/// calls made while it still runs fail at once instead of queueing behind it.
pub struct TimeLimitedVisualEmbedder<E> {
    inner: Arc<E>,
    timeout: Duration,
    overdue: Mutex<Weak<()>>,
}

impl<E: VisualEmbeddingBackend + 'static> TimeLimitedVisualEmbedder<E> {
    pub fn new(inner: E, timeout: Duration) -> Self {
        Self {
            inner: Arc::new(inner),
            timeout,
            overdue: Mutex::new(Weak::new()),
        }
    }

    fn run(
        &self,
        work: impl FnOnce(&E) -> Result<Vec<f32>, String> + Send + 'static,
    ) -> Result<Vec<f32>, String> {
        let failure = |reason: String| {
            format!(
                "{VISUAL_EMBEDDING_STAGE} with `{}` failed: {reason}",
                self.inner.model_name()
            )
        };
        if self.overdue().upgrade().is_some() {
            return Err(failure(format!(
                "an earlier call that took longer than {} seconds is still running",
                self.timeout.as_secs()
            )));
        }

        let running = Arc::new(());
        let still_running = Arc::downgrade(&running);
        let inner = self.inner.clone();
        run_with_timeout(self.timeout, move || {
            let _running = running;
            work(&inner)
        })
        .map_err(|error| {
            *self.overdue() = still_running;
            failure(error)
        })?
    }

    fn overdue(&self) -> std::sync::MutexGuard<'_, Weak<()>> {
        self.overdue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<E: VisualEmbeddingBackend + 'static> VisualEmbeddingBackend for TimeLimitedVisualEmbedder<E> {
    fn model_name(&self) -> &str {
        self.inner.model_name()
    }

    fn vector_size(&self) -> usize {
        self.inner.vector_size()
    }

    fn embed_image(&self, image: &RgbImage) -> Result<Vec<f32>, String> {
        let image = image.clone();
        self.run(move |inner| inner.embed_image(&image))
    }

    fn embed_media(&self, frames: &[MediaFrame], motion_weight: f32) -> Result<Vec<f32>, String> {
        let frames = frames.to_vec();
        self.run(move |inner| inner.embed_media(&frames, motion_weight))
    }
}

fn run_with_timeout<T>(
    timeout: Duration,
    run: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String>
where
    T: Send + 'static,
{
    let (sender, receiver) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = sender.send(run());
    });
    match receiver.recv_timeout(timeout) {
        Ok(output) => Ok(output),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(format!(
            "timed out after {} seconds; {ONNX_TIMEOUT_HINT}",
            timeout.as_secs()
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("ended without a result".to_string()),
    }
}

/// The embedder of the running service. Whether it is used is decided per run or query from
/// `visual_embedding_enabled`, because the Models panel can switch it at any time.
pub fn build_visual_embedder(settings: &Settings) -> Arc<dyn VisualEmbeddingBackend> {
    Arc::new(TimeLimitedVisualEmbedder::new(
        OnnxVisualEmbedder::new(settings),
        ONNX_EMBEDDING_TIMEOUT,
    ))
}

fn normalize(vector: &mut [f32]) {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > 0.0 {
        for value in vector {
            *value /= norm;
        }
    }
}

fn rgb_image_view(image: &RgbImage) -> Result<ImageView<'_>, String> {
    ImageView::packed(
        image.width(),
        image.height(),
        ImagePixelFormat::Rgb24,
        image.as_raw(),
    )
    .map_err(|error| error.to_string())
}

fn legacy_visual_embedding_bundle(
    model_path: &Path,
    preprocessor_path: &Path,
    vector_size: usize,
) -> ModelBundle {
    let mut files = BTreeMap::new();
    files.insert(
        "model.onnx".to_string(),
        bundle_file("model.onnx", model_path),
    );
    files.insert(
        "preprocessor_config.json".to_string(),
        bundle_file("preprocessor_config.json", preprocessor_path),
    );
    files.insert(
        "config.json".to_string(),
        ModelBundleFile {
            remote_path: "config.json".to_string(),
            local_path: legacy_config_path(model_path, vector_size)
                .to_string_lossy()
                .into_owned(),
            size_bytes: 0,
        },
    );
    ModelBundle {
        root: PathBuf::new(),
        manifest: ModelBundleManifest {
            schema_version: 1,
            name: "legacy-visual-embedding".to_string(),
            repo_id: "legacy/visual-embedding".to_string(),
            revision: "local".to_string(),
            task: ModelTask::ImageEmbedding,
            files,
        },
    }
}

fn legacy_config_path(model_path: &Path, vector_size: usize) -> PathBuf {
    let config_path = std::env::temp_dir().join(format!(
        "media-similarity-legacy-visual-embedding-{vector_size}.json"
    ));
    if !config_path.is_file() {
        let _ = std::fs::write(
            &config_path,
            format!(r#"{{"projection_dim":{vector_size}}}"#),
        );
    }
    if config_path.is_file() {
        config_path
    } else {
        model_path.with_file_name("config.json")
    }
}

fn bundle_file(remote_path: &str, local_path: &Path) -> ModelBundleFile {
    ModelBundleFile {
        remote_path: remote_path.to_string(),
        local_path: local_path.to_string_lossy().into_owned(),
        size_bytes: std::fs::metadata(local_path)
            .map(|metadata| metadata.len())
            .unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use image::{ImageBuffer, Rgb};

    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::Mutex;
    use std::time::Duration;

    use super::{
        build_visual_embedder, run_with_timeout, LegacyColorEmbedder, OnnxVisualEmbedder,
        TimeLimitedVisualEmbedder, VisualEmbeddingBackend,
    };
    use crate::config::Settings;

    fn settings_without_model() -> Settings {
        let missing = std::env::temp_dir().join("missing-visual-embedding-model");
        Settings {
            clip_model_name: "test-clip".to_string(),
            model_bundle_dir: missing.join("bundles"),
            visual_embedding_model_path: missing.join("model.onnx"),
            visual_embedding_preprocessor_path: missing.join("preprocessor.json"),
            visual_embedding_vector_size: 16,
            ..Settings::default()
        }
    }

    #[test]
    fn legacy_color_embedder_returns_normalized_vectors() {
        let image = ImageBuffer::from_pixel(8, 8, Rgb([200, 20, 40]));
        let embedder = LegacyColorEmbedder::new("test", 32);

        let vector = embedder.embed_image(&image).unwrap();

        assert_eq!(vector.len(), 32);
        let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 0.0001);
    }

    #[test]
    fn a_missing_model_is_an_error_that_names_it() {
        let image = ImageBuffer::from_pixel(4, 4, Rgb([10, 20, 30]));
        let embedder = build_visual_embedder(&settings_without_model());

        let error = embedder.embed_image(&image).unwrap_err();

        assert!(error.starts_with("visual embedding with `test-clip` failed"));
        assert!(error.contains("the model is not available"), "{error}");
        assert!(error.contains("/api/models/visual_embedding/download"));
    }

    #[test]
    fn a_failed_load_is_tried_again_with_the_files_that_exist_then() {
        let root = std::env::temp_dir().join(format!("visual-model-{}", uuid::Uuid::new_v4()));
        let settings = Settings {
            visual_embedding_model_path: root.join("model.onnx"),
            visual_embedding_preprocessor_path: root.join("preprocessor.json"),
            ..settings_without_model()
        };
        let image = ImageBuffer::from_pixel(4, 4, Rgb([10, 20, 30]));
        let embedder = OnnxVisualEmbedder::new(&settings);
        let missing = embedder.embed_image(&image).unwrap_err();

        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("model.onnx"), b"not a model").unwrap();
        std::fs::write(root.join("preprocessor.json"), b"not json").unwrap();
        let corrupt = embedder.embed_image(&image).unwrap_err();
        std::fs::remove_dir_all(&root).unwrap();

        assert!(missing.contains("the model is not available"), "{missing}");
        assert!(corrupt.contains("could not be loaded"), "{corrupt}");
    }

    #[test]
    fn media_without_frames_is_an_error() {
        let error = OnnxVisualEmbedder::new(&settings_without_model())
            .embed_media(&[], 0.2)
            .unwrap_err();

        assert!(error.contains("no frame to embed"), "{error}");
    }

    /// Answers a call only when the test says so.
    struct HeldEmbedder {
        release: Mutex<Receiver<()>>,
        finished: Sender<()>,
    }

    impl VisualEmbeddingBackend for HeldEmbedder {
        fn model_name(&self) -> &str {
            "held"
        }

        fn vector_size(&self) -> usize {
            1
        }

        fn embed_image(&self, _image: &image::RgbImage) -> Result<Vec<f32>, String> {
            self.release.lock().unwrap().recv().unwrap();
            self.finished.send(()).unwrap();
            Ok(vec![1.0])
        }
    }

    #[test]
    fn an_overdue_call_fails_later_calls_only_while_it_runs() {
        let (release, held) = channel();
        let (finished, has_finished) = channel();
        let embedder = TimeLimitedVisualEmbedder::new(
            HeldEmbedder {
                release: Mutex::new(held),
                finished,
            },
            Duration::from_secs(2),
        );
        let image = ImageBuffer::from_pixel(4, 4, Rgb([10, 20, 30]));

        let overdue = embedder.embed_image(&image).unwrap_err();
        let blocked = embedder.embed_image(&image).unwrap_err();
        release.send(()).unwrap();
        has_finished.recv().unwrap();
        while embedder.overdue().upgrade().is_some() {
            std::thread::yield_now();
        }
        release.send(()).unwrap();

        assert!(overdue.contains("`held` failed: timed out"), "{overdue}");
        assert!(blocked.contains("is still running"), "{blocked}");
        assert_eq!(embedder.embed_image(&image).unwrap(), vec![1.0]);
    }

    #[test]
    fn run_with_timeout_reports_slow_work() {
        let error = run_with_timeout(Duration::from_millis(1), || {
            std::thread::sleep(Duration::from_millis(20));
        })
        .unwrap_err();

        assert!(error.contains("timed out"));
    }
}
