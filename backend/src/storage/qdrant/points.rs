//! Point payloads and the request and response bodies of the points API.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::filters::Filter;
use crate::domain::models::ImagePayload;
use crate::storage::StoredPoint;

#[derive(Serialize)]
pub(super) struct UpsertRequest {
    pub(super) points: Vec<PointStruct>,
}

#[derive(Serialize)]
pub(super) struct DeletePointsRequest {
    pub(super) points: Vec<String>,
}

#[derive(Serialize)]
pub(super) struct SetPayloadRequest {
    pub(super) payload: Value,
    pub(super) points: Vec<String>,
}

#[derive(Serialize)]
pub(super) struct PointStruct {
    pub(super) id: String,
    pub(super) vector: NamedPointVectors,
    pub(super) payload: Value,
}

#[derive(Serialize)]
pub(super) struct NamedPointVectors {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) visual: Option<Vec<f32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) face: Option<Vec<f32>>,
}

impl NamedPointVectors {
    pub(super) fn visual(vector: Option<Vec<f32>>) -> Self {
        Self {
            visual: vector,
            face: None,
        }
    }

    pub(super) fn face(vector: Vec<f32>) -> Self {
        Self {
            visual: None,
            face: Some(vector),
        }
    }
}

#[derive(Serialize)]
pub(super) struct SearchRequest {
    pub(super) vector: NamedSearchVector,
    pub(super) limit: u32,
    pub(super) with_payload: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) filter: Option<Filter>,
}

#[derive(Serialize)]
pub(super) struct NamedSearchVector {
    pub(super) name: &'static str,
    pub(super) vector: Vec<f32>,
}

#[derive(Deserialize)]
pub(super) struct SearchResponse {
    pub(super) result: Vec<SearchPoint>,
}

#[derive(Deserialize)]
pub(super) struct SearchPoint {
    pub(super) payload: Option<Value>,
    pub(super) score: f32,
}

#[derive(Serialize)]
pub(super) struct ScrollRequest {
    pub(super) limit: u32,
    pub(super) with_payload: bool,
    pub(super) with_vector: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) offset: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) filter: Option<Filter>,
}

impl ScrollRequest {
    pub(super) fn first_page(filter: Option<Filter>, limit: u32) -> Self {
        Self {
            limit,
            with_payload: true,
            with_vector: false,
            offset: None,
            filter,
        }
    }
}

#[derive(Deserialize)]
pub(super) struct ScrollResponse {
    pub(super) result: ScrollResult,
}

#[derive(Deserialize)]
pub(super) struct ScrollResult {
    pub(super) points: Vec<ScrollPoint>,
    pub(super) next_page_offset: Option<Value>,
}

#[derive(Deserialize)]
pub(super) struct ScrollPoint {
    pub(super) id: String,
    pub(super) payload: Option<Value>,
}

impl From<ScrollPoint> for StoredPoint {
    fn from(point: ScrollPoint) -> Self {
        Self {
            id: point.id,
            payload: point.payload,
        }
    }
}

pub(super) fn set_payload_kind(payload: &mut Value, kind: &'static str) {
    if let Some(object) = payload.as_object_mut() {
        object.insert("point_kind".to_string(), Value::String(kind.to_string()));
    }
}

// Qdrant accepts UUIDs (or numeric JSON IDs), while application face identities
// include stable media/frame coordinates. Preserve those logical identity links
// in the payload and adapt only the physical storage key. Existing UUID keys stay
// unchanged so previously valid records can still be updated.
pub(super) fn face_storage_point_id(logical_id: &str) -> String {
    uuid::Uuid::parse_str(logical_id)
        .unwrap_or_else(|_| uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, logical_id.as_bytes()))
        .to_string()
}

pub(super) fn add_media_filter_payload_fields(payload: &mut Value, media: &ImagePayload) {
    let Some(object) = payload.as_object_mut() else {
        return;
    };
    let Some(metadata) = &media.photo_metadata else {
        object.insert("photo_has_gps".to_string(), Value::Bool(false));
        return;
    };
    object.insert(
        "photo_has_gps".to_string(),
        Value::Bool(metadata.gps.is_some()),
    );
    if let Some(capture_time) = metadata
        .capture_time
        .as_deref()
        .and_then(parse_capture_time_epoch)
    {
        if let Some(number) = serde_json::Number::from_f64(capture_time) {
            object.insert(
                "photo_capture_time_epoch".to_string(),
                Value::Number(number),
            );
        }
    }
    let camera_text = [
        metadata.camera_make.as_deref(),
        metadata.camera_model.as_deref(),
        metadata.lens_model.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    if !camera_text.is_empty() {
        object.insert("photo_camera_text".to_string(), Value::String(camera_text));
    }
    if !metadata.keywords.is_empty() {
        object.insert(
            "photo_keywords".to_string(),
            Value::Array(
                metadata
                    .keywords
                    .iter()
                    .cloned()
                    .map(Value::String)
                    .collect(),
            ),
        );
    }
}

pub(crate) fn parse_capture_time_epoch(value: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|datetime| {
            datetime.timestamp() as f64
                + f64::from(datetime.timestamp_subsec_nanos()) / 1_000_000_000.0
        })
}
