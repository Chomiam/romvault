use axum::{
    body::Body,
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use rusqlite::params;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tokio_util::io::ReaderStream;

use crate::auth::{AdminUser, AuthUser};
use crate::db::{get_safe_settings, get_settings, save_screenscraper_creds, save_settings};
use crate::models::{
    ConsoleSummary, DashboardStats, Game, GameDetailResponse, GameExtra, RaAchievement,
    UpdateSettingsRequest,
};
use crate::retroachievements::{check_game_retroachievements, has_ra_creds};
use crate::scanner::{check_fs_status, init_esde_directories, scan_library};
use crate::scraper::{scrape_game_and_save, test_screenscraper_connection};
use crate::systems::{find_system, ESDE_SYSTEMS};
use crate::AppState;

fn row_to_game(r: &rusqlite::Row) -> rusqlite::Result<Game> {
    Ok(Game {
        id: r.get(0)?,
        system_id: r.get(1)?,
        filename: r.get(2)?,
        file_path: r.get(3)?,
        file_size: r.get(4)?,
        crc32: r.get(5)?,
        md5: r.get(6)?,
        sha1: r.get(7)?,
        title: r.get(8)?,
        description: r.get(9)?,
        release_date: r.get(10)?,
        developer: r.get(11)?,
        publisher: r.get(12)?,
        genre: r.get(13)?,
        players: r.get(14)?,
        rating: r.get(15)?,
        region: r.get(16)?,
        box_art_url: r.get(17)?,
        screenshot_url: r.get(18)?,
        fanart_url: r.get(19)?,
        wheel_url: r.get(20)?,
        screenscraper_id: r.get(21)?,
        scraped: r.get::<_, i64>(22)? != 0,
        ra_game_id: r.get(23)?,
        ra_achievements_count: r.get(24)?,
        ra_points: r.get(25)?,
        ra_checked: r.get::<_, i64>(26)? != 0,
        title_id: r.get(27)?,
        updates_count: r.get(28)?,
        dlcs_count: r.get(29)?,
        created_at: r.get(30)?,
        updated_at: r.get(31)?,
    })
}

const GAME_SELECT_COLS: &str = "id, system_id, filename, file_path, file_size, crc32, md5, sha1,
    title, description, release_date, developer, publisher, genre, players, rating, region,
    box_art_url, screenshot_url, fanart_url, wheel_url, screenscraper_id, scraped,
    ra_game_id, ra_achievements_count, ra_points, ra_checked, title_id,
    (SELECT COUNT(*) FROM game_extras ge WHERE ge.game_id = games.id AND ge.kind = 'update') AS updates_count,
    (SELECT COUNT(*) FROM game_extras ge WHERE ge.game_id = games.id AND ge.kind = 'dlc') AS dlcs_count,
    created_at, updated_at";

fn build_consoles_summary(state: &AppState) -> Vec<ConsoleSummary> {
    let settings = get_settings(&state.db, &state.config.jwt_secret).ok();
    let roms_root = settings
        .map(|s| s.roms_dir)
        .unwrap_or_else(|| "/roms".to_string());

    let mut counts: HashMap<String, (i64, i64, i64)> = HashMap::new();
    if let Ok(conn) = state.db.get() {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT system_id, COUNT(*), SUM(CASE WHEN scraped = 1 THEN 1 ELSE 0 END),
                    SUM(CASE WHEN ra_achievements_count > 0 THEN 1 ELSE 0 END)
             FROM games GROUP BY system_id",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            }) {
                for row in rows.flatten() {
                    counts.insert(row.0, (row.1, row.2, row.3));
                }
            }
        }
    }

    ESDE_SYSTEMS
        .iter()
        .map(|sys| {
            let (rom_count, scraped_count, ra_count) =
                counts.get(sys.id).copied().unwrap_or((0, 0, 0));
            let folder_exists = Path::new(&roms_root).join(sys.id).is_dir();
            ConsoleSummary {
                id: sys.id.to_string(),
                name: sys.name.to_string(),
                short_name: sys.short_name.to_string(),
                manufacturer: sys.manufacturer.to_string(),
                release_year: sys.release_year,
                category: sys.category.to_string(),
                accent_color: sys.accent_color.to_string(),
                extensions: sys.extensions.iter().map(|e| e.to_string()).collect(),
                screenscraper_id: sys.screenscraper_id,
                ra_console_id: sys.ra_console_id,
                rom_count,
                scraped_count,
                ra_count,
                folder_exists,
            }
        })
        .collect()
}

