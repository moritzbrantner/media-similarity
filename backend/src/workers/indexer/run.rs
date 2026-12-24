//! Executes an indexing plan: prunes stale points, indexes pending items, reports the outcome.

use jobs_core::{JobContext, JobProgress};

use super::ledger::{IndexLedgerRunStatus, IndexLedgerRunTotals};
use super::plan::{PendingSource, SourceIndexPlan};
use super::profile::indexing_profile;
use super::recorder::IndexRunRecorder;
use super::{ImageIndexer, IndexOneOutcome, MAX_REPORTED_ERRORS};
use crate::config::Settings;
use crate::domain::models::IndexResponse;
use crate::workers::deletion::delete_indexed_media;
use crate::workers::sources::build_image_sources;

impl ImageIndexer {
    pub(super) async fn index_plan(
        &self,
        plan: Result<SourceIndexPlan, String>,
        context: Option<&JobContext>,
    ) -> IndexResponse {
        let plan = match plan {
            Ok(plan) => plan,
            Err(error) => {
                let source_uris = build_image_sources(&self.settings)
                    .iter()
                    .map(|source| source.uri())
                    .collect();
                let mut tally = RunTally::default();
                tally.fail(format!("Could not prepare indexing plan: {error}"));
                return tally.into_response(&self.settings, source_uris);
            }
        };
        let mut tally = RunTally {
            already_indexed: plan.already_indexed,
            skipped: plan.skipped,
            errors: plan.errors,
            ..RunTally::default()
        };

        if let Some(context) = context {
            let _ = context.info(format!(
                "{} source file(s) already indexed; {} source file(s) need indexing",
                plan.already_indexed,
                plan.pending.len()
            ));
            let _ = context.metadata("already_indexed", plan.already_indexed.to_string());
            let _ = context.metadata("needs_indexing", plan.pending.len().to_string());
        }

        let indexing_profile = indexing_profile(&self.settings);
        let mut recorder = IndexRunRecorder::start(
            self.settings.indexing_ledger_file.clone(),
            context
                .map(|context| context.id().to_string())
                .unwrap_or_else(|| format!("index.sync.{}", uuid::Uuid::new_v4())),
            self.settings.qdrant_collection.clone(),
            indexing_profile.clone(),
            IndexLedgerRunTotals {
                pending: plan.pending.len(),
                already_indexed: plan.already_indexed,
                indexed: 0,
                skipped: plan.skipped,
                failed: 0,
                pruned: 0,
            },
            context,
        );
        recorder.register_pending_sources(
            plan.pending.iter().map(|pending| &pending.source_image),
            &indexing_profile,
        );

        if !plan.prune_point_ids.is_empty() {
            if let Some(context) = context {
                let _ = context.info(format!(
                    "pruning {} stale Qdrant record(s) before indexing",
                    plan.prune_point_ids.len()
                ));
            }
            match self.delete_generated_records(&plan.prune_point_ids).await {
                Ok(deleted) => {
                    tally.pruned += deleted;
                    if let Some(context) = context {
                        let _ = context.metadata("pruned", tally.pruned.to_string());
                    }
                }
                Err(error) => {
                    tally.fail(format!("Could not prune stale Qdrant records: {error}"));
                    if let Some(context) = context {
                        let _ =
                            context.warn(format!("could not prune stale Qdrant records: {error}"));
                    }
                }
            }
            tally.record(&mut recorder);
        }

        let total = plan.pending.len() as u64;
        report_progress(context, 0, total, "indexing pending sources");
        for (index, pending) in plan.pending.iter().enumerate() {
            let source_path = &pending.source_image.display_path;
            if let Err(error) = recorder.check_cancelled() {
                tally.cancel(
                    error,
                    &format!("indexing cancelled before {source_path}"),
                    &mut recorder,
                    context,
                );
                return tally.into_response(&self.settings, plan.source_uris);
            }
            if let Some(context) = context {
                let _ = context.info(format!("indexing {source_path}"));
            }
            recorder.source_started(
                &pending.source_image,
                &indexing_profile,
                index as u64,
                total,
            );

            match self.index_one(&pending.source_image, &mut recorder).await {
                Ok(outcome) => {
                    self.replace_source_points(
                        pending,
                        &outcome,
                        &mut tally,
                        &mut recorder,
                        context,
                    )
                    .await;
                }
                Err(error) if recorder.is_cancelled() || error == "job cancelled" => {
                    recorder.source_cancelled();
                    tally.cancel(
                        error,
                        &format!("indexing cancelled while processing {source_path}"),
                        &mut recorder,
                        context,
                    );
                    return tally.into_response(&self.settings, plan.source_uris);
                }
                Err(error) => {
                    recorder.source_failed(&error);
                    let error = format!("{source_path}: {error}");
                    if let Some(context) = context {
                        let _ = context.warn(error.clone());
                    }
                    tally.fail(error);
                }
            }
            tally.record(&mut recorder);

            let completed = index as u64 + 1;
            report_progress(
                context,
                completed,
                total,
                format!("indexed {completed}/{total} pending source files"),
            );
        }

        if let Some(context) = context {
            tally.report(context);
            let RunTally {
                indexed,
                already_indexed,
                skipped,
                failed,
                pruned,
                ..
            } = &tally;
            let _ = context.info(format!(
                "indexing complete: {indexed} media item(s), {already_indexed} already indexed, {skipped} skipped, {pruned} pruned, {failed} failed"
            ));
        }
        recorder.finish(if tally.failed > 0 {
            IndexLedgerRunStatus::Failed
        } else {
            IndexLedgerRunStatus::Completed
        });

        tally.errors.truncate(MAX_REPORTED_ERRORS);
        tally.into_response(&self.settings, plan.source_uris)
    }

