mod audit;
mod auth;
mod bios;
mod compressor;
mod config;
mod content_kind;
mod crypto;
mod db;
mod importer;
mod models;
mod oidc;
mod region_detect;
mod retroachievements;
mod routes;
mod scanner;
mod scrape_manager;
mod scraper;
mod security;
mod storage;
mod systems;
mod updater;

use axum::{
    extract::DefaultBodyLimit,
    routing::{delete, get, post, put},
    Router,
};
use std::net::SocketAddr;
use std::sync::Arc;
use tower_http::{
    cors::CorsLayer,
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};
use tracing::info;

use config::AppConfig;
use db::DbPool;

pub struct AppState {
    pub config: AppConfig,
    pub db: DbPool,
    pub http: reqwest::Client,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "romvault=info,tower_http=info".into()),
        )
        .init();

    // Dedicated self-update helper mode (executed inside a short-lived Docker helper container)
    if std::env::args().any(|a| a == "--self-update-helper") {
        if let Err(e) = updater::run_self_update_helper().await {
            tracing::error!("Self-update helper failed: {}", e);
            std::process::exit(1);
        }
        return Ok(());
    }

    let cfg = AppConfig::from_env();
    updater::init_updater_on_startup(&cfg.data_dir).await;
    let default_roms = cfg.default_roms_dir.to_string_lossy().to_string();
    let pool = db::init_pool(&cfg.db_path(), &default_roms)?;

    let http = reqwest::Client::builder()
        .user_agent("RomVault/0.1 (ES-DE Web Library)")
        .build()?;

    let media_dir = cfg.media_dir();
    let static_dir = cfg.static_dir.clone();
    let port = cfg.port;

    // Auto-consolidate any previously split pending:// Update/DLC shells on startup
    if let Ok(conn) = pool.get() {
        let merged = content_kind::consolidate_all_pending_shells(&conn, Some(&media_dir));
        if merged > 0 {
            info!("Consolidated {} orphaned pending:// shell(s) on startup", merged);
        }
    }

    // Recover any interrupted compression journal, atomic backups, and purge stale .romvault_tmp folders
    {
        let roms_dir = db::get_settings(&pool, &cfg.jwt_secret)
            .map(|s| std::path::PathBuf::from(s.roms_dir))
            .unwrap_or_else(|_| cfg.default_roms_dir.clone());
        let _ = compressor::recover_interrupted_compression_on_startup(&pool, &roms_dir);
    }

    let state = Arc::new(AppState {
        config: cfg,
        db: pool,
        http,
    });

    // Resume any import jobs that were in flight during a previous shutdown/deploy
    importer::recover_interrupted_jobs(state.clone());

    // Non-blocking startup backfill of canonical content fingerprints (games & updates/DLCs) for instant duplicate detection
    {
        let pool_bg = state.db.clone();
        tokio::task::spawn_blocking(move || {
            let count = scanner::backfill_missing_fingerprints(&pool_bg);
            if count > 0 {
                info!(
                    "Indexed canonical content fingerprints for {} existing library file(s)",
                    count
                );
            }
        });
    }

    // Periodic background staging janitor (every 10 minutes, purges uploads idle > 15 min & stale orphans)
    {
        let janitor_state = state.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(600));
            interval.tick().await; // skip immediate first tick (startup sweep already ran)
            loop {
                interval.tick().await;
                let st = janitor_state.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let report = importer::cleanup_stale_staging_auto(
                        &st,
                        importer::DEFAULT_MAX_UPLOAD_IDLE_SECS,
                    );
                    if report.freed_bytes > 0
                        || report.cleaned_jobs > 0
                        || report.removed_orphan_dirs > 0
                    {
                        info!(
                            "Staging janitor cleaned {} stale job(s), {} orphan dir(s), freed {} bytes",
                            report.cleaned_jobs, report.removed_orphan_dirs, report.freed_bytes
                        );
                    }
                })
                .await;
            }
        });
    }

    // Periodic Forgejo Docker image update checker (first check after 10s, then every UPDATE_CHECK_INTERVAL_SECS)
    {
        let updater_state = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            let interval_secs = updater::check_interval_secs();
            loop {
                let res = updater::check_for_updates(updater_state.clone()).await;
                if res.update_available {
                    info!(
                        "Docker update available for {} (remote digest: {:?})",
                        res.image, res.remote_digest
                    );
                }
                tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
            }
        });
    }

    let api = Router::new()
        // Auth, Users & Admin Dashboard
        .route("/auth/status", get(auth::auth_status))
        .route("/auth/setup", post(auth::setup_admin))
        .route("/auth/login", post(auth::login))
        .route("/auth/login/totp", post(security::login_totp))
        .route("/auth/passkey/login/start", post(security::passkey_login_start))
        .route("/auth/passkey/login/finish", post(security::passkey_login_finish))
        .route("/auth/oidc/login", get(oidc::oidc_login_start))
        .route("/auth/oidc/callback", get(oidc::oidc_callback))
        .route("/auth/logout", post(auth::logout))
        // User Profile, TOTP & Passkeys
        .route("/profile", get(security::get_profile).put(security::update_profile))
        .route("/profile/media-library", get(security::get_profile_media_library))
        .route("/profile/media-search", get(security::search_profile_media))
        .route(
            "/profile/avatar",
            post(security::upload_profile_avatar)
                .delete(security::delete_profile_avatar)
                .layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route("/profile/avatar/url", put(security::set_profile_avatar_from_url))
        .route(
            "/profile/banner",
            post(security::upload_profile_banner)
                .delete(security::delete_profile_banner)
                .layer(DefaultBodyLimit::max(12 * 1024 * 1024)),
        )
        .route("/profile/banner/url", put(security::set_profile_banner_from_url))
        .route("/profile/ra-refresh", post(security::refresh_profile_ra))
        .route("/profile/password", put(security::change_own_password))
        .route("/profile/totp/setup", post(security::totp_setup))
        .route("/profile/totp/verify", post(security::totp_verify))
        .route("/profile/totp/disable", post(security::totp_disable))
        .route("/profile/passkeys", get(security::list_passkeys))
        .route("/profile/passkeys/{id}", delete(security::delete_passkey))
        .route(
            "/profile/passkeys/register/start",
            post(security::passkey_register_start),
        )
        .route(
            "/profile/passkeys/register/finish",
            post(security::passkey_register_finish),
        )
        .route("/profile/oidc/link/start", post(oidc::oidc_link_start))
        .route("/profile/oidc/link", delete(oidc::oidc_unlink))
        .route("/users", get(auth::list_users).post(auth::create_user))
        .route("/users/{id}/password", put(auth::update_password))
        .route("/users/{id}", delete(auth::delete_user))
        .route("/admin/overview", get(auth::admin_overview))
        .route("/admin/audit", get(auth::list_audit_logs))
        .route("/admin/users/{id}/permissions", put(auth::update_user_permissions))
        .route("/admin/users/{id}/block", put(auth::block_user))
        // Dashboard & Library
        .route("/stats", get(routes::get_dashboard_stats))
        .route("/consoles", get(routes::list_consoles))
        .route("/games", get(routes::list_games))
        .route(
            "/games/{id}",
            get(routes::get_game_detail)
                .put(routes::update_game)
                .delete(routes::delete_game),
        )
        .route("/games/{id}/download", get(routes::download_game))
        .route("/games/{id}/scrape", post(routes::scrape_game))
        .route("/games/{id}/check-ra", post(routes::check_game_ra))
        .route(
            "/games/{id}/media-candidates",
            get(routes::get_game_media_candidates),
        )
        .route(
            "/games/{id}/media/{kind}",
            post(routes::upload_game_media)
                .delete(routes::delete_game_media)
                .layer(DefaultBodyLimit::max(25 * 1024 * 1024)),
        )
        .route(
            "/games/{id}/media/{kind}/url",
            put(routes::set_game_media_from_url),
        )
        .route(
            "/games/{id}/convert-to-extra",
            post(routes::convert_game_to_extra),
        )
        .route("/extras/{id}/download", get(routes::download_extra))
        .route("/extras/{id}/reassign", put(routes::reassign_extra))
        .route("/extras/{id}", delete(routes::delete_extra))
        // Importer (chunked streaming upload for arbitrarily large Switch/PS3/ISO files + legacy multipart)
        .route("/import/chunk/init", post(importer::init_chunk_upload))
        .route(
            "/import/chunk/{id}",
            put(importer::append_chunk).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route("/import/chunk/{id}/complete", post(importer::complete_chunk_upload))
        .route(
            "/import/upload",
            post(importer::upload_roms).layer(DefaultBodyLimit::disable()),
        )
        .route("/import/jobs", get(importer::list_import_jobs))
        .route("/import/jobs/clear", post(importer::clear_finished_jobs))
        .route("/import/commit", post(importer::commit_ready_jobs))
        .route("/import/jobs/{id}/resolve", post(importer::resolve_import_job))
        .route("/import/jobs/{id}", delete(importer::delete_import_job))
        .route("/import/staging/status", get(importer::get_staging_status))
        .route("/import/staging/cleanup", post(importer::cleanup_staging_handler))
        // Config & ES-DE Scanner
        .route(
            "/settings",
            get(routes::get_settings_handler).put(routes::update_settings_handler),
        )
        .route("/config/fs-status", get(routes::get_fs_status))
        .route("/config/init-esde", post(routes::init_esde_handler))
        .route("/config/scan", post(routes::scan_library_handler))
        .route("/config/batch-scrape", post(routes::batch_scrape_handler))
        .route("/config/test-screenscraper", post(routes::test_screenscraper_handler))
        .route("/config/test-igdb", post(routes::test_igdb_handler))
        .route("/config/test-oidc", post(oidc::test_oidc_handler))
        // Scraping Control Center
        .route("/scraper/overview", get(scrape_manager::get_scrape_overview))
        .route("/scraper/status", get(scrape_manager::get_scrape_status))
        .route("/scraper/start", post(scrape_manager::start_batch_scrape))
        .route("/scraper/pause", post(scrape_manager::toggle_pause_scrape))
        .route("/scraper/cancel", post(scrape_manager::cancel_batch_scrape))
        .route("/scraper/retry-errors", post(scrape_manager::retry_errors_scrape))
        .route("/scraper/dismiss", post(scrape_manager::dismiss_batch_scrape))
        // Storage Overview & Intelligent Compression Engine
        .route("/storage/overview", get(storage::get_storage_overview))
        .route("/storage/tools", get(storage::get_storage_tools))
        .route("/storage/candidates", get(compressor::get_candidates))
        .route("/storage/analyze", post(compressor::analyze_storage))
        .route("/compression/status", get(compressor::get_compression_status))
        .route("/compression/start", post(compressor::start_compression_batch))
        .route("/compression/pause", post(compressor::toggle_pause_compression))
        .route("/compression/cancel", post(compressor::cancel_compression_batch))
        .route("/compression/retry-errors", post(compressor::retry_compression_errors))
        .route("/compression/dismiss", post(compressor::dismiss_compression_batch))
        .route(
            "/compression/resume-interrupted",
            post(compressor::resume_interrupted_compression),
        )
        .route(
            "/compression/dismiss-recovery",
            post(compressor::dismiss_compression_recovery),
        )
        // BIOS, Firmwares & Encryption Keys
        .route("/bios/overview", get(bios::get_bios_overview))
        .route(
            "/bios/upload",
            post(bios::upload_bios).layer(DefaultBodyLimit::max(2 * 1024 * 1024 * 1024)),
        )
        .route("/bios/files/{id}/download", get(bios::download_bios_file))
        .route("/bios/files/{id}", delete(bios::delete_bios_file))
        .route("/bios/scan", post(bios::scan_bios_dir))
        // System Docker Updater (Admin only)
        .route("/system/update/status", get(updater::get_update_status))
        .route("/system/update/check", post(updater::check_update_handler))
        .route("/system/update/apply", post(updater::apply_update_handler));

    let index_html = static_dir.join("index.html");
    let spa_service = ServeDir::new(&static_dir).not_found_service(ServeFile::new(index_html));

    let app = Router::new()
        .nest("/api", api)
        .nest_service("/media", ServeDir::new(media_dir))
        .fallback_service(spa_service)
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    info!("RomVault listening on http://{}", addr);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => {
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {
            info!("Received SIGINT — cancelling active compression subprocesses for graceful shutdown");
        }
        _ = terminate => {
            info!("Received SIGTERM — cancelling active compression subprocesses for graceful shutdown");
        }
    }

    compressor::request_graceful_cancel();
}