pub async fn list_consoles(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    Json(build_consoles_summary(&state))
}

#[derive(Deserialize)]
pub struct GamesQuery {
    pub system: Option<String>,
    pub search: Option<String>,
    pub has_ra: Option<bool>,
    pub scraped: Option<bool>,
    pub sort: Option<String>,
}

pub async fn list_games(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Query(q): Query<GamesQuery>,
) -> impl IntoResponse {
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

    let mut sql = format!("SELECT {} FROM games WHERE 1=1", GAME_SELECT_COLS);
    let mut bind_vals: Vec<String> = Vec::new();

    if let Some(ref sys) = q.system {
        if !sys.is_empty() && sys != "all" {
            bind_vals.push(sys.clone());
            sql.push_str(&format!(" AND system_id = ?{}", bind_vals.len()));
        }
    }
    if let Some(ref search) = q.search {
        let s = search.trim();
        if !s.is_empty() {
            bind_vals.push(format!("%{}%", s));
            let idx = bind_vals.len();
            sql.push_str(&format!(
                " AND (title LIKE ?{0} OR filename LIKE ?{0} OR genre LIKE ?{0} OR developer LIKE ?{0})",
                idx
            ));
        }
    }
    if q.has_ra == Some(true) {
        sql.push_str(" AND ra_achievements_count > 0");
    }
    if let Some(scr) = q.scraped {
        if scr {
            sql.push_str(" AND scraped = 1");
        } else {
            sql.push_str(" AND scraped = 0");
        }
    }

    let order_by = match q.sort.as_deref() {
        Some("recent") => "created_at DESC",
        Some("rating") => "COALESCE(rating, 0) DESC, title ASC",
        Some("size") => "file_size DESC",
        Some("ra") => "ra_achievements_count DESC, title ASC",
        _ => "title COLLATE NOCASE ASC",
    };
    sql.push_str(&format!(" ORDER BY {} LIMIT 500", order_by));

    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let params_refs: Vec<&dyn rusqlite::ToSql> =
        bind_vals.iter().map(|s| s as &dyn rusqlite::ToSql).collect();

    let games: Vec<Game> = stmt
        .query_map(params_refs.as_slice(), row_to_game)
        .map(|iter| iter.filter_map(|x| x.ok()).collect())
        .unwrap_or_default();

    Json(games).into_response()
}

pub async fn get_game_detail(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(game_id): AxumPath<i64>,
) -> impl IntoResponse {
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

    let sql = format!("SELECT {} FROM games WHERE id = ?1", GAME_SELECT_COLS);
    let game = match conn.query_row(&sql, params![game_id], row_to_game) {
        Ok(g) => g,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Jeu introuvable" })),
            )
                .into_response()
        }
    };

    let mut ach_stmt = conn
        .prepare(
            "SELECT id, game_id, ra_id, title, description, points, badge_url, display_order
             FROM ra_achievements WHERE game_id = ?1 ORDER BY display_order ASC, id ASC",
        )
        .ok();

    let achievements: Vec<RaAchievement> = ach_stmt
        .as_mut()
        .and_then(|s| {
            s.query_map(params![game_id], |r| {
                Ok(RaAchievement {
                    id: r.get(0)?,
                    game_id: r.get(1)?,
                    ra_id: r.get(2)?,
                    title: r.get(3)?,
                    description: r.get(4)?,
                    points: r.get(5)?,
                    badge_url: r.get(6)?,
                    display_order: r.get(7)?,
                })
            })
            .ok()
            .map(|iter| iter.filter_map(|x| x.ok()).collect())
        })
        .unwrap_or_default();

    let mut extra_stmt = conn
        .prepare(
            "SELECT id, game_id, kind, title, version, title_id, filename, file_path, file_size, crc32, created_at
             FROM game_extras WHERE game_id = ?1 ORDER BY kind DESC, version DESC, title COLLATE NOCASE ASC",
        )
        .ok();

    let extras: Vec<GameExtra> = extra_stmt
        .as_mut()
        .and_then(|s| {
            s.query_map(params![game_id], |r| {
                Ok(GameExtra {
                    id: r.get(0)?,
                    game_id: r.get(1)?,
                    kind: r.get(2)?,
                    title: r.get(3)?,
                    version: r.get(4)?,
                    title_id: r.get(5)?,
                    filename: r.get(6)?,
                    file_path: r.get(7)?,
                    file_size: r.get(8)?,
                    crc32: r.get(9)?,
                    created_at: r.get(10)?,
                })
            })
            .ok()
            .map(|iter| iter.filter_map(|x| x.ok()).collect())
        })
        .unwrap_or_default();

    let consoles = build_consoles_summary(&state);
    let console = consoles.into_iter().find(|c| c.id == game.system_id);
    let ra_configured = get_settings(&state.db, &state.config.jwt_secret)
        .map(|s| has_ra_creds(&s))
        .unwrap_or(false);

    Json(GameDetailResponse {
        game,
        console,
        achievements,
        extras,
        ra_configured,
    })
    .into_response()
}

