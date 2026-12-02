use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;
use tracing::{info, warn};

use crate::audit::log_event;
use crate::auth::AuthUser;
use crate::db::get_settings;
use crate::scraper::{
    has_igdb_creds, has_screenscraper_creds, has_screenscraper_dev_creds,
    scrape_game_with_options, ss_cooldown_remaining_secs, ScrapeOptions,
};
use crate::systems::{find_system, ESDE_SYSTEMS};
use crate::AppState;

#[derive(Debug, Clone, Serialize)]
pub struct ScrapeCurrentGame {
    pub id: i64,
    pub title: String,
    pub system_id: String,
    pub filename: String,
    pub box_art_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScrapeItemLog {
    pub game_id: i64,
    pub title: String,
    pub system_id: String,
    pub status: String, // "ok" | "not_found" | "error"
    pub source: String,
    pub message: String,
    pub box_art_url: Option<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScrapeSourcesStatus {
    pub screenscraper_ready: bool,
    pub igdb_ready: bool,
    pub free_ready: bool,
    pub ss_cooldown_secs: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScrapeBatchState {
    pub run_id: Option<String>,
    pub status: String, // "idle" | "running" | "paused" | "completed" | "cancelled"
    pub mode: String,   // "missing_only" | "overwrite_metadata" | "overwrite_all"
    pub system_filter: Option<String>,
    pub total: usize,
    pub processed: usize,
    pub succeeded: usize,
    pub not_found: usize,
    pub failed: usize,
    pub current_game: Option<ScrapeCurrentGame>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub eta_seconds: Option<u64>,
    pub recent_items: Vec<ScrapeItemLog>,
    pub errors: Vec<ScrapeItemLog>,
    pub ss_cooldown_secs: i64,
}

impl Default for ScrapeBatchState {
    fn default() -> Self {
        Self {
            run_id: None,
            status: "idle".to_string(),
            mode: "missing_only".to_string(),
            system_filter: None,
            total: 0,
            processed: 0,
            succeeded: 0,
            not_found: 0,
            failed: 0,
            current_game: None,
            started_at: None,
            finished_at: None,
            eta_seconds: None,
            recent_items: Vec::new(),
            errors: Vec::new(),
            ss_cooldown_secs: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ScrapeConsoleCoverage {
    pub system_id: String,
    pub name: String,
    pub short_name: String,
    pub accent_color: String,
    pub total_games: i64,
    pub scraped_games: i64,
    pub missing_box: i64,
    pub missing_description: i64,
    pub missing_fanart: i64,
    pub incomplete_games: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScrapeOverviewResponse {
    pub total_games: i64,
    pub scraped_games: i64,
    pub with_box_art: i64,
    pub with_description: i64,
    pub with_fanart: i64,
    pub with_screenshot: i64,
    pub incomplete_games: i64,
    pub sources: ScrapeSourcesStatus,
    pub consoles: Vec<ScrapeConsoleCoverage>,
    pub batch: ScrapeBatchState,
}

static BATCH_STATE: OnceLock<Mutex<ScrapeBatchState>> = OnceLock::new();
static CANCEL_FLAG: AtomicBool = AtomicBool::new(false);
static PAUSE_FLAG: AtomicBool = AtomicBool::new(false);

fn batch_state() -> &'static Mutex<ScrapeBatchState> {
    BATCH_STATE.get_or_init(|| Mutex::new(ScrapeBatchState::default()))
}

fn require_scrape_permission(user: &AuthUser) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if user.role == "admin" || user.can_edit_metadata {
        Ok(())
    } else {
        Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "Permission requise pour gérer le scraping."
            })),
        ))
    }
}

pub async fn get_scrape_status(
    _auth: AuthUser,
) -> impl IntoResponse {
    let mut guard = batch_state().lock().await;
    guard.ss_cooldown_secs = ss_cooldown_remaining_secs();
    Json(guard.clone())
}

