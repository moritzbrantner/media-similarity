//! Re-indexing a changed photo or video scene: which face points of the item are left in the store.

use image::{ImageBuffer, Rgb};
use image_similarity_service::config::Settings;
use image_similarity_service::storage::qdrant::{QdrantHttpOptions, QdrantImageStore};
use image_similarity_service::storage::MediaVectorStore;
use image_similarity_service::workers::media::faces::{
    detect_media_faces, store_media_faces, DetectedFace, FaceAnalysis, FaceBox, MediaFaces,
};
use image_similarity_service::workers::media::media::{DecodedMedia, MediaFrame, MediaKind};

mod support;

use support::fake_qdrant::FakeQdrant;

const FACE_VECTOR_SIZE: usize = 4;

async fn face_store(qdrant: &FakeQdrant) -> QdrantImageStore {
    let store = QdrantImageStore::new(
        qdrant.base_url.clone(),
        "media",
        FACE_VECTOR_SIZE,
        FACE_VECTOR_SIZE,
        QdrantHttpOptions {
            request_timeout_ms: 5_000,
            connect_timeout_ms: 1_000,
            retry_attempts: 0,
            retry_backoff_ms: 10,
        },
    );
    store.ensure_collection().await.unwrap();
    store
}

/// Face `index` of the first frame of `media_id`. Faces with different indexes are different
/// people: their embeddings are orthogonal.
fn face(media_id: &str, index: usize) -> DetectedFace {
    let mut embedding = vec![0.0; FACE_VECTOR_SIZE];
    embedding[index] = 1.0;
    DetectedFace {
        face_id: format!("{media_id}#face=0-{index}"),
        frame_index: 0,
        bbox: FaceBox::default(),
        confidence: 0.9,
        embedding,
    }
}

async fn index_faces(store: &QdrantImageStore, media_id: &str, faces: Vec<DetectedFace>) {
    store_media_faces(
        &Settings::default(),
        store,
        MediaFaces::Analyzed(faces),
        media_id,
        None,
        None,
        || false,
    )
    .await
    .unwrap();
}

/// The ids of the stored face points of `media_id`, sorted.
async fn stored_face_ids(store: &QdrantImageStore, media_id: &str) -> Vec<String> {
    let mut ids = store
        .scroll_face_points()
        .await
        .unwrap()
        .into_iter()
        .filter_map(|point| point.payload)
        .filter(|payload| payload["media_id"] == media_id)
        .map(|payload| payload["face_id"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    ids.sort();
    ids
}

#[tokio::test]
async fn faces_that_are_gone_from_a_reindexed_item_leave_the_store() {
    let qdrant = FakeQdrant::spawn().await;
    let store = face_store(&qdrant).await;
    index_faces(
        &store,
        "photo",
        vec![face("photo", 0), face("photo", 1), face("photo", 2)],
    )
    .await;
    index_faces(&store, "other", vec![face("other", 1), face("other", 2)]).await;

    index_faces(&store, "photo", vec![face("photo", 0)]).await;

    assert_eq!(stored_face_ids(&store, "photo").await, ["photo#face=0-0"]);
    assert_eq!(
        stored_face_ids(&store, "other").await,
        ["other#face=0-1", "other#face=0-2"]
    );
}

#[tokio::test]
async fn a_reindexed_item_without_faces_keeps_no_face_points() {
    let qdrant = FakeQdrant::spawn().await;
    let store = face_store(&qdrant).await;
    index_faces(&store, "photo", vec![face("photo", 0), face("photo", 1)]).await;
    index_faces(&store, "other", vec![face("other", 0)]).await;

    index_faces(&store, "photo", Vec::new()).await;

    assert!(stored_face_ids(&store, "photo").await.is_empty());
    assert_eq!(stored_face_ids(&store, "other").await, ["other#face=0-0"]);
}

fn one_frame() -> DecodedMedia {
    let image = ImageBuffer::from_pixel(8, 8, Rgb([0, 0, 0]));
    let frame = MediaFrame {
        image: image.clone(),
        delay_ms: 1,
    };
    DecodedMedia {
        kind: MediaKind::StaticImage,
        width: 8,
        height: 8,
        frame_count: None,
        duration_ms: None,
        poster: image,
        sampled_frames: vec![frame.clone()],
        preview_frames: vec![frame],
        audio_analysis: None,
    }
}

/// Analyses and stores the faces of "photo" the way the indexer does: the faces are stored only
/// when the analysis has delivered them.
async fn reindex_photo(
    store: &QdrantImageStore,
    settings: &Settings,
    cancelled: bool,
) -> Result<FaceAnalysis, String> {
    let faces = detect_media_faces(settings, &one_frame(), "photo", || cancelled).await?;
    store_media_faces(settings, store, faces, "photo", None, None, || cancelled).await
}

#[tokio::test]
async fn an_analysis_that_did_not_run_to_its_end_removes_no_face_points() {
    let qdrant = FakeQdrant::spawn().await;
    let store = face_store(&qdrant).await;
    index_faces(&store, "photo", vec![face("photo", 0), face("photo", 1)]).await;
    let before = ["photo#face=0-0", "photo#face=0-1"];
    let scratch = tempfile::tempdir().unwrap();
    let models_missing = Settings {
        face_analysis_enabled: true,
        model_bundle_dir: scratch.path().join("bundles"),
        face_detection_model_path: scratch.path().join("detector.onnx"),
        face_embedding_model_path: scratch.path().join("embedder.onnx"),
        ..Settings::default()
    };
    let switched_off = Settings {
        face_analysis_enabled: false,
        ..Settings::default()
    };

    let failed = reindex_photo(&store, &models_missing, false).await;
    assert!(
        failed
            .as_ref()
            .is_err_and(|error| error.contains("the model is not available")),
        "{failed:?}"
    );
    assert_eq!(stored_face_ids(&store, "photo").await, before);

    let cancelled = reindex_photo(&store, &models_missing, true).await;
    assert_eq!(cancelled, Err("job cancelled".to_string()));
    assert_eq!(stored_face_ids(&store, "photo").await, before);

    let not_analyzed = reindex_photo(&store, &switched_off, false).await;
    assert_eq!(not_analyzed, Ok(FaceAnalysis::default()));
    assert_eq!(stored_face_ids(&store, "photo").await, before);

    // Cancelled after the analysis found no faces, before anything is stored.
    let cancelled_before_storing = store_media_faces(
        &Settings::default(),
        &store,
        MediaFaces::Analyzed(Vec::new()),
        "photo",
        None,
        None,
        || true,
    )
    .await;
    assert_eq!(cancelled_before_storing, Err("job cancelled".to_string()));
    assert_eq!(stored_face_ids(&store, "photo").await, before);
}
