//! S3 and MinIO sources: enumeration and the client built from [`SourceSettings`].

use futures_util::TryStreamExt;
use object_store::aws::AmazonS3Builder;
use object_store::path::Path as ObjectPath;
use object_store::ObjectStore;
use url::Url;

use super::item::{ObjectSourceKind, ObjectStoreObjectRef, SourceImage, SourceLoader};
use super::spec::{normalized_object_prefix, object_store_uri};
use super::SourceUnavailable;
use crate::config::{Settings, SourceSettings};
use crate::workers::media::video::is_video_extension;

#[derive(Clone, Debug)]
pub struct ObjectStoreSource {
    id: String,
    scheme: String,
    bucket: String,
    prefix: String,
    pub(super) uri: String,
    settings: SourceSettings,
}

impl ObjectStoreSource {
    pub(super) fn from_url(
        id: impl Into<String>,
        url: &Url,
        settings: &Settings,
    ) -> Result<Self, String> {
        let scheme = url.scheme().to_string();
        let bucket = url
            .host_str()
            .filter(|bucket| !bucket.trim().is_empty())
            .ok_or_else(|| format!("Missing bucket in {url}"))?
            .to_string();
        let prefix = normalized_object_prefix(url.path());
        let uri = object_store_uri(&scheme, &bucket, &prefix);
        Ok(Self {
            id: id.into(),
            scheme,
            bucket,
            prefix,
            uri,
            settings: settings.source_settings(),
        })
    }

    pub(super) async fn iter_images(&self) -> Result<Vec<SourceImage>, SourceUnavailable> {
        let store = object_store_for(&self.scheme, &self.bucket, &self.settings)
            .map_err(|error| SourceUnavailable(format!("{}: {error}", self.uri)))?;
        let prefix = if self.prefix.is_empty() {
            None
        } else {
            Some(ObjectPath::from(self.prefix.as_str()))
        };
        let objects = store
            .list(prefix.as_ref())
            .try_collect::<Vec<_>>()
            .await
            .map_err(|error| SourceUnavailable(format!("{}: {error}", self.uri)))?;
        let mut images = Vec::new();
        for object in objects {
            let key = object.location.to_string();
            if key.ends_with('/') {
                continue;
            }
            let Some(filename) = key.rsplit('/').next().filter(|part| !part.is_empty()) else {
                continue;
            };
            let extension = filename
                .rsplit_once('.')
                .map(|(_, extension)| format!(".{}", extension.to_ascii_lowercase()));
            let Some(kind) = extension
                .as_ref()
                .and_then(|extension| object_source_kind(extension, &self.settings))
            else {
                continue;
            };
            let item_uri = object_store_uri(&self.scheme, &self.bucket, &key);
            images.push(SourceImage {
                source_id: self.id.clone(),
                source_type: self.scheme.clone(),
                source_uri: self.uri.clone(),
                item_uri: item_uri.clone(),
                id_base: item_uri.clone(),
                display_path: item_uri,
                relative_path: object_relative_path(&key, &self.prefix),
                filename: filename.to_string(),
                size_bytes: object.size,
                modified_at: object
                    .last_modified
                    .timestamp_nanos_opt()
                    .map(|nanos| nanos as f64 / 1_000_000_000.0)
                    .unwrap_or_else(|| object.last_modified.timestamp() as f64),
                loader: SourceLoader::ObjectStoreObject(ObjectStoreObjectRef {
                    scheme: self.scheme.clone(),
                    bucket: self.bucket.clone(),
                    key,
                    kind,
                }),
            });
        }
        Ok(images)
    }
}

fn object_source_kind(extension: &str, settings: &SourceSettings) -> Option<ObjectSourceKind> {
    if is_video_extension(extension) {
        Some(ObjectSourceKind::Video)
    } else if settings.audio_extensions.contains(extension) {
        Some(ObjectSourceKind::Audio)
    } else if settings.pdf_extensions.contains(extension) {
        Some(ObjectSourceKind::Pdf)
    } else if settings.image_extensions.contains(extension) {
        Some(ObjectSourceKind::Image)
    } else {
        None
    }
}