pub async fn get_scrape_overview(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let settings = get_settings(&state.db, &state.config.jwt_secret).ok();
    let ss_ready = settings
        .as_ref()
        .map(|s| has_screenscraper_creds(s) && has_screenscraper_dev_creds(s))
        .unwrap_or(false);
    let igdb_ready = settings.as_ref().map(has_igdb_creds).unwrap_or(false);
    let cooldown = ss_cooldown_remaining_secs();

    let (
        total_games,
        scraped_games,
        with_box_art,
        with_description,
        with_fanart,
        with_screenshot,
        incomplete_games,
        per_console,
    ) = {
        let conn = match state.db.get() {
            Ok(c) => c,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response()
            }
        };

        let totals: (i64, i64, i64, i64, i64, i64, i64) = conn
            .query_row(
                "SELECT
                    COUNT(*),
                    COALESCE(SUM(CASE WHEN scraped = 1 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN box_art_url IS NOT NULL AND box_art_url != '' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN description IS NOT NULL AND description != '' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN fanart_url IS NOT NULL AND fanart_url != '' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN screenshot_url IS NOT NULL AND screenshot_url != '' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN scraped = 0
                        OR box_art_url IS NULL OR box_art_url = ''
                        OR description IS NULL OR description = ''
                        OR fanart_url IS NULL OR fanart_url = ''
                        THEN 1 ELSE 0 END), 0)
                 FROM games",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .unwrap_or((0, 0, 0, 0, 0, 0, 0));

        let mut map: HashMap<String, (i64, i64, i64, i64, i64, i64)> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT
                system_id,
                COUNT(*),
                COALESCE(SUM(CASE WHEN scraped = 1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN box_art_url IS NULL OR box_art_url = '' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN description IS NULL OR description = '' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN fanart_url IS NULL OR fanart_url = '' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN scraped = 0
                    OR box_art_url IS NULL OR box_art_url = ''
                    OR description IS NULL OR description = ''
                    OR fanart_url IS NULL OR fanart_url = ''
                    THEN 1 ELSE 0 END), 0)
             FROM games GROUP BY system_id",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, i64>(6)?,
                    ),
                ))
            }) {
                for row in rows.flatten() {
                    map.insert(row.0, row.1);
                }
            }
        }

        let mut consoles: Vec<ScrapeConsoleCoverage> = ESDE_SYSTEMS
            .iter()
            .filter_map(|sys| {
                let (tot, scr, m_box, m_desc, m_fan, inc) = map.get(sys.id).copied()?;
                if tot == 0 {
                    return None;
                }
                Some(ScrapeConsoleCoverage {
                    system_id: sys.id.to_string(),
                    name: sys.name.to_string(),
                    short_name: sys.short_name.to_string(),
                    accent_color: sys.accent_color.to_string(),
                    total_games: tot,
                    scraped_games: scr,
                    missing_box: m_box,
                    missing_description: m_desc,
                    missing_fanart: m_fan,
                    incomplete_games: inc,
                })
            })
            .collect();
        consoles.sort_by(|a, b| b.total_games.cmp(&a.total_games));

        (
            totals.0, totals.1, totals.2, totals.3, totals.4, totals.5, totals.6, consoles,
        )
    };

    let mut batch = batch_state().lock().await.clone();
    batch.ss_cooldown_secs = cooldown;

    Json(ScrapeOverviewResponse {
        total_games,
        scraped_games,
        with_box_art,
        with_description,
        with_fanart,
        with_screenshot,
        incomplete_games,
        sources: ScrapeSourcesStatus {
            screenscraper_ready: ss_ready,
            igdb_ready,
            free_ready: true,
            ss_cooldown_secs: cooldown,
        },
        consoles: per_console,
        batch,
    })
    .into_response()
}

#[derive(Deserialize)]
pub struct StartBatchScrapeRequest {
    /// "missing_only" | "overwrite_metadata" | "overwrite_all"
    #[serde(default = "default_mode")]
    pub mode: String,
    pub system_id: Option<String>,
    pub game_ids: Option<Vec<i64>>,
}

fn default_mode() -> String {
    "missing_only".to_string()
}