pub async fn download_game(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(game_id): AxumPath<i64>,
) -> impl IntoResponse {
    let row: Option<(String, String)> = {
        let conn = match state.db.get() {
            Ok(c) => c,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
        conn.query_row(
            "SELECT filename, file_path FROM games WHERE id = ?1",
            params![game_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()
    };

    let Some((filename, file_path)) = row else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Jeu introuvable" })),
        )
            .into_response();
    };

    let file = match tokio::fs::File::open(&file_path).await {
        Ok(f) => f,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Fichier ROM introuvable sur le disque" })),
            )
                .into_response()
        }
    };

    let size = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let stream = ReaderStream::new(file);
    let body = Body::from_stream(stream);

    let safe_name = filename.replace('"', "_");
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{}\"", safe_name)) {
        headers.insert(header::CONTENT_DISPOSITION, cd);
    }
    if size > 0 {
        if let Ok(cl) = HeaderValue::from_str(&size.to_string()) {
            headers.insert(header::CONTENT_LENGTH, cl);
        }
    }

    (StatusCode::OK, headers, body).into_response()
}

#[derive(Deserialize)]
pub struct ScrapeRequest {
    pub query: Option<String>,
}

pub async fn scrape_game(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(game_id): AxumPath<i64>,
    body: Option<Json<ScrapeRequest>>,
) -> impl IntoResponse {
    let custom_q = body.and_then(|b| b.0.query).filter(|s| !s.trim().is_empty());
    match scrape_game_and_save(
        &state.http,
        &state.db,
        &state.config.jwt_secret,
        &state.config.media_dir(),
        game_id,
        custom_q.as_deref(),
    )
    .await
    {
        Ok(found) => Json(serde_json::json!({ "found": found })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub async fn check_game_ra(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(game_id): AxumPath<i64>,
) -> impl IntoResponse {
    match check_game_retroachievements(&state.http, &state.db, &state.config.jwt_secret, game_id).await {
        Ok((ra_id, count, points)) => Json(serde_json::json!({
            "matched": ra_id.is_some(),
            "ra_game_id": ra_id,
            "achievements_count": count,
            "points": points
        }))
        .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct UpdateGameRequest {
    pub title: Option<String>,
    pub description: Option<String>,
    pub release_date: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genre: Option<String>,
    pub players: Option<String>,
    pub rating: Option<f64>,
}

pub async fn update_game(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(game_id): AxumPath<i64>,
    Json(req): Json<UpdateGameRequest>,
) -> impl IntoResponse {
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

    let now = Utc::now().to_rfc3339();
    let _ = conn.execute(
        "UPDATE games SET
            title = COALESCE(?1, title),
            description = COALESCE(?2, description),
            release_date = COALESCE(?3, release_date),
            developer = COALESCE(?4, developer),
            publisher = COALESCE(?5, publisher),
            genre = COALESCE(?6, genre),
            players = COALESCE(?7, players),
            rating = COALESCE(?8, rating),
            updated_at = ?9
         WHERE id = ?10",
        params![
            req.title,
            req.description,
            req.release_date,
            req.developer,
            req.publisher,
            req.genre,
            req.players,
            req.rating,
            now,
            game_id
        ],
    );

    Json(serde_json::json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
pub struct DeleteGameQuery {
    pub delete_file: Option<bool>,
}

pub async fn delete_game(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
    AxumPath(game_id): AxumPath<i64>,
    Query(q): Query<DeleteGameQuery>,
) -> impl IntoResponse {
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

    let row: Option<(String, Option<String>, Option<String>, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT file_path, box_art_url, screenshot_url, fanart_url, wheel_url FROM games WHERE id = ?1",
            params![game_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .ok();

    let Some((file_path, box_art, screenshot, fanart, wheel)) = row else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Jeu introuvable" })),
        )
            .into_response();
    };

    if q.delete_file.unwrap_or(true) {
        let p = Path::new(&file_path);
        if p.exists() {
            if let Err(e) = std::fs::remove_file(p) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({
                        "error": format!("Impossible de supprimer le fichier ROM sur le disque : {}", e)
                    })),
                )
                    .into_response();
            }
        }
        // Also delete any attached Update / DLC files on disk
        if let Ok(mut stmt) = conn.prepare("SELECT file_path FROM game_extras WHERE game_id = ?1") {
            if let Ok(rows) = stmt.query_map(params![game_id], |r| r.get::<_, String>(0)) {
                for ep in rows.flatten() {
                    let _ = std::fs::remove_file(ep);
                }
            }
        }
    }

    // Clean up local cached media files
    for media_url in [box_art, screenshot, fanart, wheel].into_iter().flatten() {
        if let Some(rel) = media_url.strip_prefix("/media/") {
            let media_path = state.config.media_dir().join(rel);
            let _ = std::fs::remove_file(media_path);
        }
    }

    let _ = conn.execute("DELETE FROM games WHERE id = ?1", params![game_id]);
    Json(serde_json::json!({ "ok": true })).into_response()
}

pub async fn download_extra(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(extra_id): AxumPath<i64>,
) -> impl IntoResponse {
    let row: Option<(String, String)> = {
        let conn = match state.db.get() {
            Ok(c) => c,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
        conn.query_row(
            "SELECT filename, file_path FROM game_extras WHERE id = ?1",
            params![extra_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()
    };

    let Some((filename, file_path)) = row else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Contenu introuvable" })),
        )
            .into_response();
    };

    let file = match tokio::fs::File::open(&file_path).await {
        Ok(f) => f,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Fichier introuvable sur le disque" })),
            )
                .into_response()
        }
    };

    let size = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let stream = ReaderStream::new(file);
    let body = Body::from_stream(stream);

    let safe_name = filename.replace('"', "_");
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{}\"", safe_name)) {
        headers.insert(header::CONTENT_DISPOSITION, cd);
    }
    if size > 0 {
        if let Ok(cl) = HeaderValue::from_str(&size.to_string()) {
            headers.insert(header::CONTENT_LENGTH, cl);
        }
    }

    (StatusCode::OK, headers, body).into_response()
}

pub async fn delete_extra(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
    AxumPath(extra_id): AxumPath<i64>,
) -> impl IntoResponse {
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

    let fp: Option<String> = conn
        .query_row(
            "SELECT file_path FROM game_extras WHERE id = ?1",
            params![extra_id],
            |r| r.get(0),
        )
        .ok();

    if let Some(path) = fp {
        let p = Path::new(&path);
        if p.exists() {
            if let Err(e) = std::fs::remove_file(p) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({
                        "error": format!("Impossible de supprimer le fichier sur le disque : {}", e)
                    })),
                )
                    .into_response();
            }
        }
    }

    let _ = conn.execute("DELETE FROM game_extras WHERE id = ?1", params![extra_id]);
    Json(serde_json::json!({ "ok": true })).into_response()
}

