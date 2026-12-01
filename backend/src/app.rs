use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use tracing_subscriber::EnvFilter;

use crate::api::AppState;
use crate::config::Settings;

mod lifecycle;
mod router;

pub use router::{build_app_router, upload_body_limit_bytes};

pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let settings =
        Settings::from_env().map_err(|error| format!("invalid configuration: {error}"))?;
    std::fs::create_dir_all(&settings.thumbnail_dir)?;
    std::fs::create_dir_all(&settings.upload_dir)?;

    let static_dir = static_dir();
    ensure_frontend_built(&settings, &static_dir)?;
    let app_state = Arc::new(AppState::new(settings.clone()));
    lifecycle::initialize_startup_index_job(app_state.clone(), &settings);
    lifecycle::initialize_background_services(app_state.clone());
    // Hash recorded model bundles once in the background so the first
    // `GET /api/models` after a restart is served from the checksum cache.
    let checksum_settings = app_state.indexing_settings();
    tokio::task::spawn_blocking(move || {
        crate::workers::media::models::warm_model_checksum_cache(&checksum_settings)
    });

    let app = router::build_app_router(static_dir.clone(), app_state.clone(), &settings);
    let addr: SocketAddr = settings.bind_addr.parse()?;
    tracing::info!(%addr, "starting image similarity service");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(lifecycle::shutdown_signal(app_state))
        .await?;
    Ok(())
}

/// The frontend bundle is build output and is not committed, so serving it
/// requires `bun run build` (or a FRONTEND_DIST_DIR pointing at a built
/// bundle). Refuse to start instead of serving a missing UI.
fn ensure_frontend_built(
    settings: &Settings,
    static_dir: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    if !settings.frontend_serving_enabled || static_dir.join("index.html").is_file() {
        return Ok(());
    }
    Err(format!(
        "frontend serving is enabled but {} has no index.html. Build the frontend with `bun run build`, point FRONTEND_DIST_DIR at a built bundle, or set FRONTEND_SERVING_ENABLED=false for an API-only run.",
        static_dir.display()
    )
    .into())
}

fn static_dir() -> PathBuf {
    std::env::var("FRONTEND_DIST_DIR")
        .or_else(|_| std::env::var("STATIC_DIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("frontend/dist"))
}