pub async fn start_batch_scrape(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<StartBatchScrapeRequest>,
) -> impl IntoResponse {
    if let Err(resp) = require_scrape_permission(&auth) {
        return resp.into_response();
    }

    let mode = match req.mode.as_str() {
        "missing_only" | "overwrite_metadata" | "overwrite_all" => req.mode.clone(),
        _ => "missing_only".to_string(),
    };

    // Reject if a run is already active or starting (atomic guard under mutex to prevent TOCTOU)
    let prev_status = {
        let mut guard = batch_state().lock().await;
        if guard.status == "running" || guard.status == "paused" || guard.status == "starting" {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Un scraping groupé est déjà en cours. Mettez-le en pause ou annulez-le d'abord."
                })),
            )
                .into_response();
        }
        let prev = guard.status.clone();
        guard.status = "starting".to_string();
        prev
    };

    let db_result: Result<Vec<(i64, String, String, String, Option<String>)>, (StatusCode, String)> =
        (|| {
            let conn = state
                .db
                .get()
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

            let mut sql =
                "SELECT id, title, system_id, filename, box_art_url FROM games WHERE 1=1"
                    .to_string();
            let mut bind_params: Vec<rusqlite::types::Value> = Vec::new();

            if let Some(ref ids) = req.game_ids {
                if ids.is_empty() {
                    return Ok(Vec::new());
                }
                let placeholders: Vec<String> = ids
                    .iter()
                    .map(|id| {
                        bind_params.push(rusqlite::types::Value::Integer(*id));
                        format!("?{}", bind_params.len())
                    })
                    .collect();
                sql.push_str(&format!(" AND id IN ({})", placeholders.join(",")));
            } else {
                if mode == "missing_only" {
                    sql.push_str(
                        " AND (scraped = 0 OR box_art_url IS NULL OR box_art_url = '' OR description IS NULL OR description = '' OR fanart_url IS NULL OR fanart_url = '')",
                    );
                }
                if let Some(ref sys) = req.system_id {
                    if !sys.is_empty() && sys != "all" {
                        if let Some(sys_def) = find_system(sys) {
                            bind_params.push(rusqlite::types::Value::Text(sys_def.id.to_string()));
                            sql.push_str(&format!(" AND system_id = ?{}", bind_params.len()));
                        }
                    }
                }
            }
            sql.push_str(" ORDER BY system_id ASC, title COLLATE NOCASE ASC");

            let mut stmt = conn
                .prepare(&sql)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            let param_refs: Vec<&dyn rusqlite::ToSql> = bind_params
                .iter()
                .map(|v| v as &dyn rusqlite::ToSql)
                .collect();
            let rows = stmt
                .query_map(param_refs.as_slice(), |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })
                .map(|iter| iter.filter_map(|x| x.ok()).collect())
                .unwrap_or_default();
            Ok(rows)
        })();

    let targets = match db_result {
        Ok(t) => t,
        Err((status, msg)) => {
            let mut guard = batch_state().lock().await;
            if guard.status == "starting" {
                guard.status = prev_status;
            }
            return (status, Json(serde_json::json!({ "error": msg }))).into_response();
        }
    };

    if targets.is_empty() {
        let mut guard = batch_state().lock().await;
        if guard.status == "starting" {
            guard.status = prev_status;
        }
        let msg = if req.game_ids.as_ref().is_some_and(|ids| ids.is_empty()) {
            "Aucun jeu sélectionné."
        } else {
            "Tous les jeux correspondants sont déjà complets !"
        };
        return Json(serde_json::json!({
            "ok": true,
            "queued": 0,
            "message": msg
        }))
        .into_response();
    }

    let run_id = uuid::Uuid::new_v4().to_string();
    let total = targets.len();
    let system_filter = req
        .system_id
        .filter(|s| !s.is_empty() && s != "all");

    CANCEL_FLAG.store(false, Ordering::SeqCst);
    PAUSE_FLAG.store(false, Ordering::SeqCst);

    {
        let mut guard = batch_state().lock().await;
        *guard = ScrapeBatchState {
            run_id: Some(run_id.clone()),
            status: "running".to_string(),
            mode: mode.clone(),
            system_filter: system_filter.clone(),
            total,
            processed: 0,
            succeeded: 0,
            not_found: 0,
            failed: 0,
            current_game: None,
            started_at: Some(Utc::now().to_rfc3339()),
            finished_at: None,
            eta_seconds: Some((total as u64) * 2),
            recent_items: Vec::new(),
            errors: Vec::new(),
            ss_cooldown_secs: ss_cooldown_remaining_secs(),
        };
    }

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "batch_scrape_start",
        "metadata",
        Some("library"),
        system_filter.as_deref(),
        system_filter.as_deref().or(Some("Toutes les consoles")),
        Some(&format!("mode={} • {} jeux", mode, total)),
    );

    spawn_batch_worker(state, targets, mode, auth.id, auth.username);

    let snapshot = batch_state().lock().await.clone();
    Json(serde_json::json!({
        "ok": true,
        "queued": total,
        "state": snapshot
    }))
    .into_response()
}

