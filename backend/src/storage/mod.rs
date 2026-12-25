use async_trait::async_trait;
use serde_json::Value;

use crate::domain::models::{FacePointPayload, ImagePayload};

mod metadata_index;
pub mod metadata_store;
pub mod qdrant;

#[derive(Clone, Debug)]
pub struct ScoredPoint {
    pub payload: Option<Value>,
    pub score: f32,
}

#[derive(Clone, Debug)]
pub struct StoredPoint {
    pub id: String,
    pub payload: Option<Value>,
}

#[derive(Clone, Debug, Default)]
pub struct MediaSearchFilter {
    pub ids: Option<Vec<String>>,
    pub name_query: Option<String>,
    pub camera_query: Option<String>,
    pub text_query: Option<String>,
    pub source_type: Option<String>,
    pub media_kind: Option<String>,
    pub has_gps: Option<bool>,
    pub min_width: Option<u32>,
    pub max_width: Option<u32>,
    pub min_height: Option<u32>,
    pub max_height: Option<u32>,
    pub min_size_bytes: Option<u64>,
    pub max_size_bytes: Option<u64>,
    pub modified_from: Option<f64>,
    pub modified_to: Option<f64>,
    pub captured_from: Option<f64>,
    pub captured_to: Option<f64>,
}

impl MediaSearchFilter {
    pub fn is_empty(&self) -> bool {
        self.ids.is_none()
            && self.name_query.is_none()
            && self.camera_query.is_none()
            && self.text_query.is_none()
            && self.source_type.is_none()
            && self.media_kind.is_none()
            && self.has_gps.is_none()
            && self.min_width.is_none()
            && self.max_width.is_none()
            && self.min_height.is_none()
            && self.max_height.is_none()
            && self.min_size_bytes.is_none()
            && self.max_size_bytes.is_none()
            && self.modified_from.is_none()
            && self.modified_to.is_none()
            && self.captured_from.is_none()
            && self.captured_to.is_none()
    }
}

#[async_trait]
pub trait MediaVectorStore: Send + Sync {
    async fn ensure_collection(&self) -> Result<(), String>;

    /// Replaces the media point. Without a `vector` (visual embedding is switched off) the point
    /// is found by text and filters but not by visual search.
    async fn upsert_media(
        &self,
        payload: &ImagePayload,
        vector: Option<Vec<f32>>,
    ) -> Result<(), String>;

    async fn upsert_face(&self, payload: &FacePointPayload, vector: Vec<f32>)
        -> Result<(), String>;

    async fn set_media_payload(&self, payload: &ImagePayload) -> Result<(), String>;

    async fn set_face_payload(&self, payload: &FacePointPayload) -> Result<(), String>;

    async fn delete_points(&self, ids: &[String]) -> Result<(), String>;

    async fn search_visual(&self, vector: Vec<f32>, limit: u32)
        -> Result<Vec<ScoredPoint>, String>;

    async fn search_visual_filtered(
        &self,
        vector: Vec<f32>,
        limit: u32,
        filter: Option<MediaSearchFilter>,
    ) -> Result<Vec<ScoredPoint>, String> {
        let _ = filter;
        self.search_visual(vector, limit).await
    }

    async fn search_faces(&self, vector: Vec<f32>, limit: u32) -> Result<Vec<ScoredPoint>, String>;

    async fn scroll_media_points(&self) -> Result<Vec<StoredPoint>, String>;

    async fn scroll_media_points_filtered(
        &self,
        filter: Option<MediaSearchFilter>,
    ) -> Result<Vec<StoredPoint>, String> {
        let _ = filter;
        self.scroll_media_points().await
    }

    async fn scroll_face_points(&self) -> Result<Vec<StoredPoint>, String>;

    async fn scroll_media_points_by_filter(
        &self,
        id: Option<&str>,
        source_uri: Option<&str>,
        source_item_uri: Option<&str>,
    ) -> Result<Vec<StoredPoint>, String>;

    /// Media points without `source_item_uri` (written before source identity existed). With
    /// `limit`, at most that many are read.
    async fn scroll_legacy_media_points(
        &self,
        limit: Option<u32>,
    ) -> Result<Vec<StoredPoint>, String> {
        let legacy = self
            .scroll_media_points()
            .await?
            .into_iter()
            .filter(|point| {
                point
                    .payload
                    .as_ref()
                    .and_then(|payload| payload.get("source_item_uri"))
                    .is_none_or(serde_json::Value::is_null)
            });
        Ok(match limit {
            Some(limit) => legacy.take(limit as usize).collect(),
            None => legacy.collect(),
        })
    }

    /// Sets `source_item_uri`/`source_uri` on media point `point_id` only while it still lacks
    /// `source_item_uri`, and leaves every other payload field as it is. Must be one atomic
    /// conditional partial write, so a concurrent modern write is never overwritten.
    async fn set_legacy_media_source_identity(
        &self,
        point_id: &str,
        source_item_uri: &str,
        source_uri: Option<&str>,
    ) -> Result<(), String>;

    async fn scroll_face_points_by_media_ids(
        &self,
        media_ids: &[String],
    ) -> Result<Vec<StoredPoint>, String>;
}
