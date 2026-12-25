//! What the index already holds for a source item and whether it is still current.

use std::collections::BTreeMap;

use crate::config::Settings;
use crate::domain::models::{EvidenceStatus, ImagePayload};
use crate::storage::StoredPoint;
use crate::workers::sources::SourceImage;

#[derive(Clone, Debug)]
pub(super) struct IndexedSourceRecord {
    pub(super) point_id: String,
    pub(super) size_bytes: u64,
    pub(super) modified_at: f64,
    pub(super) indexing_profile: Option<String>,
    pub(super) analysis_complete: bool,
}

/// Groups stored media points by the source item they came from.
pub(super) fn indexed_source_records(
    points: Vec<StoredPoint>,
    settings: &Settings,
) -> BTreeMap<String, Vec<IndexedSourceRecord>> {
    let mut records = BTreeMap::<String, Vec<IndexedSourceRecord>>::new();
    for point in points {
        let Some(payload) = point.payload else {
            continue;
        };
        let Ok(payload) = serde_json::from_value::<ImagePayload>(payload) else {
            continue;
        };
        let Some(source_item_uri) = payload
            .source_item_uri
            .clone()
            .or_else(|| legacy_source_item_uri(&payload))
        else {
            continue;
        };
        records
            .entry(source_item_uri)
            .or_default()
            .push(IndexedSourceRecord {
                point_id: point.id,
                size_bytes: payload.size_bytes,
                modified_at: payload.modified_at,
                indexing_profile: payload.indexing_profile.clone(),
                analysis_complete: payload_analysis_complete(&payload, settings),
            });
    }
    records
}

pub(super) fn record_is_current(
    record: &IndexedSourceRecord,
    source_image: &SourceImage,
    indexing_profile: &str,
) -> bool {
    record.size_bytes == source_image.size_bytes
        && (record.modified_at - source_image.modified_at).abs() <= 0.001
        && record.indexing_profile.as_deref() == Some(indexing_profile)
        && record.analysis_complete
}

pub(super) fn source_is_current(
    indexed_records: &[IndexedSourceRecord],
    source_image: &SourceImage,
    indexing_profile: &str,
) -> bool {
    indexed_records
        .iter()
        .any(|record| record_is_current(record, source_image, indexing_profile))
}

pub(super) fn committed_records_are_current(
    indexed_records: &[IndexedSourceRecord],
    committed_point_ids: &[String],
    source_image: &SourceImage,
    indexing_profile: &str,
) -> bool {
    !committed_point_ids.is_empty()
        && committed_point_ids.iter().all(|point_id| {
            indexed_records.iter().any(|record| {
                record.point_id == *point_id
                    && record_is_current(record, source_image, indexing_profile)
            })
        })
}

pub(super) fn legacy_source_item_uri(payload: &ImagePayload) -> Option<String> {
    payload
        .source_item_uri
        .as_deref()
        .or(Some(payload.path.as_str()))
        .and_then(|value| {
            value.split_once('#').map_or_else(
                || Some(value.to_string()),
                |(value, _)| Some(value.to_string()),
            )
        })
}

