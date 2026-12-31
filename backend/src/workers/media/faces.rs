use image::RgbImage;
use image_analysis_core::{ImagePixelFormat, ImageView};
use image_analysis_detection::{
    FaceBox as SharedFaceBox, FaceDetection as SharedFaceDetection, FaceDetectorBackend,
    OnnxFaceDetectionOptions, OnnxFaceDetector,
};
use image_analysis_embeddings::{FaceEmbedderBackend, OnnxFaceEmbedder};
use model_runtime::{ModelBundle, ModelBundleFile, ModelBundleManifest, ModelTask};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::config::Settings;
use crate::domain::models::{FaceBoxPayload, FaceDetectionPayload, PersonSummary};
use crate::storage::MediaVectorStore;
use crate::workers::media::media::DecodedMedia;
use crate::workers::media::models::{
    face_detection_spec, face_embedding_spec, load_role_bundle, model_failure, model_not_available,
    ModelRole,
};
use crate::workers::media::persons::{assign_person, face_point_payload, summarize_people};
use crate::workers::media::visual_embedding::ONNX_TIMEOUT_HINT;

const FACE_ANALYSIS_TIMEOUT: Duration = Duration::from_secs(30);
const FACE_ANALYSIS_POLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceAnalysis {
    pub faces: Vec<FaceDetectionPayload>,
    pub person_clusters: Vec<PersonSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DetectedFace {
    pub face_id: String,
    pub frame_index: usize,
    pub bbox: FaceBox,
    pub confidence: f32,
    pub embedding: Vec<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// What face analysis knows about a media item.
#[derive(Clone, Debug, PartialEq)]
pub enum MediaFaces {
    /// The face models looked at the whole item: these are all of its faces, possibly none.
    Analyzed(Vec<DetectedFace>),
    /// The item was not looked at, because face analysis is switched off or it is audio. Nothing
    /// is known about its faces.
    NotAnalyzed,
}

/// Finds the faces of a media item with the face models. Nothing is stored. An item without faces
/// is an ordinary answer, and so is one that was not looked at. A model that fails or is too slow
/// and a cancelled job are errors.
pub async fn detect_media_faces(
    settings: &Settings,
    media: &DecodedMedia,
    media_id: &str,
    is_cancelled: impl FnMut() -> bool,
) -> Result<MediaFaces, String> {
    if !settings.face_analysis_enabled || media.kind.as_str() == "audio" {
        return Ok(MediaFaces::NotAnalyzed);
    }

    let analysis_settings = settings.clone();
    let analysis_media = media.clone();
    let analysis_media_id = media_id.to_string();
    let (sender, receiver) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let detector = FaceDetector::new(&analysis_settings);
        let embedder = FaceEmbedder::new(&analysis_settings);
        let result =
            FaceAnalyzer::new(detector, embedder).analyze(&analysis_media, &analysis_media_id);
        let _ = sender.send(result);
    });

    analyzed_faces(
        receive_face_analysis_result(receiver, FACE_ANALYSIS_TIMEOUT, is_cancelled).await,
    )
}

/// The faces of an analysis that ran to its end. One that was cancelled, was too slow or failed is
/// an error and never an item without faces: the stored faces of such an item must stay.
fn analyzed_faces(
    finished: Result<Result<Vec<DetectedFace>, String>, FaceAnalysisWorkerError>,
) -> Result<MediaFaces, String> {
    let faces = finished.map_err(|error| match error {
        FaceAnalysisWorkerError::Cancelled => "job cancelled".to_string(),
        FaceAnalysisWorkerError::TimedOut(timeout) => format!(
            "face detection and embedding with `{}` and `{}` failed: timed out after {} \
             seconds; {ONNX_TIMEOUT_HINT}",
            face_detection_spec().name,
            face_embedding_spec().name,
            timeout.as_secs()
        ),
        FaceAnalysisWorkerError::Disconnected => format!(
            "face detection and embedding with `{}` and `{}` failed: ended without a result",
            face_detection_spec().name,
            face_embedding_spec().name
        ),
    })??;
    Ok(MediaFaces::Analyzed(faces))
}