pub async fn retry_errors_scrape(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    if let Err(resp) = require_scrape_permission(&auth) {
        return resp.into_response();
    }

    let (error_ids, prev_mode) = {
        let guard = batch_state().lock().await;
        if guard.status == "running" || guard.status == "paused" {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "error": "Un scraping est déjà en cours." })),
            )
                .into_response();
        }
        let ids: Vec<i64> = guard.errors.iter().map(|e| e.game_id).collect();
        (ids, guard.mode.clone())
    };

    if error_ids.is_empty() {
        return Json(serde_json::json!({
            "ok": true,
            "queued": 0,
            "message": "Aucune erreur à relancer."
        }))
        .into_response();
    }

    start_batch_scrape(
        auth,
        State(state),
        Json(StartBatchScrapeRequest {
            mode: prev_mode,
            system_id: None,
            game_ids: Some(error_ids),
        }),
    )
    .await
    .into_response()
}

pub async fn toggle_pause_scrape(auth: AuthUser) -> impl IntoResponse {
    if let Err(resp) = require_scrape_permission(&auth) {
        return resp.into_response();
    }
    let mut guard = batch_state().lock().await;
    if guard.status == "running" {
        PAUSE_FLAG.store(true, Ordering::SeqCst);
        guard.status = "paused".to_string();
    } else if guard.status == "paused" {
        PAUSE_FLAG.store(false, Ordering::SeqCst);
        guard.status = "running".to_string();
    }
    Json(guard.clone()).into_response()
}

pub async fn cancel_batch_scrape(auth: AuthUser) -> impl IntoResponse {
    if let Err(resp) = require_scrape_permission(&auth) {
        return resp.into_response();
    }
    CANCEL_FLAG.store(true, Ordering::SeqCst);
    PAUSE_FLAG.store(false, Ordering::SeqCst);
    let mut guard = batch_state().lock().await;
    if guard.status == "running" || guard.status == "paused" {
        guard.status = "cancelled".to_string();
        guard.finished_at = Some(Utc::now().to_rfc3339());
        guard.current_game = None;
        guard.eta_seconds = None;
    }
    Json(guard.clone()).into_response()
}

pub async fn dismiss_batch_scrape(auth: AuthUser) -> impl IntoResponse {
    if let Err(resp) = require_scrape_permission(&auth) {
        return resp.into_response();
    }
    let mut guard = batch_state().lock().await;
    if guard.status != "running" && guard.status != "paused" && guard.status != "starting" {
        *guard = ScrapeBatchState::default();
    }
    Json(guard.clone()).into_response()
}

