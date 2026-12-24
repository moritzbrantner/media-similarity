//! The indexing profile: a hash of every setting that changes what indexing produces.

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::config::Settings;

pub(super) fn indexing_profile(settings: &Settings) -> String {
    let profile = IndexingProfile {
        version: 8,
        processing_workflows_hash: settings.processing_workflows_hash.as_deref(),
        photo_metadata_version: "photo-metadata-v1",
        clip_model_name: &settings.clip_model_name,
        vector_size: settings.vector_size,
        visual_embedding_enabled: settings.visual_embedding_enabled,
        visual_embedding_backend: &settings.visual_embedding_backend,
        visual_embedding_model_path: settings.visual_embedding_model_path.to_string_lossy(),
        visual_embedding_preprocessor_path: settings
            .visual_embedding_preprocessor_path
            .to_string_lossy(),
        visual_embedding_vector_size: settings.visual_embedding_vector_size,
        visual_embedding_batch_size: settings.visual_embedding_batch_size,
        face_analysis_enabled: settings.face_analysis_enabled,
        face_detection_model_path: settings.face_detection_model_path.to_string_lossy(),
        face_embedding_model_path: settings.face_embedding_model_path.to_string_lossy(),
        face_embedding_vector_size: settings.face_embedding_vector_size,
        face_detection_min_confidence_bits: settings.face_detection_min_confidence.to_bits(),
        face_cluster_threshold_bits: settings.face_cluster_threshold.to_bits(),
        face_min_cluster_images: settings.face_min_cluster_images,
        face_max_frames_per_media: settings.face_max_frames_per_media,
        gif_sample_frames: settings.gif_sample_frames,
        gif_max_decode_frames: settings.gif_max_decode_frames,
        gif_preview_frames: settings.gif_preview_frames,
        gif_default_frame_delay_ms: settings.gif_default_frame_delay_ms,
        gif_motion_weight_bits: settings.gif_motion_weight.to_bits(),
        video_frame_stride: settings.video_frame_stride,
        video_max_frames: settings.video_max_frames,
        pdf_render_dpi: settings.pdf_render_dpi,
        pdf_max_pages: settings.pdf_max_pages,
        pdf_summary_pages: settings.pdf_summary_pages,
        audio_transcription_enabled: settings.audio_transcription_enabled,
        audio_transcription_model: &settings.audio_transcription_model,
        audio_transcription_language: settings.audio_transcription_language.as_deref(),
        audio_transcription_threads: settings.audio_transcription_threads,
        ocr_enabled: settings.ocr_enabled,
        ocr_command: &settings.ocr_command,
        ocr_language: settings.ocr_language.as_deref(),
        ocr_max_frames: settings.ocr_max_frames,
    };
    let encoded = serde_json::to_vec(&profile).unwrap_or_default();
    let digest: String = Sha256::digest(encoded)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("v{}:{digest}", profile.version)
}

#[derive(Serialize)]
struct IndexingProfile<'a> {
    version: u32,
    processing_workflows_hash: Option<&'a str>,
    photo_metadata_version: &'a str,
    clip_model_name: &'a str,
    vector_size: usize,
    visual_embedding_enabled: bool,
    visual_embedding_backend: &'a str,
    visual_embedding_model_path: std::borrow::Cow<'a, str>,
    visual_embedding_preprocessor_path: std::borrow::Cow<'a, str>,
    visual_embedding_vector_size: usize,
    visual_embedding_batch_size: usize,
    face_analysis_enabled: bool,
    face_detection_model_path: std::borrow::Cow<'a, str>,
    face_embedding_model_path: std::borrow::Cow<'a, str>,
    face_embedding_vector_size: usize,
    face_detection_min_confidence_bits: u32,
    face_cluster_threshold_bits: u32,
    face_min_cluster_images: u32,
    face_max_frames_per_media: usize,
    gif_sample_frames: usize,
    gif_max_decode_frames: usize,
    gif_preview_frames: usize,
    gif_default_frame_delay_ms: u32,
    gif_motion_weight_bits: u32,
    video_frame_stride: u32,
    video_max_frames: Option<u32>,
    pdf_render_dpi: u32,
    pdf_max_pages: u32,
    pdf_summary_pages: usize,
    audio_transcription_enabled: bool,
    audio_transcription_model: &'a str,
    audio_transcription_language: Option<&'a str>,
    audio_transcription_threads: Option<usize>,
    ocr_enabled: bool,
    ocr_command: &'a str,
    ocr_language: Option<&'a str>,
    ocr_max_frames: usize,
}
