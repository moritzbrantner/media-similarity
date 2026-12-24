use super::cancel::await_with_cancel;
use super::embed_media_with_cancel;
use super::payload::PayloadBuildOptions;
use super::recorder::IndexRunRecorder;
use super::{source_file_kind, ImageIndexer, IndexOneOutcome};
use crate::workers::media::faces::analyze_faces_for_media_cancellable;
use crate::workers::media::image_io::image_id_for_uri;
use crate::workers::media::ocr::extract_media_ocr;
use crate::workers::media::photo_metadata::extract_photo_metadata;
use crate::workers::sources::SourceImage;

impl ImageIndexer {
    pub(super) async fn index_one(
        &self,
        source_image: &SourceImage,
        recorder: &mut IndexRunRecorder,
    ) -> Result<IndexOneOutcome, String> {
        recorder.check_cancelled()?;
        let kind = source_file_kind(source_image);
        if source_image.is_video() {
            return self.index_video(source_image, recorder).await;
        }
        if source_image.is_audio() {
            return self.index_audio(source_image, recorder).await;
        }
        if source_image.is_pdf() {
            return self.index_pdf(source_image, recorder).await;
        }

        let (settings, workflow) = self.workflow_settings(kind)?;
        recorder.current_part("metadata", 0, 7);
        recorder.check_cancelled()?;
        let photo_metadata = if workflow.processor_enabled("photo.extract_metadata")
            && !source_image.is_video()
            && !source_image.is_audio()
            && !source_image.is_pdf()
        {
            source_image
                    .with_local_media_path(&settings, |path| match extract_photo_metadata(path) {
                        Ok(metadata) => Ok(metadata),
                        Err(error) => {
                            tracing::warn!(%error, path = %path.display(), "photo metadata extraction failed");
                            Ok(None)
                        }
                    })
                    .await?
        } else {
            None
        };
        recorder.check_cancelled()?;
        recorder.current_part("decode", 1, 7);
        let media = source_image.load_media(&settings).await?;
        recorder.check_cancelled()?;
        recorder.current_part("face_analysis", 2, 7);
        let media_id = image_id_for_uri(&source_image.id_base);
        let face_analysis = analyze_faces_for_media_cancellable(
            &settings,
            self.store.as_ref(),
            &media,
            &media_id,
            Some(source_image.source_uri.clone()),
            Some(source_image.item_uri.clone()),
            || recorder.is_cancelled(),
        )
        .await?;
        recorder.check_cancelled()?;
        recorder.current_part("ocr", 3, 7);
        let ocr_analysis = extract_media_ocr(&media, &settings).unwrap_or_else(|error| {
            tracing::warn!(%error, "OCR extraction failed");
            Default::default()
        });
        recorder.check_cancelled()?;
        recorder.current_part("payload", 4, 7);
        let payload = self.build_payload(
            source_image,
            &media,
            &settings,
            PayloadBuildOptions::new(&face_analysis)
                .with_photo_metadata(photo_metadata)
                .with_ocr(ocr_analysis)
                .with_animated_thumbnail(workflow.processor_enabled("thumbnail.ensure_animated")),
        )?;
        recorder.current_part("embedding", 5, 7);
        let vector = embed_media_with_cancel(
            self.embedder.clone(),
            media.sampled_frames.clone(),
            settings.gif_motion_weight,
            recorder,
        )
        .await?;
        recorder.check_cancelled()?;
        recorder.current_part("qdrant", 6, 7);
        await_with_cancel(self.store.upsert_media(&payload, vector), recorder).await??;
        recorder.committed_point(&payload.id);
        Ok(IndexOneOutcome::single(payload.id))
    }
}