fn payload_analysis_complete(payload: &ImagePayload, settings: &Settings) -> bool {
    if payload.media_kind == "video_scene"
        && (payload.scene_index.is_none()
            || payload.scene_start_seconds.is_none()
            || payload.scene_end_seconds.is_none())
    {
        return false;
    }

    if settings.audio_transcription_enabled
        && (payload.media_kind == "audio" || payload.media_kind == "video_scene")
    {
        let Some(analysis) = &payload.audio_analysis else {
            return payload.media_kind == "video_scene";
        };
        if analysis.speech_status != EvidenceStatus::Completed {
            return false;
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::{
        legacy_source_item_uri, payload_analysis_complete, record_is_current, source_is_current,
        IndexedSourceRecord,
    };
    use crate::config::Settings;
    use crate::domain::models::{AudioAnalysis, EvidenceStatus, ImagePayload};
    use crate::workers::sources::SourceImage;

    fn source_image() -> SourceImage {
        SourceImage::test_local_image("/images/cat.jpg", 42, 100.0)
    }

    #[test]
    fn current_records_match_source_stat_profile_and_analysis() {
        let record = IndexedSourceRecord {
            point_id: "point".to_string(),
            size_bytes: 42,
            modified_at: 100.0,
            indexing_profile: Some("profile".to_string()),
            analysis_complete: true,
        };

        assert!(record_is_current(&record, &source_image(), "profile"));
    }

    #[test]
    fn stale_records_fail_when_analysis_is_incomplete() {
        let record = IndexedSourceRecord {
            point_id: "point".to_string(),
            size_bytes: 42,
            modified_at: 100.0,
            indexing_profile: Some("profile".to_string()),
            analysis_complete: false,
        };

        assert!(!record_is_current(&record, &source_image(), "profile"));
    }

    #[test]
    fn source_is_current_accepts_any_matching_current_record() {
        let stale = IndexedSourceRecord {
            point_id: "stale".to_string(),
            size_bytes: 41,
            modified_at: 100.0,
            indexing_profile: Some("profile".to_string()),
            analysis_complete: true,
        };
        let current = IndexedSourceRecord {
            point_id: "current".to_string(),
            size_bytes: 42,
            modified_at: 100.0,
            indexing_profile: Some("profile".to_string()),
            analysis_complete: true,
        };

        assert!(source_is_current(
            &[stale, current],
            &source_image(),
            "profile"
        ));
    }

    #[test]
    fn committed_records_require_every_point_to_be_current() {
        let first = IndexedSourceRecord {
            point_id: "first".to_string(),
            size_bytes: 42,
            modified_at: 100.0,
            indexing_profile: Some("profile".to_string()),
            analysis_complete: true,
        };
        let second = IndexedSourceRecord {
            point_id: "second".to_string(),
            size_bytes: 42,
            modified_at: 100.0,
            indexing_profile: Some("profile".to_string()),
            analysis_complete: true,
        };

        assert!(super::committed_records_are_current(
            &[first.clone(), second.clone()],
            &["first".to_string(), "second".to_string()],
            &source_image(),
            "profile"
        ));
        assert!(!super::committed_records_are_current(
            &[first, second],
            &["first".to_string(), "missing".to_string()],
            &source_image(),
            "profile"
        ));
    }

    #[test]
    fn payload_analysis_completion_covers_video_and_audio_transcription() {
        let settings = Settings {
            audio_transcription_enabled: true,
            ..Settings::default()
        };

        let mut video = media("video_scene");
        assert!(!payload_analysis_complete(&video, &settings));
        video.scene_index = Some(0);
        video.scene_start_seconds = Some(0.0);
        video.scene_end_seconds = Some(1.0);
        assert!(payload_analysis_complete(&video, &settings));
        video.audio_analysis = Some(AudioAnalysis {
            speech_status: EvidenceStatus::NotRequested,
            speech_detected: false,
            speech_ratio: 0.0,
            speech_segments: Vec::new(),
            audio_segments: Vec::new(),
            recognized_voices: Vec::new(),
            transcript_text: String::new(),
            transcript_language: None,
            transcript_segments: Vec::new(),
            tempo_bpm: None,
            tempo_confidence: 0.0,
            tempo_onset_count: 0,
        });
        assert!(!payload_analysis_complete(&video, &settings));
        video.audio_analysis.as_mut().unwrap().speech_status = EvidenceStatus::Completed;
        assert!(payload_analysis_complete(&video, &settings));

        let mut audio = media("audio");
        audio.audio_analysis = Some(AudioAnalysis {
            speech_status: EvidenceStatus::NotRequested,
            speech_detected: false,
            speech_ratio: 0.0,
            speech_segments: Vec::new(),
            audio_segments: Vec::new(),
            recognized_voices: Vec::new(),
            transcript_text: String::new(),
            transcript_language: None,
            transcript_segments: Vec::new(),
            tempo_bpm: None,
            tempo_confidence: 0.0,
            tempo_onset_count: 0,
        });
        assert!(!payload_analysis_complete(&audio, &settings));
        audio.audio_analysis.as_mut().unwrap().speech_status = EvidenceStatus::Completed;
        assert!(payload_analysis_complete(&audio, &settings));
    }

    #[test]
    fn legacy_source_item_uri_strips_generated_fragments() {
        let mut payload = media("pdf_page");
        payload.path = "/images/doc.pdf#page=1".to_string();

        assert_eq!(
            legacy_source_item_uri(&payload).as_deref(),
            Some("/images/doc.pdf")
        );
    }

    fn media(kind: &str) -> ImagePayload {
        ImagePayload {
            video_evidence: None,
            id: "media".to_string(),
            path: "/images/media".to_string(),
            relative_path: "media".to_string(),
            filename: "media".to_string(),
            width: 10,
            height: 8,
            size_bytes: 42,
            modified_at: 100.0,
            phash: "0000000000000000".to_string(),
            thumbnail_url: None,
            animated_thumbnail_url: None,
            media_kind: kind.to_string(),
            frame_count: None,
            duration_ms: None,
            full_video_url: None,
            full_audio_url: None,
            full_pdf_url: None,
            pdf_page_url: None,
            pdf_document_id: None,
            pdf_page_index: None,
            pdf_page_number: None,
            pdf_page_count: None,
            audio_analysis: None,
            ocr_text: String::new(),
            ocr_frames: Vec::new(),
            visual_embedding_model: None,
            faces: Vec::new(),
            people: Vec::new(),
            artifacts: Vec::new(),
            tags: Vec::new(),
            photo_metadata: None,
            scene_clip_url: None,
            scene_index: None,
            scene_start_frame: None,
            scene_end_frame: None,
            scene_start_seconds: None,
            scene_end_seconds: None,
            source_type: "local".to_string(),
            source_id: None,
            source_item_uri: None,
            indexing_profile: None,
            source_uri: None,
        }
    }
}