/// Assigns the faces of an analysed media item to people and makes its stored face points match
/// them: every face found is written, and the face points the item had for other faces are
/// removed once all of them are written. An item that was not analysed keeps its face points.
pub async fn store_media_faces(
    settings: &Settings,
    store: &dyn MediaVectorStore,
    faces: MediaFaces,
    media_id: &str,
    source_uri: Option<String>,
    source_item_uri: Option<String>,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<FaceAnalysis, String> {
    let MediaFaces::Analyzed(faces) = faces else {
        return Ok(FaceAnalysis::default());
    };
    let mut payload_faces = Vec::new();
    for face in faces {
        if is_cancelled() {
            return Err("job cancelled".to_string());
        }
        let assignment =
            assign_person(store, settings, &face.face_id, face.embedding.clone()).await?;
        if is_cancelled() {
            return Err("job cancelled".to_string());
        }

        let payload = FaceDetectionPayload {
            face_id: face.face_id,
            media_id: media_id.to_string(),
            frame_index: face.frame_index,
            bbox: face.bbox.into(),
            confidence: face.confidence,
            person_id: Some(assignment.person_id.clone()),
            person_label: assignment.person_label.clone(),
        };
        let point = face_point_payload(
            &payload,
            &assignment,
            source_uri.clone(),
            source_item_uri.clone(),
        );
        store
            .upsert_face(&point, face.embedding)
            .await
            .map_err(|error| format!("could not store face `{}`: {error}", payload.face_id))?;
        payload_faces.push(payload);
    }
    if is_cancelled() {
        return Err("job cancelled".to_string());
    }
    remove_faces_not_found_again(store, media_id, &payload_faces).await?;

    let person_clusters = summarize_people(&payload_faces);
    Ok(FaceAnalysis {
        faces: payload_faces,
        person_clusters,
    })
}

/// Removes the face points of `media_id` whose faces its latest analysis did not find again.
/// Left in the store they would keep voting when later faces are assigned to people.
async fn remove_faces_not_found_again(
    store: &dyn MediaVectorStore,
    media_id: &str,
    found: &[FaceDetectionPayload],
) -> Result<(), String> {
    let stored = store
        .scroll_face_points_by_media_ids(&[media_id.to_string()])
        .await
        .map_err(|error| format!("could not look up the stored faces of `{media_id}`: {error}"))?;
    let gone = stored
        .into_iter()
        .filter(|point| {
            let face_id = point
                .payload
                .as_ref()
                .and_then(|payload| payload.get("face_id"))
                .and_then(Value::as_str);
            !found
                .iter()
                .any(|face| Some(face.face_id.as_str()) == face_id)
        })
        .map(|point| point.id)
        .collect::<Vec<_>>();
    if gone.is_empty() {
        return Ok(());
    }
    store.delete_points(&gone).await.map_err(|error| {
        format!("could not remove the faces that are gone from `{media_id}`: {error}")
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FaceAnalysisWorkerError {
    Cancelled,
    TimedOut(Duration),
    Disconnected,
}

async fn receive_face_analysis_result(
    receiver: mpsc::Receiver<Result<Vec<DetectedFace>, String>>,
    timeout: Duration,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Result<Vec<DetectedFace>, String>, FaceAnalysisWorkerError> {
    let started_at = Instant::now();
    loop {
        if is_cancelled() {
            return Err(FaceAnalysisWorkerError::Cancelled);
        }
        match receiver.try_recv() {
            Ok(result) => return Ok(result),
            Err(mpsc::TryRecvError::Empty) if started_at.elapsed() >= timeout => {
                return Err(FaceAnalysisWorkerError::TimedOut(timeout));
            }
            Err(mpsc::TryRecvError::Empty) => {
                tokio::time::sleep(FACE_ANALYSIS_POLL_INTERVAL).await;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err(FaceAnalysisWorkerError::Disconnected);
            }
        }
    }
}

pub struct FaceAnalyzer {
    detector: FaceDetector,
    embedder: FaceEmbedder,
}

impl FaceAnalyzer {
    pub fn new(detector: FaceDetector, embedder: FaceEmbedder) -> Self {
        Self { detector, embedder }
    }

    pub fn analyze(
        &self,
        media: &DecodedMedia,
        media_id: &str,
    ) -> Result<Vec<DetectedFace>, String> {
        let mut faces = Vec::new();
        for (frame_index, frame) in media
            .sampled_frames
            .iter()
            .take(self.detector.max_frames)
            .enumerate()
        {
            for (face_index, detection) in
                self.detector.detect(&frame.image)?.into_iter().enumerate()
            {
                let bbox = FaceBox::from_shared(&detection.bbox);
                let embedding = self.embedder.embed_face(&frame.image, &detection)?;
                let candidate = DetectedFace {
                    face_id: format!("{media_id}#face={frame_index}-{face_index}"),
                    frame_index,
                    bbox,
                    confidence: detection.confidence,
                    embedding,
                };
                if !is_duplicate_face(&candidate, &faces, self.detector.cluster_threshold) {
                    faces.push(candidate);
                }
            }
        }
        Ok(faces)
    }
}

pub struct FaceDetector {
    model_path: std::path::PathBuf,
    settings: Settings,
    min_confidence: f32,
    max_frames: usize,
    cluster_threshold: f32,
    runner: std::sync::OnceLock<
        std::sync::Mutex<Result<OnnxFaceDetector<runtime_onnx::OnnxSession>, String>>,
    >,
}

impl FaceDetector {
    pub fn new(settings: &Settings) -> Self {
        Self {
            model_path: settings.face_detection_model_path.clone(),
            settings: settings.clone(),
            min_confidence: settings.face_detection_min_confidence,
            max_frames: settings.face_max_frames_per_media,
            cluster_threshold: settings.face_cluster_threshold,
            runner: std::sync::OnceLock::new(),
        }
    }

    pub fn detect(&self, image: &RgbImage) -> Result<Vec<SharedFaceDetection>, String> {
        self.run(image)
            .map_err(|reason| model_failure(ModelRole::FaceDetection, &self.settings, reason))
    }

    fn run(&self, image: &RgbImage) -> Result<Vec<SharedFaceDetection>, String> {
        let model_path = self.model_path.clone();
        let min_confidence = self.min_confidence;
        let settings = self.settings.clone();
        let mut runner = self
            .runner
            .get_or_init(|| {
                let options = OnnxFaceDetectionOptions {
                    score_threshold: min_confidence,
                    ..OnnxFaceDetectionOptions::default()
                };
                let runner = load_role_bundle(ModelRole::FaceDetection, &settings)
                    .and_then(|bundle| {
                        OnnxFaceDetector::from_bundle(bundle).map_err(|error| error.to_string())
                    })
                    .or_else(|bundle_error| {
                        if model_path.is_file() {
                            let runner = runtime_onnx::OnnxSession::from_file(&model_path)
                                .map_err(|error| error.to_string())?;
                            OnnxFaceDetector::with_options(options, runner)
                                .map_err(|error| error.to_string())
                        } else {
                            Err(model_not_available(ModelRole::FaceDetection, &bundle_error))
                        }
                    });
                std::sync::Mutex::new(runner)
            })
            .lock()
            .map_err(|_| "face detection runner mutex was poisoned".to_string())?;
        let runner = runner.as_mut().map_err(|error| error.clone())?;
        let view = rgb_image_view(image)?;
        runner
            .detect_faces(&view)
            .map_err(|error| error.to_string())
    }
}

pub struct FaceEmbedder {
    model_path: std::path::PathBuf,
    settings: Settings,
    vector_size: usize,
    runner: std::sync::OnceLock<
        std::sync::Mutex<Result<OnnxFaceEmbedder<runtime_onnx::OnnxSession>, String>>,
    >,
}

impl FaceEmbedder {
    pub fn new(settings: &Settings) -> Self {
        Self {
            model_path: settings.face_embedding_model_path.clone(),
            settings: settings.clone(),
            vector_size: settings.face_embedding_vector_size,
            runner: std::sync::OnceLock::new(),
        }
    }

    pub fn embed_face(
        &self,
        image: &RgbImage,
        detection: &SharedFaceDetection,
    ) -> Result<Vec<f32>, String> {
        self.run(image, detection)
            .map_err(|reason| model_failure(ModelRole::FaceEmbedding, &self.settings, reason))
    }

    fn run(&self, image: &RgbImage, detection: &SharedFaceDetection) -> Result<Vec<f32>, String> {
        let model_path = self.model_path.clone();
        let vector_size = self.vector_size;
        let settings = self.settings.clone();
        let mut runner = self
            .runner
            .get_or_init(|| {
                let runner = load_role_bundle(ModelRole::FaceEmbedding, &settings)
                    .and_then(|bundle| {
                        OnnxFaceEmbedder::from_bundle(bundle).map_err(|error| error.to_string())
                    })
                    .or_else(|bundle_error| {
                        if model_path.is_file() {
                            OnnxFaceEmbedder::from_bundle(legacy_face_embedding_bundle(
                                &model_path,
                                vector_size,
                            ))
                            .map_err(|error| error.to_string())
                        } else {
                            Err(model_not_available(ModelRole::FaceEmbedding, &bundle_error))
                        }
                    });
                std::sync::Mutex::new(runner)
            })
            .lock()
            .map_err(|_| "face embedding runner mutex was poisoned".to_string())?;
        let runner = runner.as_mut().map_err(|error| error.clone())?;
        let view = rgb_image_view(image)?;
        runner
            .embed_face(&view, Some(detection))
            .map(|embedding| embedding.vector)
            .map_err(|error| error.to_string())
    }
}

fn is_duplicate_face(candidate: &DetectedFace, faces: &[DetectedFace], threshold: f32) -> bool {
    faces.iter().any(|existing| {
        let similarity = cosine_similarity(&candidate.embedding, &existing.embedding);
        1.0 - similarity <= threshold
    })
}

fn cosine_similarity(left: &[f32], right: &[f32]) -> f32 {
    let mut dot = 0.0;
    let mut left_norm = 0.0;
    let mut right_norm = 0.0;
    for (left, right) in left.iter().zip(right) {
        dot += left * right;
        left_norm += left * left;
        right_norm += right * right;
    }
    if left_norm == 0.0 || right_norm == 0.0 {
        0.0
    } else {
        dot / (left_norm.sqrt() * right_norm.sqrt())
    }
}

impl From<FaceBox> for FaceBoxPayload {
    fn from(value: FaceBox) -> Self {
        Self {
            x: value.x,
            y: value.y,
            width: value.width,
            height: value.height,
        }
    }
}

impl FaceBox {
    pub fn from_shared(value: &SharedFaceBox) -> Self {
        Self {
            x: value.x,
            y: value.y,
            width: value.width,
            height: value.height,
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

fn legacy_face_embedding_bundle(model_path: &Path, vector_size: usize) -> ModelBundle {
    let mut files = BTreeMap::new();
    files.insert(
        "model.onnx".to_string(),
        bundle_file("model.onnx", model_path),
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
            name: "legacy-face-embedding".to_string(),
            repo_id: "legacy/face-embedding".to_string(),
            revision: "local".to_string(),
            task: ModelTask::FaceEmbedding,
            files,
        },
    }
}

fn legacy_config_path(model_path: &Path, vector_size: usize) -> PathBuf {
    let config_path = std::env::temp_dir().join(format!(
        "media-similarity-legacy-face-embedding-{vector_size}.json"
    ));
    if !config_path.is_file() {
        let _ = std::fs::write(
            &config_path,
            format!(r#"{{"embedding_size":{vector_size}}}"#),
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
    use std::sync::mpsc;
    use std::time::Duration;

    use image::{ImageBuffer, Rgb};

    use super::{
        analyzed_faces, detect_media_faces, receive_face_analysis_result, store_media_faces,
        DetectedFace, FaceAnalysisWorkerError, FaceBox, FaceDetector, MediaFaces, SharedFaceBox,
    };
    use crate::config::Settings;
    use crate::storage::qdrant::{QdrantHttpOptions, QdrantImageStore};
    use crate::workers::media::media::{DecodedMedia, MediaFrame, MediaKind};

    #[test]
    fn face_detector_reports_missing_model_without_panicking() {
        let settings = Settings {
            face_detection_model_path: std::env::temp_dir().join("missing-yunet-model.onnx"),
            ..Settings::default()
        };
        let detector = FaceDetector::new(&settings);
        let image = ImageBuffer::from_pixel(8, 8, Rgb([0, 0, 0]));

        let error = detector.detect(&image).unwrap_err();

        assert!(error.starts_with("face detection with `"), "{error}");
        assert!(error.contains("the model is not available"), "{error}");
        assert!(error.contains("/api/models/face_detection/download"));
    }

    fn one_frame() -> DecodedMedia {
        let image = ImageBuffer::from_pixel(8, 8, Rgb([0, 0, 0]));
        let frame = MediaFrame {
            image: image.clone(),
            delay_ms: 1,
        };
        DecodedMedia {
            kind: MediaKind::StaticImage,
            width: 8,
            height: 8,
            frame_count: None,
            duration_ms: None,
            poster: image,
            sampled_frames: vec![frame.clone()],
            preview_frames: vec![frame],
            audio_analysis: None,
        }
    }

    #[tokio::test]
    async fn missing_face_models_are_an_error_only_while_face_analysis_is_on() {
        let missing = std::env::temp_dir().join("missing-face-models");
        let mut settings = Settings {
            model_bundle_dir: missing.join("bundles"),
            face_detection_model_path: missing.join("detector.onnx"),
            face_embedding_model_path: missing.join("embedder.onnx"),
            ..Settings::default()
        };

        let error = detect_media_faces(&settings, &one_frame(), "media", || false)
            .await
            .unwrap_err();
        settings.face_analysis_enabled = false;
        let switched_off = detect_media_faces(&settings, &one_frame(), "media", || false).await;

        assert!(error.contains("the model is not available"), "{error}");
        assert_eq!(switched_off, Ok(MediaFaces::NotAnalyzed));
    }

    #[test]
    fn only_an_analysis_that_ran_to_its_end_says_which_faces_an_item_has() {
        for unfinished in [
            Err(FaceAnalysisWorkerError::TimedOut(Duration::from_secs(30))),
            Err(FaceAnalysisWorkerError::Cancelled),
            Err(FaceAnalysisWorkerError::Disconnected),
            Ok(Err("the face model failed".to_string())),
        ] {
            assert!(
                analyzed_faces(unfinished.clone()).is_err(),
                "{unfinished:?}"
            );
        }

        assert_eq!(
            analyzed_faces(Ok(Ok(Vec::new()))),
            Ok(MediaFaces::Analyzed(Vec::new()))
        );
    }

    #[tokio::test]
    async fn a_store_that_cannot_be_asked_for_people_is_an_error() {
        let store = QdrantImageStore::new(
            "http://127.0.0.1:9".to_string(),
            "faces".to_string(),
            2,
            2,
            QdrantHttpOptions {
                request_timeout_ms: 1_000,
                connect_timeout_ms: 100,
                retry_attempts: 0,
                retry_backoff_ms: 10,
            },
        );
        let face = DetectedFace {
            face_id: "media#face=0-0".to_string(),
            frame_index: 0,
            bbox: FaceBox::default(),
            confidence: 0.9,
            embedding: vec![1.0, 0.0],
        };

        let error = store_media_faces(
            &Settings::default(),
            &store,
            MediaFaces::Analyzed(vec![face]),
            "media",
            None,
            None,
            || false,
        )
        .await
        .unwrap_err();

        assert!(
            error.starts_with("could not look up the person of face `media#face=0-0`"),
            "{error}"
        );
    }

    #[test]
    fn shared_face_box_maps_to_service_payload_box() {
        let shared = SharedFaceBox::new(0.1, 0.2, 0.3, 0.4).unwrap();

        let service = FaceBox::from_shared(&shared);

        assert_eq!(service.x, 0.1);
        assert_eq!(service.y, 0.2);
        assert_eq!(service.width, 0.3);
        assert_eq!(service.height, 0.4);
    }

    #[tokio::test]
    async fn face_analysis_wait_returns_worker_result() {
        let (sender, receiver) = mpsc::sync_channel(1);
        sender.send(Ok(Vec::new())).unwrap();

        let faces = receive_face_analysis_result(receiver, Duration::ZERO, || false)
            .await
            .unwrap()
            .unwrap();

        assert!(faces.is_empty());
    }

    #[tokio::test]
    async fn face_analysis_wait_honors_cancellation() {
        let (_sender, receiver) = mpsc::sync_channel(1);

        let error = receive_face_analysis_result(receiver, Duration::ZERO, || true)
            .await
            .unwrap_err();

        assert_eq!(error, FaceAnalysisWorkerError::Cancelled);
    }

    #[tokio::test]
    async fn face_analysis_wait_times_out() {
        let (_sender, receiver) = mpsc::sync_channel(1);

        let error = receive_face_analysis_result(receiver, Duration::ZERO, || false)
            .await
            .unwrap_err();

        assert_eq!(error, FaceAnalysisWorkerError::TimedOut(Duration::ZERO));
    }
}
