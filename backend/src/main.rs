mod audit;
mod auth;
mod config;
mod content_kind;
mod crypto;
mod db;
mod importer;
mod models;
mod region_detect;
mod retroachievements;
mod routes;
mod scanner;
mod scrape_manager;
mod scraper;
mod security;
mod systems;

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

    let cfg = AppConfig::from_env();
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

    let state = Arc::new(AppState {
        config: cfg,
        db: pool,
        http,
    });

    // Resume any import jobs that were in flight during a previous shutdown/deploy
    importer::recover_interrupted_jobs(state.clone());

    let api = Router::new()
        // Auth, Users & Admin Dashboard
        .route("/auth/status", get(auth::auth_status))
        .route("/auth/setup", post(auth::setup_admin))
        .route("/auth/login", post(auth::login))
        .route("/auth/login/totp", post(security::login_totp))
        .route("/auth/passkey/login/start", post(security::passkey_login_start))
        .route("/auth/passkey/login/finish", post(security::passkey_login_finish))
        .route("/auth/logout", post(auth::logout))
        // User Profile, TOTP & Passkeys
        .route("/profile", get(security::get_profile).put(security::update_profile))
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
        // Scraping Control Center
        .route("/scraper/overview", get(scrape_manager::get_scrape_overview))
        .route("/scraper/status", get(scrape_manager::get_scrape_status))
        .route("/scraper/start", post(scrape_manager::start_batch_scrape))
        .route("/scraper/pause", post(scrape_manager::toggle_pause_scrape))
        .route("/scraper/cancel", post(scrape_manager::cancel_batch_scrape))
        .route("/scraper/retry-errors", post(scrape_manager::retry_errors_scrape))
        .route("/scraper/dismiss", post(scrape_manager::dismiss_batch_scrape));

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
    axum::serve(listener, app).await?;

    Ok(())
}
