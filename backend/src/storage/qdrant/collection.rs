//! The collection contract: named vectors and payload indexes, created or checked on use.

use std::fmt;

use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::store::{QdrantImageStore, FACE_VECTOR_NAME, VISUAL_VECTOR_NAME};

const EXPECTED_DISTANCE: &str = "Cosine";

impl QdrantImageStore {
    pub(super) async fn ensure_collection_contract(&self) -> Result<(), String> {
        let path = "/collections".to_string();
        let response = self
            .send_qdrant("list_collections", &path, |base_url| {
                self.client.get(format!("{base_url}{path}"))
            })
            .await
            .map_err(|error| error.to_string())?;
        let response = self
            .parse_json::<CollectionsResponse>("list_collections", response)
            .await?;

        if response
            .result
            .collections
            .iter()
            .any(|collection| collection.name == self.collection)
        {
            self.validate_collection_schema_and_indexes().await?;
            return Ok(());
        }

        self.create_collection().await?;
        self.validate_collection_schema_and_indexes().await?;
        Ok(())
    }

    async fn create_collection(&self) -> Result<(), String> {
        let request = CreateCollectionRequest {
            vectors: NamedVectors {
                visual: VectorParams {
                    size: self.visual_vector_size,
                    distance: EXPECTED_DISTANCE,
                },
                face: VectorParams {
                    size: self.face_vector_size,
                    distance: EXPECTED_DISTANCE,
                },
            },
        };
        let path = format!(
            "/collections/{}?timeout={}",
            self.collection,
            self.operation_timeout_seconds()
        );
        match self
            .send_qdrant("create_collection", &path, |base_url| {
                self.client.put(format!("{base_url}{path}")).json(&request)
            })
            .await
        {
            Ok(_) => Ok(()),
            Err(error) if error.status == Some(StatusCode::CONFLICT) => Ok(()),
            Err(error) => match self.fetch_collection_info().await {
                Ok(response) => {
                    validate_collection_vectors(
                        &self.collection,
                        self.visual_vector_size,
                        self.face_vector_size,
                        &response.result.config.params.vectors,
                    )?;
                    Ok(())
                }
                Err(_) => Err(error.to_string()),
            },
        }
    }

    async fn validate_collection_schema_and_indexes(&self) -> Result<(), String> {
        let response = self.fetch_collection_info().await?;

        validate_collection_vectors(
            &self.collection,
            self.visual_vector_size,
            self.face_vector_size,
            &response.result.config.params.vectors,
        )?;
        self.ensure_payload_indexes(response.result.payload_schema.as_ref())
            .await?;
        Ok(())
    }

    async fn fetch_collection_info(&self) -> Result<CollectionInfoResponse, String> {
        let path = format!("/collections/{}", self.collection);
        let response = self
            .send_qdrant("get_collection", &path, |base_url| {
                self.client.get(format!("{base_url}{path}"))
            })
            .await
            .map_err(|error| error.to_string())?;
        self.parse_json::<CollectionInfoResponse>("get_collection", response)
            .await
    }

    async fn ensure_payload_indexes(&self, payload_schema: Option<&Value>) -> Result<(), String> {
        for spec in required_payload_indexes() {
            match payload_index_type(payload_schema, spec.field_name) {
                Some(actual) if payload_index_type_matches(actual, spec.field_schema) => {}
                Some(actual) => {
                    return Err(payload_index_schema_error(
                        &self.collection,
                        spec.field_name,
                        spec.field_schema,
                        actual,
                    ));
                }
                None => self.create_payload_index(*spec).await?,
            }
        }
        Ok(())
    }

