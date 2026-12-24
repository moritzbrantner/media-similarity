use super::cancel::await_with_cancel;
use super::payload::PayloadBuildOptions;
use super::recorder::IndexRunRecorder;
use super::{embed_media_with_cancel, ImageIndexer, IndexOneOutcome};
use crate::workers::media::faces::analyze_faces_for_media_cancellable;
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
        let mut outcome = IndexOneOutcome::default();
        let total = scenes.len();
        for (index, scene) in scenes.iter().enumerate() {
            recorder.current_part("video_scene", index, total);
            recorder.check_cancelled()?;
            let id_base = format!("{}#scene={}", source_image.id_base, scene.scene_index + 1);
            let media_id = image_id_for_uri(&id_base);
            let face_analysis = analyze_faces_for_media_cancellable(
                &settings,
                self.store.as_ref(),
                &scene.media,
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
                PayloadBuildOptions::new(&face_analysis).with_video_scene(scene),
            )?;
            let vector = embed_media_with_cancel(
                self.embedder.clone(),
                scene.media.sampled_frames.clone(),
                settings.gif_motion_weight,
                recorder,
            )
            .await?;
            recorder.check_cancelled()?;
            let point_id = payload.id.clone();
            await_with_cancel(self.store.upsert_media(&payload, vector), recorder).await??;
            recorder.committed_point(&point_id);
            outcome.insert(point_id);
        }
        Ok(outcome)
    }
}
