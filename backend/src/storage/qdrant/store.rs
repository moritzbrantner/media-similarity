use reqwest::Client;
use serde_json::Value;

use super::filters::{
    field_condition, is_empty_condition, kind_filter, media_search_filter, Condition, Filter,
};
use super::http::{qdrant_base_urls, qdrant_http_client, QdrantHttpOptions};
use super::points::{
    add_media_filter_payload_fields, face_storage_point_id, set_payload_kind, DeletePointsRequest,
    NamedPointVectors, NamedSearchVector, PointStruct, ScrollRequest, ScrollResponse,
    SearchRequest, SearchResponse, SetPayloadRequest, UpsertRequest,
};
use crate::domain::models::{FacePointPayload, ImagePayload};
use crate::storage::{MediaSearchFilter, MediaVectorStore, ScoredPoint, StoredPoint};

pub(super) const VISUAL_VECTOR_NAME: &str = "visual";

pub(super) const FACE_VECTOR_NAME: &str = "face";

#[derive(Clone)]
pub struct QdrantImageStore {
    pub(super) client: Client,
    pub(super) base_urls: Vec<String>,
    pub(super) collection: String,
    pub(super) visual_vector_size: usize,
    pub(super) face_vector_size: usize,
    pub(super) http_options: QdrantHttpOptions,
}

impl QdrantImageStore {
    pub fn new(
        url: impl Into<String>,
        collection: impl Into<String>,
        visual_vector_size: usize,
        face_vector_size: usize,
        http_options: QdrantHttpOptions,
    ) -> Self {
        Self {
            client: qdrant_http_client(&http_options),
            base_urls: qdrant_base_urls(&url.into()),
            collection: collection.into(),
            visual_vector_size,
            face_vector_size,
            http_options,
        }
    }

    async fn search_named(
        &self,
        name: &'static str,
        vector: Vec<f32>,
        limit: u32,
        point_kind: Option<&'static str>,
    ) -> Result<Vec<ScoredPoint>, String> {
        self.search_named_with_filter(name, vector, limit, point_kind.map(kind_filter))
            .await
    }

    async fn search_named_with_filter(
        &self,
        name: &'static str,
        vector: Vec<f32>,
        limit: u32,
        filter: Option<Filter>,
    ) -> Result<Vec<ScoredPoint>, String> {
        let request = SearchRequest {
            vector: NamedSearchVector { name, vector },
            limit,
            with_payload: true,
            filter,
        };
        let operation = if name == VISUAL_VECTOR_NAME {
            "search_visual"
        } else {
            "search_faces"
        };
        let path = format!("/collections/{}/points/search", self.collection);
        let response = self
            .send_qdrant(operation, &path, |base_url| {
                self.client.post(format!("{base_url}{path}")).json(&request)
            })
            .await
            .map_err(|error| error.to_string())?;
        let response = self
            .parse_json::<SearchResponse>(operation, response)
            .await?;
        Ok(response
            .result
            .into_iter()
            .map(|point| ScoredPoint {
                payload: point.payload,
                score: point.score,
            })
            .collect())
    }

    async fn scroll_points(
        &self,
        point_kind: Option<&'static str>,
    ) -> Result<Vec<StoredPoint>, String> {
        self.scroll_points_with_filter(point_kind.map(kind_filter))
            .await
    }

    async fn scroll_points_page(
        &self,
        filter: Option<Filter>,
        limit: u32,
    ) -> Result<Vec<StoredPoint>, String> {
        let request = ScrollRequest {
            limit,
            with_payload: true,
            with_vector: false,
            offset: None,
            filter,
        };
        let path = format!("/collections/{}/points/scroll", self.collection);
        let response = self
            .send_qdrant("scroll_points", &path, |base_url| {
                self.client.post(format!("{base_url}{path}")).json(&request)
            })
            .await
            .map_err(|error| error.to_string())?;
        let response = self
            .parse_json::<ScrollResponse>("scroll_points", response)
            .await?;
        Ok(response
            .result
            .points
            .into_iter()
            .map(|point| StoredPoint {
                id: point.id,
                payload: point.payload,
            })
            .collect())
    }