    async fn create_payload_index(&self, spec: PayloadIndexSpec) -> Result<(), String> {
        let request = CreatePayloadIndexRequest {
            field_name: spec.field_name,
            field_schema: spec.field_schema,
        };
        let path = format!(
            "/collections/{}/index?wait=true&timeout={}",
            self.collection,
            self.operation_timeout_seconds()
        );
        match self
            .send_qdrant("create_payload_index", &path, |base_url| {
                self.client.put(format!("{base_url}{path}")).json(&request)
            })
            .await
        {
            Ok(_) => Ok(()),
            Err(error) => match self.fetch_collection_info().await {
                Ok(response) => match payload_index_type(
                    response.result.payload_schema.as_ref(),
                    spec.field_name,
                ) {
                    Some(actual) if payload_index_type_matches(actual, spec.field_schema) => Ok(()),
                    Some(actual) => Err(payload_index_schema_error(
                        &self.collection,
                        spec.field_name,
                        spec.field_schema,
                        actual,
                    )),
                    None => Err(error.to_string()),
                },
                Err(_) => Err(error.to_string()),
            },
        }
    }

    fn operation_timeout_seconds(&self) -> u64 {
        self.http_options.request_timeout_ms.div_ceil(1_000).max(1)
    }
}

#[derive(Deserialize)]
struct CollectionsResponse {
    result: CollectionsResult,
}

#[derive(Deserialize)]
struct CollectionsResult {
    collections: Vec<CollectionDescription>,
}

#[derive(Deserialize)]
struct CollectionDescription {
    name: String,
}

#[derive(Deserialize)]
struct CollectionInfoResponse {
    result: CollectionInfoResult,
}

#[derive(Deserialize)]
struct CollectionInfoResult {
    config: CollectionConfig,
    #[serde(default)]
    payload_schema: Option<Value>,
}

#[derive(Deserialize)]
struct CollectionConfig {
    params: CollectionParams,
}

#[derive(Deserialize)]
struct CollectionParams {
    vectors: Value,
}

#[derive(Serialize)]
struct CreateCollectionRequest {
    vectors: NamedVectors,
}

#[derive(Serialize)]
struct NamedVectors {
    visual: VectorParams,
    face: VectorParams,
}

#[derive(Serialize)]
struct VectorParams {
    size: usize,
    distance: &'static str,
}

#[derive(Serialize)]
struct CreatePayloadIndexRequest {
    field_name: &'static str,
    field_schema: PayloadFieldSchema,
}

fn validate_collection_vectors(
    collection: &str,
    expected_visual_size: usize,
    expected_face_size: usize,
    vectors: &Value,
) -> Result<(), String> {
    if unnamed_vector_schema(vectors).is_some() {
        return Err(legacy_collection_schema_error(collection));
    }

    let Some(visual_schema) = named_vector_schema(vectors, VISUAL_VECTOR_NAME) else {
        return Err(collection_schema_error(
            collection,
            expected_visual_size,
            expected_face_size,
            vector_schema_description(vectors),
        ));
    };
    let Some(face_schema) = named_vector_schema(vectors, FACE_VECTOR_NAME) else {
        return Err(collection_schema_error(
            collection,
            expected_visual_size,
            expected_face_size,
            vector_schema_description(vectors),
        ));
    };

    if visual_schema.size == expected_visual_size
        && visual_schema
            .distance
            .eq_ignore_ascii_case(EXPECTED_DISTANCE)
        && face_schema.size == expected_face_size
        && face_schema.distance.eq_ignore_ascii_case(EXPECTED_DISTANCE)
    {
        return Ok(());
    }

    Err(collection_schema_error(
        collection,
        expected_visual_size,
        expected_face_size,
        format!(
            "visual vector size {} with {} distance and face vector size {} with {} distance",
            visual_schema.size, visual_schema.distance, face_schema.size, face_schema.distance
        ),
    ))
}

struct VectorSchema<'a> {
    size: usize,
    distance: &'a str,
}

fn unnamed_vector_schema(vectors: &Value) -> Option<VectorSchema<'_>> {
    Some(VectorSchema {
        size: vectors.get("size")?.as_u64()?.try_into().ok()?,
        distance: vectors.get("distance")?.as_str()?,
    })
}

fn named_vector_schema<'a>(vectors: &'a Value, name: &str) -> Option<VectorSchema<'a>> {
    let vector = vectors.get(name)?;
    Some(VectorSchema {
        size: vector.get("size")?.as_u64()?.try_into().ok()?,
        distance: vector.get("distance")?.as_str()?,
    })
}