    /// Prunes the points an indexed source had before and no longer produces, then marks it done.
    async fn replace_source_points(
        &self,
        pending: &PendingSource,
        outcome: &IndexOneOutcome,
        tally: &mut RunTally,
        recorder: &mut IndexRunRecorder,
        context: Option<&JobContext>,
    ) {
        let source_path = &pending.source_image.display_path;
        tally.indexed += outcome.indexed;
        let stale_point_ids = pending
            .indexed_point_ids
            .iter()
            .filter(|id| !outcome.point_ids.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        if !stale_point_ids.is_empty() {
            match self.delete_generated_records(&stale_point_ids).await {
                Ok(deleted) => {
                    tally.pruned += deleted;
                    if let Some(context) = context {
                        let _ = context.info(format!(
                            "pruned {} stale record(s) for {source_path}",
                            stale_point_ids.len()
                        ));
                    }
                }
                Err(error) => {
                    let error = format!("could not prune stale Qdrant records: {error}");
                    recorder.source_failed(&error);
                    let error = format!("{source_path}: {error}");
                    if let Some(context) = context {
                        let _ = context.warn(error.clone());
                    }
                    tally.fail(error);
                    return;
                }
            }
        }
        let point_ids = outcome.point_ids.iter().cloned().collect::<Vec<_>>();
        recorder.source_completed(&point_ids);
    }

    async fn delete_generated_records(&self, point_ids: &[String]) -> Result<usize, String> {
        let mut deleted = 0;
        let mut errors = Vec::new();
        for point_id in point_ids {
            let response =
                delete_indexed_media(&self.settings, self.store.as_ref(), point_id).await;
            deleted += response.deleted_points;
            errors.extend(response.errors);
        }
        if errors.is_empty() {
            Ok(deleted)
        } else {
            Err(errors.join("; "))
        }
    }
}

/// The counts and errors of one run, reported to the ledger, the job and the caller alike.
#[derive(Default)]
struct RunTally {
    indexed: usize,
    already_indexed: usize,
    skipped: usize,
    failed: usize,
    pruned: usize,
    errors: Vec<String>,
}

impl RunTally {
    fn fail(&mut self, error: String) {
        self.failed += 1;
        self.errors.push(error);
    }

    fn record(&self, recorder: &mut IndexRunRecorder) {
        recorder.update_totals(self.indexed, self.skipped, self.failed, self.pruned);
    }

    fn report(&self, context: &JobContext) {
        let _ = context.metadata("indexed", self.indexed.to_string());
        let _ = context.metadata("failed", self.failed.to_string());
        let _ = context.metadata("already_indexed", self.already_indexed.to_string());
        let _ = context.metadata("skipped", self.skipped.to_string());
        let _ = context.metadata("pruned", self.pruned.to_string());
    }

    /// Closes the run as cancelled. The cancellation error stays visible behind a full error list.
    fn cancel(
        &mut self,
        error: String,
        message: &str,
        recorder: &mut IndexRunRecorder,
        context: Option<&JobContext>,
    ) {
        self.record(recorder);
        recorder.finish(IndexLedgerRunStatus::Cancelled);
        if let Some(context) = context {
            self.report(context);
            let _ = context.warn(message);
        }
        self.errors.truncate(MAX_REPORTED_ERRORS);
        self.errors.push(error);
    }

    fn into_response(self, settings: &Settings, sources: Vec<String>) -> IndexResponse {
        IndexResponse {
            indexed: self.indexed,
            already_indexed: self.already_indexed,
            skipped: self.skipped,
            failed: self.failed,
            pruned: self.pruned,
            collection: settings.qdrant_collection.clone(),
            source_dir: settings.source_image_dir.to_string_lossy().to_string(),
            sources,
            errors: self.errors,
        }
    }
}

fn report_progress(
    context: Option<&JobContext>,
    completed: u64,
    total: u64,
    message: impl Into<String>,
) {
    if let Some(context) = context {
        if let Ok(progress) = index_progress(completed, total, message) {
            let _ = context.progress(progress);
        }
    }
}

fn index_progress(
    completed: u64,
    total: u64,
    message: impl Into<String>,
) -> jobs_core::Result<JobProgress> {
    let total = (total > 0).then_some(total);
    let progress = JobProgress::new(completed, total)?
        .unit("files")?
        .message(message);
    progress.validate()?;
    Ok(progress)
}