pub async fn get_dashboard_stats(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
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

    let (total_games, total_scraped, total_with_ra, total_size_bytes): (i64, i64, i64, i64) = conn
        .query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(CASE WHEN scraped = 1 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN ra_achievements_count > 0 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(file_size), 0)
             FROM games",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap_or((0, 0, 0, 0));

    let recent_sql = format!(
        "SELECT {} FROM games ORDER BY created_at DESC LIMIT 8",
        GAME_SELECT_COLS
    );
    let recent_games: Vec<Game> = conn
        .prepare(&recent_sql)
        .ok()
        .and_then(|mut s| {
            s.query_map([], row_to_game)
                .ok()
                .map(|iter| iter.filter_map(|x| x.ok()).collect())
        })
        .unwrap_or_default();

    let mut consoles = build_consoles_summary(&state);
    let total_consoles_with_games = consoles.iter().filter(|c| c.rom_count > 0).count() as i64;
    consoles.sort_by(|a, b| b.rom_count.cmp(&a.rom_count));
    let top_consoles: Vec<ConsoleSummary> = consoles.into_iter().take(8).collect();

    Json(DashboardStats {
        total_games,
        total_consoles_with_games,
        total_scraped,
        total_with_ra,
        total_size_bytes,
        recent_games,
        top_consoles,
    })
    .into_response()
}

