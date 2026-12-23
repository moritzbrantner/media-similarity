use std::fs;
use std::time::Duration;

use image_similarity_service::config::parse_extensions;
use image_similarity_service::workers::deletion::delete_indexed_media;
use image_similarity_service::workers::media::image_io::load_image;

mod support;

use support::harness::TestApp;
use support::media_fixtures::{test_media_payload, write_pattern_image};

#[tokio::test]
async fn reindexing_a_changed_image_replaces_its_thumbnail() {
    let app = TestApp::new(|settings| {
        settings.image_extensions = parse_extensions(".png").unwrap();
        settings.face_analysis_enabled = false;
        settings.indexing_ledger_file = settings.upload_dir.join("ledger.json");
    })
    .await;
    let image = app.source_path("changing.png");
    write_pattern_image(&image, 40, 20, [220, 30, 30], [35, 35, 35]);
    app.index().await;
    let first = &app.stored_media_payloads()[0];
    let thumbnail = app
        .state
        .settings
        .thumbnail_dir
        .join(format!("{}.jpg", first.id));
    let landscape = load_image(&thumbnail).unwrap();
    assert!(landscape.width() > landscape.height());

    tokio::time::sleep(Duration::from_millis(20)).await;
    write_pattern_image(&image, 20, 40, [30, 160, 80], [230, 230, 40]);
    app.index().await;

    let payloads = app.stored_media_payloads();
    assert_eq!((payloads[0].width, payloads[0].height), (20, 40));
    let portrait = load_image(&thumbnail).unwrap();
    assert!(
        portrait.width() < portrait.height(),
        "the thumbnail still shows the replaced image"
    );
}

#[tokio::test]
async fn deleting_one_scene_keeps_the_source_video_its_siblings_still_use() {
    let app = TestApp::new(|_| {}).await;
    let ids = [
        "00000000-0000-4000-8000-000000000001",
        "00000000-0000-4000-8000-000000000002",
    ];
    for (index, id) in ids.iter().enumerate() {
        let mut scene = test_media_payload(id, "clip.mp4");
        scene.media_kind = "video_scene".to_string();
        scene.source_item_uri = Some("/images/clip.mp4".to_string());
        scene.full_video_url = Some("/uploads/source-videos/clip.mp4".to_string());
        scene.scene_clip_url = Some(format!("/uploads/source-scenes/clip/scene-{index}.mp4"));
        app.seed_media_payload(scene).await;
    }
    let settings = &app.state.settings;
    let video = settings.upload_dir.join("source-videos/clip.mp4");
    let clips = [0, 1].map(|index| {
        settings
            .upload_dir
            .join(format!("source-scenes/clip/scene-{index}.mp4"))
    });
    for path in clips.iter().chain([&video]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"media").unwrap();
    }

    let store = app.state.store.as_ref();
    let response = delete_indexed_media(settings, store, ids[1]).await;
    assert_eq!(response.errors, Vec::<String>::new());
    assert_eq!(response.deleted_points, 1);
    assert!(!clips[1].exists());
    assert!(clips[0].exists());
    assert!(video.exists(), "scene 1 still links to the source video");

    delete_indexed_media(settings, store, ids[0]).await;
    assert!(!video.exists(), "the last scene takes the video with it");
}
