//! Quality corpus tool: checks the manifest, downloads the corpus and its models, and
//! evaluates search quality against a running Qdrant.

use std::env;
use std::io::Write;
#[cfg(unix)]
use std::os::raw::c_int;
use std::path::{Path, PathBuf};

use image_similarity_service::config::Settings;
use image_similarity_service::workers::media::models::{
    download_role_bundle, record_model_provenance, ModelRole,
};

mod evaluate;
mod manifest;
mod materialize;
mod overlay;
mod report;

use evaluate::evaluate_corpus;
use manifest::{load_manifest, require_field, validate_manifest, Manifest};
use materialize::{ensure_materialized, materialize_corpus};
use report::write_report;

#[derive(Clone, Debug, Default, PartialEq)]
struct CliOptions {
    output: Option<PathBuf>,
    keep_artifacts: bool,
    collection: Option<String>,
    skip_download_check: bool,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    let command = if args.first().is_some_and(|arg| !arg.starts_with("--")) {
        args.remove(0)
    } else {
        "check".to_string()
    };
    let options = parse_options(&args)?;
    let repo_root = repo_root()?;
    let manifest_path = repo_root.join("tests/fixtures/quality-corpus/manifest.json");
    let manifest = load_manifest(&manifest_path)?;
    validate_manifest(&manifest)?;

    match command.as_str() {
        "check" => {
            println!(
                "quality corpus `{}` is valid: {} assets, {} searches",
                manifest.name,
                manifest.assets.len(),
                manifest.searches.len()
            );
        }
        "download" => {
            let output_dir = output_dir(&repo_root, &manifest, &options);
            materialize_corpus(&manifest, &output_dir)?;
            println!(
                "quality corpus `{}` ready at {}",
                manifest.name,
                output_dir.display()
            );
        }
        "download-models" => {
            download_required_model_bundles()?;
        }
        "evaluate" => {
            let output_dir = output_dir(&repo_root, &manifest, &options);
            if !options.skip_download_check {
                ensure_materialized(&manifest, &output_dir)?;
            }
            let report = evaluate_corpus(&repo_root, &manifest, &output_dir, &options)?;
            let failed = report.regression_metrics.failed_search_cases;
            write_report(&repo_root, &report)?;
            if failed > 0 {
                eprintln!(
                    "quality corpus `{}` failed {failed} search case(s); report written to benchmarks/results/quality-corpus-report.md",
                    manifest.name
                );
                exit_evaluate_process(1);
            }
            println!(
                "quality corpus `{}` evaluation passed; report written",
                manifest.name
            );
            exit_evaluate_process(0);
        }
        "help" | "--help" | "-h" => print_help(),
        other => {
            return Err(format!(
                "unknown command `{other}`\n\nRun `cargo run --manifest-path backend/Cargo.toml --bin quality_corpus -- help` for usage."
            ));
        }
    }
    Ok(())
}

fn exit_evaluate_process(code: i32) -> ! {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    exit_without_atexit(code)
}

#[cfg(unix)]
fn exit_without_atexit(code: i32) -> ! {
    extern "C" {
        fn _exit(status: c_int) -> !;
    }
    unsafe { _exit(code as c_int) }
}

#[cfg(not(unix))]
fn exit_without_atexit(code: i32) -> ! {
    std::process::exit(code)
}

fn parse_options(args: &[String]) -> Result<CliOptions, String> {
    let mut options = CliOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--output" => {
                let Some(value) = args.get(index + 1) else {
                    return Err("--output requires a path".to_string());
                };
                options.output = Some(PathBuf::from(value));
                index += 2;
            }
            "--keep-artifacts" => {
                options.keep_artifacts = true;
                index += 1;
            }
            "--collection" => {
                let Some(value) = args.get(index + 1) else {
                    return Err("--collection requires a collection name".to_string());
                };
                require_field("collection", value)?;
                options.collection = Some(value.clone());
                index += 2;
            }
            "--skip-download-check" => {
                options.skip_download_check = true;
                index += 1;
            }
            unknown => return Err(format!("unknown option `{unknown}`")),
        }
    }
    Ok(options)
}

fn repo_root() -> Result<PathBuf, String> {
    if let Ok(value) = env::var("QUALITY_REPO_ROOT") {
        let path = PathBuf::from(value);
        if path.as_os_str().is_empty() {
            return Err("QUALITY_REPO_ROOT must not be empty".to_string());
        }
        return Ok(path);
    }

    let backend_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    backend_dir
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("could not resolve repo root from {}", backend_dir.display()))
}

fn output_dir(repo_root: &Path, manifest: &Manifest, options: &CliOptions) -> PathBuf {
    let output = options
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from(&manifest.default_output_dir));
    if output.is_absolute() {
        output
    } else {
        repo_root.join(output)
    }
}

fn download_required_model_bundles() -> Result<(), String> {
    let settings = Settings::from_env()?;
    for role in [
        ModelRole::VisualEmbedding,
        ModelRole::FaceDetection,
        ModelRole::FaceEmbedding,
        ModelRole::AudioTranscription,
    ] {
        println!("downloading {} model bundle", role.label());
        let bundle = download_role_bundle(role, &settings)?;
        if let Err(error) = record_model_provenance(role, &settings) {
            eprintln!(
                "warning: could not record {} model provenance: {error}",
                role.label()
            );
        }
        println!(
            "{} model bundle ready at {}",
            role.label(),
            bundle.root.display()
        );
    }
    Ok(())
}

fn print_help() {
    println!(
        "Usage: cargo run --manifest-path backend/Cargo.toml --bin quality_corpus -- <check|download|download-models|evaluate> [--output PATH] [--keep-artifacts] [--collection NAME] [--skip-download-check]"
    );
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{load_manifest, parse_options, validate_manifest, CliOptions};

    #[test]
    fn parses_quality_corpus_options() {
        let args = vec![
            "--output".to_string(),
            "tmp/quality".to_string(),
            "--keep-artifacts".to_string(),
            "--collection".to_string(),
            "quality-test".to_string(),
            "--skip-download-check".to_string(),
        ];

        let options = parse_options(&args).unwrap();

        assert_eq!(
            options,
            CliOptions {
                output: Some(PathBuf::from("tmp/quality")),
                keep_artifacts: true,
                collection: Some("quality-test".to_string()),
                skip_download_check: true,
            }
        );
    }

    #[test]
    fn validates_checked_in_manifest() {
        let repo_root = super::repo_root().unwrap();
        let manifest =
            load_manifest(&repo_root.join("tests/fixtures/quality-corpus/manifest.json")).unwrap();

        validate_manifest(&manifest).unwrap();
    }
}