fn vector_schema_description(vectors: &Value) -> String {
    if vectors
        .as_object()
        .map(|object| object.values().all(Value::is_object))
        .unwrap_or(false)
    {
        return "named vectors or unsupported vector schema".to_string();
    }

    "unsupported vector schema".to_string()
}

fn collection_schema_error(
    collection: &str,
    expected_visual_size: usize,
    expected_face_size: usize,
    found: String,
) -> String {
    format!(
        "Qdrant collection `{collection}` is incompatible with this service: expected named vectors `visual` size {expected_visual_size} and `face` size {expected_face_size} with {EXPECTED_DISTANCE} distance, found {found}. Recreate the collection, or set QDRANT_COLLECTION to a new empty collection name and re-index media."
    )
}

fn legacy_collection_schema_error(collection: &str) -> String {
    format!(
        "Collection {collection} uses legacy vector schema; reindex into a new collection or delete/recreate it."
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum PayloadFieldSchema {
    Keyword,
    #[serde(rename = "bool")]
    Bool,
    Integer,
    Float,
}

impl fmt::Display for PayloadFieldSchema {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self {
            Self::Keyword => "keyword",
            Self::Bool => "bool",
            Self::Integer => "integer",
            Self::Float => "float",
        };
        formatter.write_str(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PayloadIndexSpec {
    field_name: &'static str,
    field_schema: PayloadFieldSchema,
}

fn required_payload_indexes() -> &'static [PayloadIndexSpec] {
    &[
        PayloadIndexSpec {
            field_name: "point_kind",
            field_schema: PayloadFieldSchema::Keyword,
        },
        PayloadIndexSpec {
            field_name: "id",
            field_schema: PayloadFieldSchema::Keyword,
        },
        PayloadIndexSpec {
            field_name: "source_uri",
            field_schema: PayloadFieldSchema::Keyword,
        },
        PayloadIndexSpec {
            field_name: "source_item_uri",
            field_schema: PayloadFieldSchema::Keyword,
        },
        // Face points name their media item here.
        PayloadIndexSpec {
            field_name: "media_id",
            field_schema: PayloadFieldSchema::Keyword,
        },
        PayloadIndexSpec {
            field_name: "source_type",
            field_schema: PayloadFieldSchema::Keyword,
        },
        PayloadIndexSpec {
            field_name: "media_kind",
            field_schema: PayloadFieldSchema::Keyword,
        },
        PayloadIndexSpec {
            field_name: "photo_has_gps",
            field_schema: PayloadFieldSchema::Bool,
        },
        PayloadIndexSpec {
            field_name: "width",
            field_schema: PayloadFieldSchema::Integer,
        },
        PayloadIndexSpec {
            field_name: "height",
            field_schema: PayloadFieldSchema::Integer,
        },
        PayloadIndexSpec {
            field_name: "size_bytes",
            field_schema: PayloadFieldSchema::Integer,
        },
        PayloadIndexSpec {
            field_name: "modified_at",
            field_schema: PayloadFieldSchema::Float,
        },
        PayloadIndexSpec {
            field_name: "photo_capture_time_epoch",
            field_schema: PayloadFieldSchema::Float,
        },
    ]
}

fn payload_index_type<'a>(payload_schema: Option<&'a Value>, field_name: &str) -> Option<&'a str> {
    let value = payload_schema?.get(field_name)?;
    value
        .as_str()
        .or_else(|| value.get("data_type").and_then(Value::as_str))
        .or_else(|| value.get("type").and_then(Value::as_str))
}

fn payload_index_type_matches(actual: &str, expected: PayloadFieldSchema) -> bool {
    match expected {
        PayloadFieldSchema::Keyword => actual.eq_ignore_ascii_case("keyword"),
        PayloadFieldSchema::Bool => {
            actual.eq_ignore_ascii_case("bool") || actual.eq_ignore_ascii_case("boolean")
        }
        PayloadFieldSchema::Integer => actual.eq_ignore_ascii_case("integer"),
        PayloadFieldSchema::Float => actual.eq_ignore_ascii_case("float"),
    }
}

fn payload_index_schema_error(
    collection: &str,
    field_name: &str,
    expected: PayloadFieldSchema,
    actual: &str,
) -> String {
    format!(
        "Qdrant collection `{collection}` payload index `{field_name}` is incompatible with this service: expected {expected}, found {actual}. Delete and recreate the payload index, or set QDRANT_COLLECTION to a new empty collection name and re-index media."
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        payload_index_schema_error, payload_index_type, payload_index_type_matches,
        required_payload_indexes, validate_collection_vectors, PayloadFieldSchema,
    };

    #[test]
    fn matching_collection_schema_is_valid() {
        let vectors = json!({
            "visual": { "size": 512, "distance": "Cosine" },
            "face": { "size": 256, "distance": "Cosine" }
        });

        assert!(validate_collection_vectors("images", 512, 256, &vectors).is_ok());
    }

    #[test]
    fn mismatched_collection_schema_reports_remediation() {
        let vectors = json!({
            "visual": { "size": 384, "distance": "Dot" },
            "face": { "size": 256, "distance": "Cosine" }
        });

        let error = validate_collection_vectors("images", 512, 256, &vectors).unwrap_err();

        assert!(error.contains("collection `images` is incompatible"));
        assert!(error.contains("expected named vectors `visual` size 512 and `face` size 256"));
        assert!(error.contains("found visual vector size 384 with Dot distance"));
        assert!(error.contains("set QDRANT_COLLECTION to a new empty collection name"));
    }

    #[test]
    fn legacy_collection_schema_is_rejected() {
        let vectors = json!({ "size": 512, "distance": "Cosine" });

        let error = validate_collection_vectors("images", 512, 256, &vectors).unwrap_err();

        assert!(error.contains("uses legacy vector schema"));
    }

    #[test]
    fn required_payload_indexes_cover_filter_fields() {
        let indexes = required_payload_indexes();
        let fields = indexes
            .iter()
            .map(|index| (index.field_name, index.field_schema))
            .collect::<Vec<_>>();

        assert_eq!(
            fields,
            vec![
                ("point_kind", PayloadFieldSchema::Keyword),
                ("id", PayloadFieldSchema::Keyword),
                ("source_uri", PayloadFieldSchema::Keyword),
                ("source_item_uri", PayloadFieldSchema::Keyword),
                ("media_id", PayloadFieldSchema::Keyword),
                ("source_type", PayloadFieldSchema::Keyword),
                ("media_kind", PayloadFieldSchema::Keyword),
                ("photo_has_gps", PayloadFieldSchema::Bool),
                ("width", PayloadFieldSchema::Integer),
                ("height", PayloadFieldSchema::Integer),
                ("size_bytes", PayloadFieldSchema::Integer),
                ("modified_at", PayloadFieldSchema::Float),
                ("photo_capture_time_epoch", PayloadFieldSchema::Float),
            ]
        );
    }

    #[test]
    fn payload_index_schema_accepts_compatible_types() {
        let schema = json!({
            "media_kind": { "data_type": "keyword" },
            "photo_has_gps": { "data_type": "bool" },
            "width": { "data_type": "integer" },
            "modified_at": { "data_type": "float" }
        });

        assert!(payload_index_type_matches(
            payload_index_type(Some(&schema), "media_kind").unwrap(),
            PayloadFieldSchema::Keyword
        ));
        assert!(payload_index_type_matches(
            payload_index_type(Some(&schema), "photo_has_gps").unwrap(),
            PayloadFieldSchema::Bool
        ));
        assert!(payload_index_type_matches(
            payload_index_type(Some(&schema), "width").unwrap(),
            PayloadFieldSchema::Integer
        ));
        assert!(payload_index_type_matches(
            payload_index_type(Some(&schema), "modified_at").unwrap(),
            PayloadFieldSchema::Float
        ));
    }

    #[test]
    fn incompatible_payload_index_schema_reports_remediation() {
        let error = payload_index_schema_error(
            "images",
            "modified_at",
            PayloadFieldSchema::Float,
            "keyword",
        );

        assert!(error.contains("payload index `modified_at` is incompatible"));
        assert!(error.contains("expected float, found keyword"));
        assert!(error.contains("set QDRANT_COLLECTION to a new empty collection name"));
    }
}
