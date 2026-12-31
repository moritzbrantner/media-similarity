//! Qdrant filter conditions and the translation of [`MediaSearchFilter`] into them.

use serde::Serialize;
use serde_json::Value;

use crate::storage::MediaSearchFilter;

#[derive(Clone, Serialize)]
pub(super) struct Filter {
    pub(super) must: Vec<Condition>,
}

/// A Qdrant filter condition: a field condition, or `is_empty` (the key is missing, null or an
/// empty array).
#[derive(Clone, Serialize)]
#[serde(untagged)]
pub(super) enum Condition {
    Field(FieldCondition),
    IsEmpty { is_empty: PayloadKey },
    HasId { has_id: Vec<String> },
}

impl From<FieldCondition> for Condition {
    fn from(condition: FieldCondition) -> Self {
        Self::Field(condition)
    }
}

#[derive(Clone, Serialize)]
pub(super) struct PayloadKey {
    pub(super) key: String,
}

#[derive(Clone, Serialize)]
pub(super) struct FieldCondition {
    pub(super) key: String,
    #[serde(rename = "match", skip_serializing_if = "Option::is_none")]
    pub(super) condition_match: Option<Match>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) range: Option<RangeCondition>,
}

#[derive(Clone, Serialize)]
pub(super) struct RangeCondition {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) gte: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) lte: Option<f64>,
}

/// What a field has to equal: one value, or any of several keywords.
#[derive(Clone, Serialize)]
#[serde(untagged)]
pub(super) enum Match {
    Value { value: Value },
    Any { any: Vec<String> },
}

pub(super) fn kind_filter(kind: &'static str) -> Filter {
    Filter {
        must: vec![field_condition("point_kind", kind).into()],
    }
}

pub(super) fn media_search_filter(filter: Option<MediaSearchFilter>) -> Option<Filter> {
    let mut conditions = vec![field_condition("point_kind", "media")];
    let Some(filter) = filter else {
        return Some(Filter {
            must: conditions.into_iter().map(Condition::from).collect(),
        });
    };
    if let Some(source_type) = filter.source_type {
        conditions.push(field_condition("source_type", source_type));
    }
    if let Some(media_kind) = filter.media_kind {
        conditions.push(field_condition("media_kind", media_kind));
    }
    if let Some(has_gps) = filter.has_gps {
        conditions.push(bool_field_condition("photo_has_gps", has_gps));
    }
    push_range(
        &mut conditions,
        "width",
        filter.min_width.map(f64::from),
        filter.max_width.map(f64::from),
    );
    push_range(
        &mut conditions,
        "height",
        filter.min_height.map(f64::from),
        filter.max_height.map(f64::from),
    );
    push_range(
        &mut conditions,
        "size_bytes",
        filter.min_size_bytes.map(|value| value as f64),
        filter.max_size_bytes.map(|value| value as f64),
    );
    push_range(
        &mut conditions,
        "modified_at",
        filter.modified_from,
        filter.modified_to,
    );
    push_range(
        &mut conditions,
        "photo_capture_time_epoch",
        filter.captured_from,
        filter.captured_to,
    );
    let mut must: Vec<Condition> = conditions.into_iter().map(Condition::from).collect();
    if let Some(ids) = filter.ids {
        must.push(Condition::HasId { has_id: ids });
    }
    Some(Filter { must })
}

fn push_range(
    conditions: &mut Vec<FieldCondition>,
    key: &'static str,
    gte: Option<f64>,
    lte: Option<f64>,
) {
    if gte.is_some() || lte.is_some() {
        conditions.push(range_field_condition(key, gte, lte));
    }
}

pub(super) fn is_empty_condition(key: impl Into<String>) -> Condition {
    Condition::IsEmpty {
        is_empty: PayloadKey { key: key.into() },
    }
}

pub(super) fn field_condition(key: impl Into<String>, value: impl Into<String>) -> FieldCondition {
    FieldCondition {
        key: key.into(),
        condition_match: Some(Match::Value {
            value: Value::String(value.into()),
        }),
        range: None,
    }
}

/// The field holds one of `values`.
pub(super) fn any_of_condition(key: impl Into<String>, values: &[&str]) -> FieldCondition {
    FieldCondition {
        key: key.into(),
        condition_match: Some(Match::Any {
            any: values.iter().map(|value| (*value).to_string()).collect(),
        }),
        range: None,
    }
}

fn bool_field_condition(key: impl Into<String>, value: bool) -> FieldCondition {
    FieldCondition {
        key: key.into(),
        condition_match: Some(Match::Value {
            value: Value::Bool(value),
        }),
        range: None,
    }
}

fn range_field_condition(
    key: impl Into<String>,
    gte: Option<f64>,
    lte: Option<f64>,
) -> FieldCondition {
    FieldCondition {
        key: key.into(),
        condition_match: None,
        range: Some(RangeCondition { gte, lte }),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::media_search_filter;
    use crate::storage::MediaSearchFilter;

    #[test]
    fn media_search_filter_serializes_exact_and_range_conditions() {
        let filter = media_search_filter(Some(MediaSearchFilter {
            source_type: Some("s3".to_string()),
            media_kind: Some("static_image".to_string()),
            has_gps: Some(true),
            min_width: Some(640),
            max_width: Some(1920),
            modified_from: Some(1_700_000_000.0),
            ..MediaSearchFilter::default()
        }))
        .unwrap();

        let value = serde_json::to_value(filter).unwrap();
        assert_eq!(
            value,
            json!({
                "must": [
                    { "key": "point_kind", "match": { "value": "media" } },
                    { "key": "source_type", "match": { "value": "s3" } },
                    { "key": "media_kind", "match": { "value": "static_image" } },
                    { "key": "photo_has_gps", "match": { "value": true } },
                    { "key": "width", "range": { "gte": 640.0, "lte": 1920.0 } },
                    { "key": "modified_at", "range": { "gte": 1_700_000_000.0 } }
                ]
            })
        );
    }

    #[test]
    fn media_search_filter_serializes_combined_metadata_bounds() {
        let filter = media_search_filter(Some(MediaSearchFilter {
            source_type: Some("local".to_string()),
            media_kind: Some("pdf_page".to_string()),
            has_gps: Some(false),
            min_width: Some(320),
            max_width: Some(640),
            min_height: Some(200),
            max_height: Some(480),
            min_size_bytes: Some(1_024),
            max_size_bytes: Some(2_048),
            modified_from: Some(1_700_000_000.0),
            modified_to: Some(1_700_086_400.0),
            captured_from: Some(1_600_000_000.0),
            captured_to: Some(1_600_086_400.0),
            ..Default::default()
        }))
        .unwrap();

        let value = serde_json::to_value(filter).unwrap();

        assert_eq!(
            value,
            json!({
                "must": [
                    { "key": "point_kind", "match": { "value": "media" } },
                    { "key": "source_type", "match": { "value": "local" } },
                    { "key": "media_kind", "match": { "value": "pdf_page" } },
                    { "key": "photo_has_gps", "match": { "value": false } },
                    { "key": "width", "range": { "gte": 320.0, "lte": 640.0 } },
                    { "key": "height", "range": { "gte": 200.0, "lte": 480.0 } },
                    { "key": "size_bytes", "range": { "gte": 1024.0, "lte": 2048.0 } },
                    { "key": "modified_at", "range": { "gte": 1_700_000_000.0, "lte": 1_700_086_400.0 } },
                    { "key": "photo_capture_time_epoch", "range": { "gte": 1_600_000_000.0, "lte": 1_600_086_400.0 } }
                ]
            })
        );
    }
}
