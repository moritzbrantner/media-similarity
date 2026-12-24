use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::parse_extensions;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MetadataFilterProvider {
    #[default]
    Existing,
    SearchEngine,
}

impl std::str::FromStr for MetadataFilterProvider {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "existing" => Ok(Self::Existing),
            "search-engine" => Ok(Self::SearchEngine),
            _ => Err("METADATA_FILTER_PROVIDER must be existing or search-engine".to_owned()),
        }
    }
}

fn default_metadata_index_dir() -> PathBuf {
    PathBuf::from("data/metadata-index")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub source_image_dir: PathBuf,
    pub qdrant_url: String,
    pub qdrant_collection: String,
    #[serde(default)]
    pub metadata_filter_provider: MetadataFilterProvider,
    #[serde(default = "default_metadata_index_dir")]
    pub metadata_index_dir: PathBuf,
    pub qdrant_request_timeout_ms: u64,
    pub qdrant_connect_timeout_ms: u64,
    pub qdrant_retry_attempts: u32,
    pub qdrant_retry_backoff_ms: u64,
    pub clip_model_name: String,
    pub visual_embedding_enabled: bool,
    pub visual_embedding_backend: String,
    pub visual_embedding_model_path: PathBuf,
    pub visual_embedding_preprocessor_path: PathBuf,
    pub visual_embedding_vector_size: usize,
    pub visual_embedding_batch_size: usize,
    pub thumbnail_dir: PathBuf,
    pub upload_dir: PathBuf,
    pub indexing_ledger_file: PathBuf,
    pub processing_workflows_file: PathBuf,
    #[serde(default)]
    pub processing_workflows_hash: Option<String>,
    pub voice_registry_path: PathBuf,
    pub smart_albums_file: PathBuf,
    pub model_bundle_dir: PathBuf,
    pub model_hf_cache_dir: Option<PathBuf>,
    pub model_hf_token: Option<String>,
    pub image_extensions: BTreeSet<String>,
    pub audio_extensions: BTreeSet<String>,
    pub pdf_extensions: BTreeSet<String>,
    pub pdf_render_dpi: u32,
    pub pdf_max_pages: u32,
    pub pdf_summary_pages: usize,
    pub audio_transcription_enabled: bool,
    pub audio_transcription_provider: String,
    pub audio_transcription_model: String,
    pub audio_transcription_language: Option<String>,
    pub audio_transcription_device: String,
    pub audio_transcription_compute_type: String,
    pub audio_transcription_threads: Option<usize>,
    pub audio_transcription_auto_download: bool,
    pub audio_transcription_cache_dir: Option<PathBuf>,
    pub audio_transcription_batch_chunks: bool,
    pub audio_transcription_max_batch_size: Option<usize>,
    pub media_sources_file: PathBuf,
    pub media_sources_seed_file: Option<PathBuf>,
    pub image_sources: Vec<String>,
    pub startup_indexing_enabled: bool,
    pub source_watching_enabled: bool,
    pub source_watching_debounce_ms: u64,
    pub minio_endpoint: Option<String>,
    pub minio_access_key: Option<String>,
    pub minio_secret_key: Option<String>,
    pub minio_secure: bool,
    pub s3_endpoint: Option<String>,
    pub s3_access_key_id: Option<String>,
    pub s3_secret_access_key: Option<String>,
    pub s3_region: String,
    pub s3_allow_http: bool,
    pub video_frame_stride: u32,
    pub video_max_frames: Option<u32>,
    pub camera_frame_stride: u32,
    pub camera_max_frames: u32,
    pub default_search_limit: u32,
    pub duplicate_hash_distance: u32,
    pub max_upload_mb: u32,
    pub vector_size: usize,
    pub gif_sample_frames: usize,
    pub gif_max_decode_frames: usize,
    pub gif_preview_frames: usize,
    pub gif_default_frame_delay_ms: u32,
    pub gif_motion_weight: f32,
    pub face_analysis_enabled: bool,
    pub face_detection_model_path: PathBuf,
    pub face_embedding_model_path: PathBuf,
    pub face_embedding_vector_size: usize,
    pub face_detection_min_confidence: f32,
    pub face_cluster_threshold: f32,
    pub face_min_cluster_images: u32,
    pub face_max_frames_per_media: usize,
    pub ocr_enabled: bool,
    pub ocr_command: String,
    pub ocr_language: Option<String>,
    pub ocr_max_frames: usize,
    pub bind_addr: String,
    pub frontend_serving_enabled: bool,
}

