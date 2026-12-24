//! The evaluation result, its metrics and the files written from it.

use std::fs;
use std::path::Path;

use image_similarity_service::domain::models::IndexResponse;
use image_similarity_service::workers::media::models::ModelRuntimeStatus;
use serde::Serialize;

use super::manifest::Manifest;

#[derive(Serialize)]
pub(super) struct QualityReport {
    pub(super) corpus: String,
    pub(super) description: String,
    pub(super) collection: String,
    pub(super) index_response: Option<IndexResponse>,
    pub(super) searches: Vec<SearchEvaluation>,
    pub(super) tool_statuses: Vec<ToolStatus>,
    pub(super) model_statuses: Vec<ModelRuntimeStatus>,
    pub(super) regression_metrics: QualityRegressionMetrics,
}

#[derive(Serialize)]
pub(super) struct ToolStatus {
    pub(super) name: String,
    pub(super) available: bool,
    pub(super) detail: Option<String>,
}

#[derive(Serialize)]
pub(super) struct SearchEvaluation {
    pub(super) id: String,
    pub(super) capability: String,
    pub(super) query_asset: String,
    pub(super) expected_top_match: String,
    pub(super) top_match: Option<String>,
    pub(super) top_k: Vec<SearchHit>,
    pub(super) expected_non_match_violations: Vec<String>,
    pub(super) ocr_terms: Vec<TextTermEvaluation>,
    pub(super) transcript_terms: Vec<TextTermEvaluation>,
    pub(super) passed: bool,
    pub(super) error: Option<String>,
}

#[derive(Clone, Serialize)]
pub(super) struct SearchHit {
    pub(super) asset_id: Option<String>,
    pub(super) media_id: String,
    pub(super) filename: String,
    pub(super) media_kind: String,
    pub(super) vector_score: f32,
    pub(super) relevance_score: Option<f32>,
    pub(super) hash_distance: Option<u32>,
    pub(super) near_duplicate: bool,
}

#[derive(Serialize)]
pub(super) struct TextTermEvaluation {
    pub(super) term: String,
    pub(super) matched_expected_asset: bool,
    pub(super) top_k: Vec<SearchHit>,
}

#[derive(Serialize)]
pub(super) struct QualityRegressionMetrics {
    pub(super) search_cases: usize,
    pub(super) passed_search_cases: usize,
    pub(super) failed_search_cases: usize,
    pub(super) expected_top_k_assertions: usize,
    pub(super) expected_non_match_assertions: usize,
    pub(super) expected_non_match_violations: u32,
    pub(super) text_term_assertions: usize,
    pub(super) text_term_failures: usize,
    pub(super) degraded_mode_count: u32,
    pub(super) inactive_model_roles: Vec<String>,
}

pub(super) fn write_report(repo_root: &Path, report: &QualityReport) -> Result<(), String> {
    let output_dir = repo_root.join("benchmarks/results");
    fs::create_dir_all(&output_dir)
        .map_err(|error| format!("failed to create {}: {error}", output_dir.display()))?;
    let json = serde_json::to_vec_pretty(report).map_err(|error| error.to_string())?;
    fs::write(output_dir.join("quality-corpus-report.json"), json)
        .map_err(|error| error.to_string())?;
    let mut markdown = String::new();
    markdown.push_str("# Quality Corpus Report\n\n");
    markdown.push_str(&format!("Corpus: `{}`\n\n", report.corpus));
    markdown.push_str(&format!("Collection: `{}`\n\n", report.collection));
    markdown.push_str("## Searches\n\n");
    for search in &report.searches {
        markdown.push_str(&format!(
            "- `{}`: {}; expected `{}`, got {:?}; passed `{}`\n",
            search.id,
            search.capability,
            search.expected_top_match,
            search.top_match,
            search.passed
        ));
        if !search.expected_non_match_violations.is_empty() {
            markdown.push_str(&format!(
                "  - Non-match violations: {:?}\n",
                search.expected_non_match_violations
            ));
        }
        for term in search.ocr_terms.iter().chain(&search.transcript_terms) {
            markdown.push_str(&format!(
                "  - Text `{}` matched expected asset: `{}`\n",
                term.term, term.matched_expected_asset
            ));
        }
        if let Some(error) = &search.error {
            markdown.push_str(&format!("  - Error: {error}\n"));
        }
    }
    markdown.push_str("\n## Regression Metrics\n\n");
    markdown.push_str(&format!(
        "- Search cases: {}\n",
        report.regression_metrics.search_cases
    ));
    markdown.push_str(&format!(
        "- Passed search cases: {}\n",
        report.regression_metrics.passed_search_cases
    ));
    markdown.push_str(&format!(
        "- Failed search cases: {}\n",
        report.regression_metrics.failed_search_cases
    ));
    markdown.push_str(&format!(
        "- Expected non-match violations: {}\n",
        report.regression_metrics.expected_non_match_violations
    ));
    markdown.push_str(&format!(
        "- Text term failures: {}\n",
        report.regression_metrics.text_term_failures
    ));
    markdown.push_str(&format!(
        "- Degraded mode count: {}\n",
        report.regression_metrics.degraded_mode_count
    ));
    markdown.push_str(&format!(
        "- Inactive model roles: {:?}\n",
        report.regression_metrics.inactive_model_roles
    ));
    fs::write(output_dir.join("quality-corpus-report.md"), markdown)
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub(super) fn finalize_report_metrics(mut report: QualityReport) -> QualityReport {
    report.regression_metrics = regression_metrics(
        &Manifest {
            version: 1,
            name: report.corpus.clone(),
            description: report.description.clone(),
            default_output_dir: String::new(),
            assets: Vec::new(),
            searches: Vec::new(),
        },
        &report.model_statuses,
        &report.tool_statuses,
        &report.searches,
    );
    report
}

pub(super) fn regression_metrics(
    manifest: &Manifest,
    statuses: &[ModelRuntimeStatus],
    _tool_statuses: &[ToolStatus],
    evaluations: &[SearchEvaluation],
) -> QualityRegressionMetrics {
    let inactive_model_roles = statuses
        .iter()
        .filter(|status| !status.active)
        .map(|status| status.role.clone())
        .collect::<Vec<_>>();
    let search_cases = if evaluations.is_empty() {
        manifest.searches.len()
    } else {
        evaluations.len()
    };
    let passed_search_cases = evaluations
        .iter()
        .filter(|evaluation| evaluation.passed)
        .count();
    let text_term_assertions = evaluations
        .iter()
        .map(|evaluation| evaluation.ocr_terms.len() + evaluation.transcript_terms.len())
        .sum();
    let text_term_failures = evaluations
        .iter()
        .flat_map(|evaluation| {
            evaluation
                .ocr_terms
                .iter()
                .chain(&evaluation.transcript_terms)
        })
        .filter(|term| !term.matched_expected_asset)
        .count();
    QualityRegressionMetrics {
        search_cases,
        passed_search_cases,
        failed_search_cases: evaluations.len().saturating_sub(passed_search_cases),
        expected_top_k_assertions: evaluations
            .iter()
            .map(|evaluation| evaluation.top_k.len())
            .sum(),
        expected_non_match_assertions: evaluations
            .iter()
            .map(|evaluation| evaluation.expected_non_match_violations.len())
            .sum(),
        expected_non_match_violations: evaluations
            .iter()
            .map(|evaluation| evaluation.expected_non_match_violations.len() as u32)
            .sum(),
        text_term_assertions,
        text_term_failures,
        degraded_mode_count: inactive_model_roles.len() as u32,
        inactive_model_roles,
    }
}