pub async fn get_settings_handler(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    match get_safe_settings(&state.db, &state.config.jwt_secret) {
        Ok(s) => Json(s).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub async fn update_settings_handler(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateSettingsRequest>,
) -> impl IntoResponse {
    if req.roms_dir.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Le chemin du dossier ROMs ne peut pas être vide" })),
        )
            .into_response();
    }

    if let Err(e) = save_settings(&state.db, &req, &state.config.jwt_secret) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    match get_safe_settings(&state.db, &state.config.jwt_secret) {
        Ok(safe) => Json(safe).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct TestScreenScraperRequest {
    pub ss_user: String,
    #[serde(default)]
    pub ss_password: Option<String>,
    #[serde(default)]
    pub ss_dev_id: Option<String>,
    #[serde(default)]
    pub ss_dev_password: Option<String>,
}

pub async fn test_screenscraper_handler(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<TestScreenScraperRequest>,
) -> impl IntoResponse {
    if req.ss_user.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "message": "Veuillez renseigner votre identifiant ScreenScraper."
            })),
        )
            .into_response();
    }

    if let Err(e) = save_screenscraper_creds(
        &state.db,
        &req.ss_user,
        req.ss_password.as_deref(),
        req.ss_dev_id.as_deref(),
        req.ss_dev_password.as_deref(),
        &state.config.jwt_secret,
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "message": e.to_string() })),
        )
            .into_response();
    }

    let settings = match get_settings(&state.db, &state.config.jwt_secret) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "ok": false, "message": e.to_string() })),
            )
                .into_response()
        }
    };

    let result = test_screenscraper_connection(&state.http, &settings).await;
    Json(result).into_response()
}

pub async fn get_fs_status(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let roms_dir = get_settings(&state.db, &state.config.jwt_secret)
        .map(|s| s.roms_dir)
        .unwrap_or_else(|_| "/roms".to_string());
    Json(check_fs_status(&roms_dir))
}

pub async fn init_esde_handler(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let roms_dir = get_settings(&state.db, &state.config.jwt_secret)
        .map(|s| s.roms_dir)
        .unwrap_or_else(|_| "/roms".to_string());
    match init_esde_directories(&roms_dir) {
        Ok(created) => Json(serde_json::json!({
            "created_folders": created,
            "fs_status": check_fs_status(&roms_dir)
        }))
        .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("Impossible de créer l'arborescence ES-DE : {}", e) })),
        )
            .into_response(),
    }
}

pub async fn scan_library_handler(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let roms_dir = get_settings(&state.db, &state.config.jwt_secret)
        .map(|s| s.roms_dir)
        .unwrap_or_else(|_| "/roms".to_string());
    let pool = state.db.clone();
    match tokio::task::spawn_blocking(move || scan_library(&pool, &roms_dir)).await {
        Ok(Ok(res)) => Json(res).into_response(),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct BatchScrapeRequest {
    pub system_id: Option<String>,
    pub only_unscraped: Option<bool>,
}

pub async fn batch_scrape_handler(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<BatchScrapeRequest>,
) -> impl IntoResponse {
    let only_unscraped = req.only_unscraped.unwrap_or(true);
    let game_ids: Vec<i64> = {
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

        let mut sql = "SELECT id FROM games WHERE 1=1".to_string();
        if only_unscraped {
            sql.push_str(" AND scraped = 0");
        }
        if let Some(ref sys) = req.system_id {
            if !sys.is_empty() && find_system(sys).is_some() {
                sql.push_str(&format!(" AND system_id = '{}'", sys));
            }
        }
        sql.push_str(" LIMIT 200");

        conn.prepare(&sql)
            .ok()
            .and_then(|mut s| {
                s.query_map([], |r| r.get::<_, i64>(0))
                    .ok()
                    .map(|iter| iter.filter_map(|x| x.ok()).collect())
            })
            .unwrap_or_default()
    };

    let count = game_ids.len();
    let state_clone = Arc::clone(&state);
    tokio::spawn(async move {
        for gid in game_ids {
            let _ = scrape_game_and_save(
                &state_clone.http,
                &state_clone.db,
                &state_clone.config.jwt_secret,
                &state_clone.config.media_dir(),
                gid,
                None,
            )
            .await;
            let _ = check_game_retroachievements(
                &state_clone.http,
                &state_clone.db,
                &state_clone.config.jwt_secret,
                gid,
            )
            .await;
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        }
    });

    Json(serde_json::json!({
        "queued": count,
        "message": format!("Scraping lancé en arrière-plan pour {} jeu(x)", count)
    }))
    .into_response()
}