    async fn scroll_points_with_filter(
        &self,
        filter: Option<Filter>,
    ) -> Result<Vec<StoredPoint>, String> {
        let mut offset = None;
        let mut points = Vec::new();

        loop {
            let request = ScrollRequest {
                limit: 256,
                with_payload: true,
                with_vector: false,
                offset: offset.clone(),
                filter: filter.clone(),
            };
            let path = format!("/collections/{}/points/scroll", self.collection);
            let response = self
                .send_qdrant("scroll_points", &path, |base_url| {
                    self.client.post(format!("{base_url}{path}")).json(&request)
                })
                .await
                .map_err(|error| error.to_string())?;
            let response = self
                .parse_json::<ScrollResponse>("scroll_points", response)
                .await?;

            points.extend(response.result.points.into_iter().map(|point| StoredPoint {
                id: point.id,
                payload: point.payload,
            }));

            match response.result.next_page_offset {
                Some(next_offset) => offset = Some(next_offset),
                None => break,
            }
        }

        Ok(points)
    }
}

#[async_trait::async_trait]
impl MediaVectorStore for QdrantImageStore {
    async fn ensure_collection(&self) -> Result<(), String> {
        self.ensure_collection_contract().await
    }

    async fn upsert_media(&self, payload: &ImagePayload, vector: Vec<f32>) -> Result<(), String> {
        let mut payload_value = serde_json::to_value(payload).map_err(|error| error.to_string())?;
        set_payload_kind(&mut payload_value, "media");
        add_media_filter_payload_fields(&mut payload_value, payload);
        let request = UpsertRequest {
            points: vec![PointStruct {
                id: payload.id.clone(),
                vector: NamedPointVectors::visual(vector),
                payload: payload_value,
            }],
        };
        let path = format!("/collections/{}/points?wait=true", self.collection);
        self.send_qdrant("upsert_media", &path, |base_url| {
            self.client.put(format!("{base_url}{path}")).json(&request)
        })
        .await
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    async fn upsert_face(
        &self,
        payload: &FacePointPayload,
        vector: Vec<f32>,
    ) -> Result<(), String> {
        let mut payload_value = serde_json::to_value(payload).map_err(|error| error.to_string())?;
        set_payload_kind(&mut payload_value, "face");
        let request = UpsertRequest {
            points: vec![PointStruct {
                id: face_storage_point_id(&payload.face_id),
                vector: NamedPointVectors::face(vector),
                payload: payload_value,
            }],
        };
        let path = format!("/collections/{}/points?wait=true", self.collection);
        self.send_qdrant("upsert_face", &path, |base_url| {
            self.client.put(format!("{base_url}{path}")).json(&request)
        })
        .await
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    async fn set_media_payload(&self, payload: &ImagePayload) -> Result<(), String> {
        let mut payload_value = serde_json::to_value(payload).map_err(|error| error.to_string())?;
        set_payload_kind(&mut payload_value, "media");
        add_media_filter_payload_fields(&mut payload_value, payload);
        let request = SetPayloadRequest {
            payload: payload_value,
            points: vec![payload.id.clone()],
        };
        let path = format!("/collections/{}/points/payload?wait=true", self.collection);
        self.send_qdrant("set_media_payload", &path, |base_url| {
            self.client.post(format!("{base_url}{path}")).json(&request)
        })
        .await
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    async fn set_face_payload(&self, payload: &FacePointPayload) -> Result<(), String> {
        let mut payload_value = serde_json::to_value(payload).map_err(|error| error.to_string())?;
        set_payload_kind(&mut payload_value, "face");
        let request = SetPayloadRequest {
            payload: payload_value,
            points: vec![face_storage_point_id(&payload.face_id)],
        };
        let path = format!("/collections/{}/points/payload?wait=true", self.collection);
        self.send_qdrant("set_face_payload", &path, |base_url| {
            self.client.post(format!("{base_url}{path}")).json(&request)
        })
        .await
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    async fn delete_points(&self, ids: &[String]) -> Result<(), String> {
        if ids.is_empty() {
            return Ok(());
        }

        let request = DeletePointsRequest {
            points: ids.to_vec(),
        };
        let path = format!("/collections/{}/points/delete?wait=true", self.collection);
        self.send_qdrant("delete_points", &path, |base_url| {
            self.client.post(format!("{base_url}{path}")).json(&request)
        })
        .await
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    async fn search_visual(
        &self,
        vector: Vec<f32>,
        limit: u32,
    ) -> Result<Vec<ScoredPoint>, String> {
        self.search_named(VISUAL_VECTOR_NAME, vector, limit, Some("media"))
            .await
    }

    async fn search_visual_filtered(
        &self,
        vector: Vec<f32>,
        limit: u32,
        filter: Option<MediaSearchFilter>,
    ) -> Result<Vec<ScoredPoint>, String> {
        let filter = media_search_filter(filter);
        self.search_named_with_filter(VISUAL_VECTOR_NAME, vector, limit, filter)
            .await
    }

    async fn search_faces(&self, vector: Vec<f32>, limit: u32) -> Result<Vec<ScoredPoint>, String> {
        self.search_named(FACE_VECTOR_NAME, vector, limit, Some("face"))
            .await
    }

    async fn scroll_media_points(&self) -> Result<Vec<StoredPoint>, String> {
        self.scroll_points(Some("media")).await
    }

    async fn scroll_media_points_filtered(
        &self,
        filter: Option<MediaSearchFilter>,
    ) -> Result<Vec<StoredPoint>, String> {
        self.scroll_points_with_filter(media_search_filter(filter))
            .await
    }

    async fn scroll_face_points(&self) -> Result<Vec<StoredPoint>, String> {
        self.scroll_points(Some("face")).await
    }

    async fn scroll_media_points_by_filter(
        &self,
        id: Option<&str>,
        source_uri: Option<&str>,
        source_item_uri: Option<&str>,
    ) -> Result<Vec<StoredPoint>, String> {
        let mut conditions = vec![field_condition("point_kind", "media")];
        if let Some(id) = id {
            conditions.push(field_condition("id", id));
        }
        if let Some(source_uri) = source_uri {
            conditions.push(field_condition("source_uri", source_uri));
        }
        if let Some(source_item_uri) = source_item_uri {
            conditions.push(field_condition("source_item_uri", source_item_uri));
        }
        self.scroll_points_with_filter(Some(Filter {
            must: conditions.into_iter().map(Condition::from).collect(),
        }))
        .await
    }

    /// Media points written before `source_item_uri` existed. With `limit`, reads one page of at
    /// most that many points instead of all of them.
    async fn scroll_legacy_media_points(
        &self,
        limit: Option<u32>,
    ) -> Result<Vec<StoredPoint>, String> {
        let filter = Filter {
            must: vec![
                field_condition("point_kind", "media").into(),
                is_empty_condition("source_item_uri"),
            ],
        };
        match limit {
            Some(limit) => self.scroll_points_page(Some(filter), limit).await,
            None => self.scroll_points_with_filter(Some(filter)).await,
        }
    }

    /// A conditional partial write: Qdrant applies it only while the point still lacks
    /// `source_item_uri`, and `set_payload` merges keys, so a concurrent index write that gave the
    /// point a fresh modern payload is never overwritten.
    async fn set_legacy_media_source_identity(
        &self,
        point_id: &str,
        source_item_uri: &str,
        source_uri: Option<&str>,
    ) -> Result<(), String> {
        let mut payload = serde_json::Map::new();
        payload.insert(
            "source_item_uri".to_string(),
            Value::String(source_item_uri.to_string()),
        );
        if let Some(source_uri) = source_uri {
            payload.insert(
                "source_uri".to_string(),
                Value::String(source_uri.to_string()),
            );
        }
        let request = serde_json::json!({
            "payload": payload,
            "filter": {
                "must": [
                    { "has_id": [point_id] },
                    { "key": "point_kind", "match": { "value": "media" } },
                    { "is_empty": { "key": "source_item_uri" } },
                ],
            },
        });
        let path = format!("/collections/{}/points/payload?wait=true", self.collection);
        self.send_qdrant("set_legacy_media_source_identity", &path, |base_url| {
            self.client.post(format!("{base_url}{path}")).json(&request)
        })
        .await
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    async fn scroll_face_points_by_media_ids(
        &self,
        media_ids: &[String],
    ) -> Result<Vec<StoredPoint>, String> {
        if media_ids.is_empty() {
            return Ok(Vec::new());
        }
        let media_ids = media_ids
            .iter()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>();
        Ok(self
            .scroll_face_points()
            .await?
            .into_iter()
            .filter(|point| {
                point
                    .payload
                    .as_ref()
                    .and_then(|payload| payload.get("media_id"))
                    .and_then(Value::as_str)
                    .map(|media_id| media_ids.contains(media_id))
                    .unwrap_or(false)
            })
            .collect())
    }
}
