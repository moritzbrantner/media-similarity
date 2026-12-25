use super::payload::PayloadBuildOptions;
use super::recorder::IndexRunRecorder;
use super::{ImageIndexer, IndexOneOutcome};
use crate::workers::media::faces::{detect_media_faces, store_media_faces};
use crate::workers::media::image_io::image_id_for_uri;
use crate::workers::media::video::decode_source_video_scenes_cancellable;
use crate::workers::sources::SourceImage;
use crate::workers::workflows::MediaFileKind;

impl ImageIndexer {
    pub(super) async fn index_video(
        &self,
        source_image: &SourceImage,
        recorder: &mut IndexRunRecorder,
    ) -> Result<IndexOneOutcome, String> {
        let (settings, _workflow) = self.workflow_settings(MediaFileKind::Video)?;
        recorder.check_cancelled()?;
        let scenes = source_image
            .with_local_media_path(&settings, |path| {
                decode_source_video_scenes_cancellable(
                    path,
                    &source_image.id_base,
                    &settings,
                    || recorder.is_cancelled(),
                )
            })
            .await?;
        let mut analyzed = Vec::new();
        let total = scenes.len();
        for (index, scene) in scenes.iter().enumerate() {
            recorder.current_part("video_scene", index, total);
            recorder.check_cancelled()?;
            let id_base = format!("{}#scene={}", source_image.id_base, scene.scene_index + 1);
            let media_id = image_id_for_uri(&id_base);
            let faces = detect_media_faces(&settings, &scene.media, &media_id, || {
                recorder.is_cancelled()
            })
            .await?;
            recorder.check_cancelled()?;
            let vector = self.embed_media(&scene.media, &settings, recorder).await?;
            analyzed.push((scene, media_id, faces, vector));
        }

        // Every model has delivered for every scene; only now is anything stored.
        let mut points = Vec::new();
        for (scene, media_id, faces, vector) in analyzed {
            let face_analysis = store_media_faces(
                &settings,
                self.store.as_ref(),
                faces,
                &media_id,
                Some(source_image.source_uri.clone()),
                Some(source_image.item_uri.clone()),
                || recorder.is_cancelled(),
            )
            .await?;
            recorder.check_cancelled()?;
            let payload = self.build_payload(
                source_image,
                &scene.media,
                &settings,
                PayloadBuildOptions::new(&face_analysis, scene.ocr.clone()).with_video_scene(scene),
            )?;
            points.push((payload, vector));
        }
        self.commit_points(points, recorder).await
    }
}
