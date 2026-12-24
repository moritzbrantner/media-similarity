//! Configured media sources: specs, enumeration and reading of source items.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use url::Url;

use crate::config::Settings;

mod item;
mod local;
mod object_store;
mod spec;

pub use item::SourceImage;
pub use local::LocalFolderSource;
pub use object_store::ObjectStoreSource;
pub use spec::{
    parse_media_source_spec, MediaSource, SourceCapabilities, SourceDiagnostic,
    SourceDiagnosticCode, SourceDiagnosticSeverity, SourceKind,
};

use spec::local_path_from_url;

#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum ImageSource {
    Local(LocalFolderSource),
    ObjectStore(ObjectStoreSource),
    Unavailable(UnavailableSource),
}

impl ImageSource {
    pub fn uri(&self) -> String {
        match self {
            Self::Local(source) => source.uri(),
            Self::ObjectStore(source) => source.uri.clone(),
            Self::Unavailable(source) => source.uri.clone(),
        }
    }

    pub fn local_root(&self) -> Option<&Path> {
        match self {
            Self::Local(source) => Some(source.root()),
            Self::ObjectStore(_) | Self::Unavailable(_) => None,
        }
    }

    pub async fn iter_images(&self) -> Result<Vec<SourceImage>, SourceUnavailable> {
        match self {
            Self::Local(source) => source.iter_images(),
            Self::ObjectStore(source) => source.iter_images().await,
            Self::Unavailable(source) => Err(SourceUnavailable(source.error.clone())),
        }
    }

    pub(crate) fn iter_local_paths(
        &self,
        paths: &BTreeSet<PathBuf>,
    ) -> Result<Vec<SourceImage>, SourceUnavailable> {
        match self {
            Self::Local(source) => source.iter_paths(paths),
            Self::ObjectStore(_) | Self::Unavailable(_) => Ok(Vec::new()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SourceUnavailable(pub String);

#[derive(Clone, Debug)]
pub struct UnavailableSource {
    uri: String,
    error: String,
}

pub fn build_image_sources(settings: &Settings) -> Vec<ImageSource> {
    settings
        .source_specs()
        .into_iter()
        .map(|spec| source_from_spec(&spec, settings))
        .collect()
}

fn source_from_spec(spec: &str, settings: &Settings) -> ImageSource {
    let media_source = parse_media_source_spec(spec);
    match Url::parse(spec) {
        Ok(url) => match url.scheme() {
            "" | "file" | "local" => ImageSource::Local(LocalFolderSource::new(
                media_source.id,
                local_path_from_url(&url),
                settings.image_extensions.clone(),
                settings.audio_extensions.clone(),
                settings.pdf_extensions.clone(),
            )),
            "minio" | "s3" => match ObjectStoreSource::from_url(media_source.id, &url, settings) {
                Ok(source) => ImageSource::ObjectStore(source),
                Err(error) => ImageSource::Unavailable(UnavailableSource {
                    uri: media_source.normalized_uri,
                    error,
                }),
            },
            "video" => ImageSource::Unavailable(UnavailableSource {
                uri: media_source.normalized_uri,
                error: "Video sources are not implemented in the native Rust service yet"
                    .to_string(),
            }),
            "camera" => ImageSource::Unavailable(UnavailableSource {
                uri: media_source.normalized_uri,
                error: "Camera sources are not implemented in the native Rust service yet"
                    .to_string(),
            }),
            _ => ImageSource::Unavailable(UnavailableSource {
                uri: media_source.normalized_uri,
                error: format!("Unsupported image source: {spec}"),
            }),
        },
        Err(_) => ImageSource::Local(LocalFolderSource::new(
            media_source.id,
            PathBuf::from(spec),
            settings.image_extensions.clone(),
            settings.audio_extensions.clone(),
            settings.pdf_extensions.clone(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use image::{ImageBuffer, Rgb};

    use super::{build_image_sources, ImageSource};
    use crate::config::Settings;

    #[test]
    fn build_sources_defaults_to_source_image_dir() {
        let settings = Settings::default();
        let sources = build_image_sources(&settings);
        assert_eq!(sources.len(), 1);
        assert!(matches!(sources[0], ImageSource::Local(_)));
    }

    #[tokio::test]
    async fn local_folder_source_yields_metadata_and_loads_images() {
        let dir = tempfile_dir();
        let image_path = dir.join("sample.jpg");
        ImageBuffer::from_pixel(64, 48, Rgb([1_u8, 2_u8, 3_u8]))
            .save(&image_path)
            .unwrap();
        let settings = Settings {
            source_image_dir: dir.clone(),
            ..Settings::default()
        };
        let source = build_image_sources(&settings).remove(0);
        let items = source.iter_images().await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].source_type, "local");
        assert_eq!(items[0].relative_path, "sample.jpg");
        let media = items[0].load_media(&settings).await.unwrap();
        assert_eq!((media.width, media.height), (64, 48));
    }

    #[tokio::test]
    async fn local_folder_source_yields_video_files() {
        let dir = tempfile_dir();
        fs::write(dir.join("clip.mp4"), b"not a real video").unwrap();
        let settings = Settings {
            source_image_dir: dir.clone(),
            ..Settings::default()
        };
        let source = build_image_sources(&settings).remove(0);
        let items = source.iter_images().await.unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].is_video());
        assert_eq!(items[0].relative_path, "clip.mp4");
    }

    #[tokio::test]
    async fn local_folder_source_yields_audio_files() {
        let dir = tempfile_dir();
        fs::write(dir.join("song.mp3"), b"not real audio").unwrap();
        let settings = Settings {
            source_image_dir: dir.clone(),
            ..Settings::default()
        };
        let source = build_image_sources(&settings).remove(0);
        let items = source.iter_images().await.unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].is_audio());
        assert_eq!(items[0].relative_path, "song.mp3");
    }

    #[tokio::test]
    async fn local_folder_source_yields_pdf_files() {
        let dir = tempfile_dir();
        fs::write(dir.join("paper.PDF"), b"%PDF-1.4\n").unwrap();
        let settings = Settings {
            source_image_dir: dir.clone(),
            ..Settings::default()
        };
        let source = build_image_sources(&settings).remove(0);
        let items = source.iter_images().await.unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].is_pdf());
        assert_eq!(items[0].relative_path, "paper.PDF");
    }

    #[tokio::test]
    async fn unsupported_sources_are_reported_without_panicking() {
        let settings = Settings {
            image_sources: vec![
                "minio://images/catalog".to_string(),
                "video:///demo.mp4".to_string(),
            ],
            ..Settings::default()
        };
        let sources = build_image_sources(&settings);
        assert!(matches!(sources[0], ImageSource::ObjectStore(_)));
        assert!(sources[0].iter_images().await.is_err());
        assert!(matches!(sources[1], ImageSource::Unavailable(_)));
    }

    fn tempfile_dir() -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("image-sim-rust-source-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}