impl Default for Settings {
    #[allow(
        clippy::expect_used,
        reason = "fixed built-in extension literals are an initialization invariant"
    )]
    fn default() -> Self {
        Self {
            source_image_dir: PathBuf::from("/images"),
            qdrant_url: "http://qdrant:6333".to_string(),
            qdrant_collection: "image_similarity".to_string(),
            metadata_filter_provider: MetadataFilterProvider::Existing,
            metadata_index_dir: default_metadata_index_dir(),
            qdrant_request_timeout_ms: 30_000,
            qdrant_connect_timeout_ms: 2_000,
            qdrant_retry_attempts: 2,
            qdrant_retry_backoff_ms: 100,
            clip_model_name: "sentence-transformers/clip-ViT-B-32".to_string(),
            visual_embedding_enabled: true,
            visual_embedding_backend: "onnx".to_string(),
            visual_embedding_model_path: PathBuf::from(
                "data/models/visual/clip-vit-base-patch32/model.onnx",
            ),
            visual_embedding_preprocessor_path: PathBuf::from(
                "data/models/visual/clip-vit-base-patch32/preprocessor_config.json",
            ),
            visual_embedding_vector_size: 512,
            visual_embedding_batch_size: 8,
            thumbnail_dir: PathBuf::from("data/thumbnails"),
            upload_dir: PathBuf::from("data/uploads"),
            indexing_ledger_file: PathBuf::from("data/indexing-ledger.json"),
            processing_workflows_file: PathBuf::from("data/processing-workflows.json"),
            processing_workflows_hash: None,
            voice_registry_path: PathBuf::from("data/recognized-voices.json"),
            smart_albums_file: PathBuf::from("data/smart-albums.json"),
            model_bundle_dir: PathBuf::from("data/models/bundles"),
            model_hf_cache_dir: None,
            model_hf_token: None,
            image_extensions: parse_extensions(".jpg,.jpeg,.png,.webp,.bmp,.tif,.tiff,.gif")
                .expect("default extensions are valid"),
            audio_extensions: parse_extensions(".mp3,.wav,.flac,.m4a,.aac,.ogg,.opus")
                .expect("default audio extensions are valid"),
            pdf_extensions: parse_extensions(".pdf").expect("default PDF extensions are valid"),
            pdf_render_dpi: 144,
            pdf_max_pages: 100,
            pdf_summary_pages: 8,
            audio_transcription_enabled: false,
            audio_transcription_provider: "candle-whisper".to_string(),
            audio_transcription_model: "openai/whisper-large-v3-turbo".to_string(),
            audio_transcription_language: Some("en".to_string()),
            audio_transcription_device: "auto".to_string(),
            audio_transcription_compute_type: "automatic".to_string(),
            audio_transcription_threads: None,
            audio_transcription_auto_download: false,
            audio_transcription_cache_dir: None,
            audio_transcription_batch_chunks: true,
            audio_transcription_max_batch_size: Some(4),
            media_sources_file: PathBuf::from("config/media-sources.txt"),
            media_sources_seed_file: None,
            image_sources: Vec::new(),
            startup_indexing_enabled: false,
            source_watching_enabled: true,
            source_watching_debounce_ms: 1500,
            minio_endpoint: None,
            minio_access_key: None,
            minio_secret_key: None,
            minio_secure: true,
            s3_endpoint: None,
            s3_access_key_id: None,
            s3_secret_access_key: None,
            s3_region: "us-east-1".to_string(),
            s3_allow_http: false,
            video_frame_stride: 30,
            video_max_frames: None,
            camera_frame_stride: 30,
            camera_max_frames: 100,
            default_search_limit: 12,
            duplicate_hash_distance: 8,
            max_upload_mb: 20,
            vector_size: 512,
            gif_sample_frames: 16,
            gif_max_decode_frames: 512,
            gif_preview_frames: 16,
            gif_default_frame_delay_ms: 100,
            gif_motion_weight: 0.2,
            face_analysis_enabled: true,
            face_detection_model_path: PathBuf::from("data/models/faces/detector/model.onnx"),
            face_embedding_model_path: PathBuf::from("data/models/faces/recognizer/model.onnx"),
            face_embedding_vector_size: 512,
            face_detection_min_confidence: 0.75,
            face_cluster_threshold: 0.38,
            face_min_cluster_images: 2,
            face_max_frames_per_media: 8,
            ocr_enabled: true,
            ocr_command: "tesseract".to_string(),
            ocr_language: Some("eng".to_string()),
            ocr_max_frames: 4,
            bind_addr: "127.0.0.1:8000".to_string(),
            frontend_serving_enabled: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceSettings {
    pub source_image_dir: PathBuf,
    pub media_sources_file: PathBuf,
    pub media_sources_seed_file: Option<PathBuf>,
    pub image_sources: Vec<String>,
    pub image_extensions: BTreeSet<String>,
    pub audio_extensions: BTreeSet<String>,
    pub pdf_extensions: BTreeSet<String>,
    pub minio_endpoint: Option<String>,
    pub minio_access_key: Option<String>,
    pub minio_secret_key: Option<String>,
    pub minio_secure: bool,
    pub s3_endpoint: Option<String>,
    pub s3_access_key_id: Option<String>,
    pub s3_secret_access_key: Option<String>,
    pub s3_region: String,
    pub s3_allow_http: bool,
}

impl Settings {
    pub fn source_specs(&self) -> Vec<String> {
        if self.image_sources.is_empty() {
            vec![self.source_image_dir.to_string_lossy().to_string()]
        } else {
            self.image_sources.clone()
        }
    }

    pub fn source_settings(&self) -> SourceSettings {
        SourceSettings {
            source_image_dir: self.source_image_dir.clone(),
            media_sources_file: self.media_sources_file.clone(),
            media_sources_seed_file: self.media_sources_seed_file.clone(),
            image_sources: self.image_sources.clone(),
            image_extensions: self.image_extensions.clone(),
            audio_extensions: self.audio_extensions.clone(),
            pdf_extensions: self.pdf_extensions.clone(),
            minio_endpoint: self.minio_endpoint.clone(),
            minio_access_key: self.minio_access_key.clone(),
            minio_secret_key: self.minio_secret_key.clone(),
            minio_secure: self.minio_secure,
            s3_endpoint: self.s3_endpoint.clone(),
            s3_access_key_id: self.s3_access_key_id.clone(),
            s3_secret_access_key: self.s3_secret_access_key.clone(),
            s3_region: self.s3_region.clone(),
            s3_allow_http: self.s3_allow_http,
        }
    }
}