pub(super) fn object_store_for(
    scheme: &str,
    bucket: &str,
    settings: &SourceSettings,
) -> Result<object_store::aws::AmazonS3, String> {
    if bucket.trim().is_empty() {
        return Err("object-store source is missing a bucket".to_string());
    }

    let endpoint = object_store_endpoint(scheme, settings);
    let access_key = object_store_access_key(scheme, settings);
    let secret_key = object_store_secret_key(scheme, settings);
    let region = if scheme == "s3" {
        settings.s3_region.clone()
    } else {
        settings
            .s3_region
            .clone()
            .if_empty_then("us-east-1".to_string())
    };
    let allow_http = if scheme == "minio" {
        !settings.minio_secure || settings.s3_allow_http
    } else {
        settings.s3_allow_http
    };

    let mut builder = AmazonS3Builder::from_env()
        .with_bucket_name(bucket)
        .with_region(region);
    if let Some(endpoint) = endpoint {
        builder = builder
            .with_endpoint(endpoint)
            .with_virtual_hosted_style_request(false);
    }
    if let Some(access_key) = access_key {
        builder = builder.with_access_key_id(access_key);
    }
    if let Some(secret_key) = secret_key {
        builder = builder.with_secret_access_key(secret_key);
    }
    if allow_http {
        builder = builder.with_allow_http(true);
    }
    builder.build().map_err(|error| error.to_string())
}

fn object_store_endpoint(scheme: &str, settings: &SourceSettings) -> Option<String> {
    let endpoint = match scheme {
        "minio" => settings
            .minio_endpoint
            .clone()
            .or_else(|| settings.s3_endpoint.clone()),
        "s3" => settings
            .s3_endpoint
            .clone()
            .or_else(|| settings.minio_endpoint.clone()),
        _ => None,
    }?;
    Some(normalized_endpoint(
        endpoint,
        if scheme == "minio" {
            settings.minio_secure
        } else {
            !settings.s3_allow_http
        },
    ))
}

fn normalized_endpoint(endpoint: String, secure: bool) -> String {
    if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
        endpoint
    } else if secure {
        format!("https://{endpoint}")
    } else {
        format!("http://{endpoint}")
    }
}

fn object_store_access_key(scheme: &str, settings: &SourceSettings) -> Option<String> {
    match scheme {
        "minio" => settings
            .minio_access_key
            .clone()
            .or_else(|| settings.s3_access_key_id.clone()),
        "s3" => settings
            .s3_access_key_id
            .clone()
            .or_else(|| settings.minio_access_key.clone()),
        _ => None,
    }
}

fn object_store_secret_key(scheme: &str, settings: &SourceSettings) -> Option<String> {
    match scheme {
        "minio" => settings
            .minio_secret_key
            .clone()
            .or_else(|| settings.s3_secret_access_key.clone()),
        "s3" => settings
            .s3_secret_access_key
            .clone()
            .or_else(|| settings.minio_secret_key.clone()),
        _ => None,
    }
}

trait EmptyStringDefault {
    fn if_empty_then(self, default: String) -> String;
}

impl EmptyStringDefault for String {
    fn if_empty_then(self, default: String) -> String {
        if self.trim().is_empty() {
            default
        } else {
            self
        }
    }
}

fn object_relative_path(key: &str, prefix: &str) -> String {
    let prefix = prefix.trim_matches('/');
    if prefix.is_empty() {
        return key.to_string();
    }
    key.strip_prefix(prefix)
        .map(|relative| relative.trim_start_matches('/').to_string())
        .filter(|relative| !relative.is_empty())
        .unwrap_or_else(|| key.to_string())
}

#[cfg(test)]
mod tests {
    use super::{object_relative_path, ObjectStoreSource};
    use crate::config::Settings;

    #[test]
    fn object_store_uri_normalization_preserves_bucket_and_prefix() {
        let source_uri = |url| {
            ObjectStoreSource::from_url("id", url, &Settings::default())
                .unwrap()
                .uri
        };
        let minio = url::Url::parse("minio://images/catalog/").unwrap();
        let s3 = url::Url::parse("s3://archive/family/2024").unwrap();
        assert_eq!(source_uri(&minio), "minio://images/catalog");
        assert_eq!(source_uri(&s3), "s3://archive/family/2024");
    }

    #[test]
    fn object_relative_paths_trim_configured_prefix() {
        assert_eq!(
            object_relative_path("family/2024/photo.jpg", "family/2024"),
            "photo.jpg"
        );
        assert_eq!(
            object_relative_path("other/photo.jpg", "family/2024"),
            "other/photo.jpg"
        );
    }
}