fn spawn_batch_worker(
    state: Arc<AppState>,
    targets: Vec<(i64, String, String, String, Option<String>)>,
    mode: String,
    user_id: i64,
    username: String,
) {
    tokio::spawn(async move {
        let overwrite_metadata = mode == "overwrite_metadata" || mode == "overwrite_all";
        let overwrite_media = mode == "overwrite_all";
        let media_dir = state.config.media_dir();
        let total = targets.len();
        let start_instant = std::time::Instant::now();

        for (game_id, title, system_id, filename, existing_box) in targets {
            // Respect pause cleanly
            while PAUSE_FLAG.load(Ordering::SeqCst) && !CANCEL_FLAG.load(Ordering::SeqCst) {
                tokio::time::sleep(std::time::Duration::from_millis(350)).await;
            }
            if CANCEL_FLAG.load(Ordering::SeqCst) {
                break;
            }

            {
                let mut guard = batch_state().lock().await;
                guard.current_game = Some(ScrapeCurrentGame {
                    id: game_id,
                    title: title.clone(),
                    system_id: system_id.clone(),
                    filename: filename.clone(),
                    box_art_url: existing_box.clone(),
                });
                guard.ss_cooldown_secs = ss_cooldown_remaining_secs();
            }

            let res = scrape_game_with_options(
                &state.http,
                &state.db,
                &state.config.jwt_secret,
                &media_dir,
                game_id,
                ScrapeOptions {
                    overwrite_metadata,
                    overwrite_media,
                    custom_query: None,
                },
            )
            .await;

            let now_str = Utc::now().to_rfc3339();
            let item_log = match res {
                Ok(outcome) if outcome.matched => ScrapeItemLog {
                    game_id,
                    title: title.clone(),
                    system_id: system_id.clone(),
                    status: "ok".to_string(),
                    source: outcome.source,
                    message: "Métadonnées et médias mis à jour".to_string(),
                    box_art_url: outcome.box_art_url.or(existing_box),
                    timestamp: now_str,
                },
                Ok(outcome) => ScrapeItemLog {
                    game_id,
                    title: title.clone(),
                    system_id: system_id.clone(),
                    status: "not_found".to_string(),
                    source: outcome.source,
                    message: "Aucune correspondance trouvée sur les sources".to_string(),
                    box_art_url: outcome.box_art_url.or(existing_box),
                    timestamp: now_str,
                },
                Err(e) => {
                    warn!("Batch scrape error for game {} ({}): {}", game_id, title, e);
                    ScrapeItemLog {
                        game_id,
                        title: title.clone(),
                        system_id: system_id.clone(),
                        status: "error".to_string(),
                        source: "Erreur".to_string(),
                        message: e.to_string(),
                        box_art_url: existing_box,
                        timestamp: now_str,
                    }
                }
            };

            let mut guard = batch_state().lock().await;
            guard.processed += 1;
            match item_log.status.as_str() {
                "ok" => guard.succeeded += 1,
                "not_found" => {
                    guard.not_found += 1;
                    guard.errors.push(item_log.clone());
                }
                _ => {
                    guard.failed += 1;
                    guard.errors.push(item_log.clone());
                }
            }

            guard.recent_items.insert(0, item_log);
            if guard.recent_items.len() > 80 {
                guard.recent_items.truncate(80);
            }

            let remaining = total.saturating_sub(guard.processed);
            if guard.processed > 0 && remaining > 0 {
                let elapsed = start_instant.elapsed().as_secs_f64();
                let per_item = (elapsed / guard.processed as f64).max(0.5);
                guard.eta_seconds = Some((per_item * remaining as f64).ceil() as u64);
            } else {
                guard.eta_seconds = Some(0);
            }
            guard.ss_cooldown_secs = ss_cooldown_remaining_secs();
        }

        let cancelled = CANCEL_FLAG.load(Ordering::SeqCst);
        let (succeeded, not_found, failed) = {
            let mut guard = batch_state().lock().await;
            guard.status = if cancelled {
                "cancelled".to_string()
            } else {
                "completed".to_string()
            };
            guard.finished_at = Some(Utc::now().to_rfc3339());
            guard.current_game = None;
            guard.eta_seconds = None;
            guard.ss_cooldown_secs = ss_cooldown_remaining_secs();
            (guard.succeeded, guard.not_found, guard.failed)
        };

        log_event(
            &state.db,
            Some(user_id),
            &username,
            if cancelled {
                "batch_scrape_cancelled"
            } else {
                "batch_scrape_complete"
            },
            "metadata",
            Some("library"),
            None,
            Some("Scraping groupé"),
            Some(&format!(
                "réussis={}, introuvables={}, erreurs={}",
                succeeded, not_found, failed
            )),
        );
        info!(
            "Batch scrape finished (cancelled={}): ok={}, not_found={}, err={}",
            cancelled, succeeded, not_found, failed
        );
    });
}
