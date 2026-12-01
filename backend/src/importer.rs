use axum::{
    body::Bytes,
    extract::{Multipart, Path as AxumPath, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use rusqlite::params;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tracing::{error, info};
use uuid::Uuid;

use crate::audit::log_event;
use crate::auth::AuthUser;
use crate::content_kind::{
    classify_rom_content, classify_rom_content_with_path, consolidate_pending_shells_for_game,
    find_matching_base_game, strip_extra_markers, ContentKind,
};
use crate::db::DbPool;
use crate::models::{DetectionCandidate, ImportJob};
use crate::retroachievements::{check_game_retroachievements, has_ra_creds};
use crate::scanner::compute_file_hashes;
use crate::scraper::{
    has_screenscraper_creds, has_screenscraper_dev_creds, lookup_hasheous_by_hash,
    query_screenscraper_by_rom, scrape_game_and_save,
};
use crate::systems::{clean_title_from_filename, detect_system_local, find_system};
use crate::AppState;

fn update_job_stage(
    pool: &DbPool,
    job_id: &str,
    status: &str,
    progress: i32,
    detail: &str,
) {
    if let Ok(conn) = pool.get() {
        let _ = conn.execute(
            "UPDATE import_jobs SET status = ?1, progress = ?2, stage_detail = ?3, updated_at = ?4 WHERE id = ?5",
            params![status, progress, detail, Utc::now().to_rfc3339(), job_id],
        );
    }
}

fn load_job(pool: &DbPool, job_id: &str) -> Option<ImportJob> {
    let conn = pool.get().ok()?;
    conn.query_row(
        "SELECT id, original_filename, staged_path, file_size, status, progress, stage_detail,
                crc32, md5, sha1, detected_system, detection_method, candidates_json,
                detected_title, COALESCE(content_kind, 'base'), title_id, version,
                preview_box_art, preview_description,
                game_id, error, created_at, updated_at
         FROM import_jobs WHERE id = ?1",
        params![job_id],
        |r| {
            let cand_json: String = r.get(12)?;
            let candidates: Vec<DetectionCandidate> =
                serde_json::from_str(&cand_json).unwrap_or_default();
            Ok(ImportJob {
                id: r.get(0)?,
                original_filename: r.get(1)?,
                staged_path: r.get(2)?,
                file_size: r.get(3)?,
                status: r.get(4)?,
                progress: r.get(5)?,
                stage_detail: r.get(6)?,
                crc32: r.get(7)?,
                md5: r.get(8)?,
                sha1: r.get(9)?,
                detected_system: r.get(10)?,
                detection_method: r.get(11)?,
                candidates,
                detected_title: r.get(13)?,
                content_kind: r.get(14)?,
                title_id: r.get(15)?,
                version: r.get(16)?,
                preview_box_art: r.get(17)?,
                preview_description: r.get(18)?,
                game_id: r.get(19)?,
                error: r.get(20)?,
                created_at: r.get(21)?,
                updated_at: r.get(22)?,
            })
        },
    )
    .ok()
}

pub async fn list_import_jobs(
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

    let mut stmt = match conn.prepare(
        "SELECT id, original_filename, staged_path, file_size, status, progress, stage_detail,
                crc32, md5, sha1, detected_system, detection_method, candidates_json,
                detected_title, COALESCE(content_kind, 'base'), title_id, version,
                preview_box_art, preview_description,
                game_id, error, created_at, updated_at
         FROM import_jobs ORDER BY created_at DESC LIMIT 100",
    ) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let jobs: Vec<ImportJob> = stmt
        .query_map([], |r| {
            let cand_json: String = r.get(12)?;
            let candidates: Vec<DetectionCandidate> =
                serde_json::from_str(&cand_json).unwrap_or_default();
            Ok(ImportJob {
                id: r.get(0)?,
                original_filename: r.get(1)?,
                staged_path: r.get(2)?,
                file_size: r.get(3)?,
                status: r.get(4)?,
                progress: r.get(5)?,
                stage_detail: r.get(6)?,
                crc32: r.get(7)?,
                md5: r.get(8)?,
                sha1: r.get(9)?,
                detected_system: r.get(10)?,
                detection_method: r.get(11)?,
                candidates,
                detected_title: r.get(13)?,
                content_kind: r.get(14)?,
                title_id: r.get(15)?,
                version: r.get(16)?,
                preview_box_art: r.get(17)?,
                preview_description: r.get(18)?,
                game_id: r.get(19)?,
                error: r.get(20)?,
                created_at: r.get(21)?,
                updated_at: r.get(22)?,
            })
        })
        .map(|iter| iter.filter_map(|x| x.ok()).collect())
        .unwrap_or_default();

    Json(jobs).into_response()
}

pub async fn upload_roms(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    mut multipart: Multipart,
) -> impl IntoResponse {
    if !auth.can_import && !auth.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Vous n'avez pas la permission d'importer des ROMs" })),
        )
            .into_response();
    }
    let mut forced_system: Option<String> = None;
    let mut created_jobs: Vec<ImportJob> = Vec::new();

    while let Ok(Some(mut field)) = multipart.next_field().await {
        let field_name = field.name().unwrap_or("").to_string();

        if field_name == "system_id" {
            if let Ok(text) = field.text().await {
                let t = text.trim().to_string();
                if !t.is_empty() && find_system(&t).is_some() {
                    forced_system = Some(t);
                }
            }
            continue;
        }

        let Some(raw_filename) = field.file_name().map(|s| s.to_string()) else {
            continue;
        };

        // Sanitize filename to prevent path traversal
        let safe_filename = Path::new(&raw_filename)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("rom.bin")
            .to_string();

        let job_id = Uuid::new_v4().to_string();
        let job_dir = state.config.staging_dir().join(&job_id);
        if let Err(e) = fs::create_dir_all(&job_dir) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }

        let staged_path = job_dir.join(&safe_filename);
        let mut out_file = match tokio::fs::File::create(&staged_path).await {
            Ok(f) => f,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response();
            }
        };

        let mut total_bytes: i64 = 0;
        while let Ok(Some(chunk)) = field.chunk().await {
            if let Err(e) = out_file.write_all(&chunk).await {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response();
            }
            total_bytes += chunk.len() as i64;
        }
        let _ = out_file.flush().await;

        let now = Utc::now().to_rfc3339();
        let staged_str = staged_path.to_string_lossy().to_string();
        let initial_class = classify_rom_content(
            forced_system.as_deref().unwrap_or(""),
            &safe_filename,
        );
        let clean_title = initial_class.clean_base_title.clone();

        {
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
            let _ = conn.execute(
                "INSERT INTO import_jobs (
                    id, original_filename, staged_path, file_size, status, progress,
                    stage_detail, detected_system, detected_title, content_kind, title_id, version,
                    created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, 'queued', 10, 'Fichier reçu, analyse en attente...', ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    job_id,
                    safe_filename,
                    staged_str,
                    total_bytes,
                    forced_system,
                    clean_title,
                    initial_class.kind.as_str(),
                    initial_class.title_id,
                    initial_class.version,
                    now,
                    now
                ],
            );
        }

        if let Some(job) = load_job(&state.db, &job_id) {
            created_jobs.push(job);
        }

        // Spawn async import pipeline (slightly delay Updates/DLCs so Base games in the same batch finish first!)
        let state_clone = Arc::clone(&state);
        let jid = job_id.clone();
        let forced = forced_system.clone();
        let is_extra = initial_class.kind != ContentKind::Base;
        tokio::spawn(async move {
            if is_extra {
                tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            }
            process_import_job(state_clone, jid, forced, None).await;
        });
    }

    (StatusCode::ACCEPTED, Json(created_jobs)).into_response()
}

#[derive(Deserialize)]
pub struct InitChunkUploadRequest {
    pub filename: String,
    pub total_size: i64,
    pub system_id: Option<String>,
}

pub async fn init_chunk_upload(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<InitChunkUploadRequest>,
) -> impl IntoResponse {
    if !auth.can_import && !auth.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Vous n'avez pas la permission d'importer des ROMs" })),
        )
            .into_response();
    }
    let safe_filename = Path::new(&req.filename)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("rom.bin")
        .to_string();

    let forced_system = req
        .system_id
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && find_system(s).is_some())
        .map(|s| s.to_string());

    let job_id = Uuid::new_v4().to_string();
    let job_dir = state.config.staging_dir().join(&job_id);
    if let Err(e) = fs::create_dir_all(&job_dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    let staged_path = job_dir.join(&safe_filename);
    if let Err(e) = tokio::fs::File::create(&staged_path).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    let now = Utc::now().to_rfc3339();
    let staged_str = staged_path.to_string_lossy().to_string();
    let initial_class = classify_rom_content(
        forced_system.as_deref().unwrap_or(""),
        &safe_filename,
    );

    if let Ok(conn) = state.db.get() {
        let _ = conn.execute(
            "INSERT INTO import_jobs (
                id, original_filename, staged_path, file_size, status, progress,
                stage_detail, detected_system, detected_title, content_kind, title_id, version,
                uploaded_by, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, 'uploading', 5, 'Réception du fichier en cours...', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                job_id,
                safe_filename,
                staged_str,
                req.total_size,
                forced_system,
                initial_class.clean_base_title,
                initial_class.kind.as_str(),
                initial_class.title_id,
                initial_class.version,
                auth.username,
                now,
                now
            ],
        );
    }

    (
        StatusCode::CREATED,
        Json(serde_json::json!({ "job_id": job_id })),
    )
        .into_response()
}

pub async fn append_chunk(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
    body: Bytes,
) -> impl IntoResponse {
    let Some(job) = load_job(&state.db, &job_id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Session d'upload introuvable" })),
        )
            .into_response();
    };

    let mut file = match tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&job.staged_path)
        .await
    {
        Ok(f) => f,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("Impossible d'ouvrir le fichier temporaire : {}", e) })),
            )
                .into_response()
        }
    };

    if let Err(e) = file.write_all(&body).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("Erreur d'écriture disque : {}", e) })),
        )
            .into_response();
    }
    let _ = file.flush().await;

    let current_size = file.metadata().await.map(|m| m.len() as i64).unwrap_or(0);
    Json(serde_json::json!({ "received": current_size })).into_response()
}

pub async fn complete_chunk_upload(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
) -> impl IntoResponse {
    if !auth.can_import && !auth.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Permission d'importation requise" })),
        )
            .into_response();
    }
    let Some(job) = load_job(&state.db, &job_id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Session d'upload introuvable" })),
        )
            .into_response();
    };

    let actual_size = fs::metadata(&job.staged_path)
        .map(|m| m.len() as i64)
        .unwrap_or(0);

    if job.file_size > 0 && actual_size != job.file_size {
        if let Ok(conn) = state.db.get() {
            let _ = conn.execute(
                "UPDATE import_jobs SET status = 'failed', error = ?1, updated_at = ?2 WHERE id = ?3",
                params![
                    format!(
                        "Fichier incomplet : {} octets reçus sur {} attendus",
                        actual_size, job.file_size
                    ),
                    Utc::now().to_rfc3339(),
                    job_id
                ],
            );
        }
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!("Fichier incomplet ({} / {} octets)", actual_size, job.file_size)
            })),
        )
            .into_response();
    }

    update_job_stage(
        &state.db,
        &job_id,
        "queued",
        12,
        "Fichier complet reçu, analyse en cours...",
    );

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "import_rom",
        "import",
        Some("rom"),
        Some(&job_id),
        Some(&job.original_filename),
        Some(&format!(
            "Type: {} • Taille: {} Mo",
            job.content_kind,
            (job.file_size as f64 / (1024.0 * 1024.0)).round()
        )),
    );

    let state_clone = Arc::clone(&state);
    let jid = job_id.clone();
    let forced = job.detected_system.clone();
    tokio::spawn(async move {
        process_import_job(state_clone, jid, forced, None).await;
    });

    match load_job(&state.db, &job_id) {
        Some(updated) => (StatusCode::ACCEPTED, Json(updated)).into_response(),
        None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
pub struct ResolveJobRequest {
    pub system_id: String,
    pub custom_title: Option<String>,
}

pub async fn resolve_import_job(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
    Json(req): Json<ResolveJobRequest>,
) -> impl IntoResponse {
    if !auth.can_import && !auth.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Permission d'importation requise" })),
        )
            .into_response();
    }
    if find_system(&req.system_id).is_none() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Console ES-DE inconnue" })),
        )
            .into_response();
    }

    let Some(job) = load_job(&state.db, &job_id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Tâche d'importation introuvable" })),
        )
            .into_response();
    };

    if !Path::new(&job.staged_path).exists() {
        return (
            StatusCode::GONE,
            Json(serde_json::json!({ "error": "Le fichier temporaire n'existe plus" })),
        )
            .into_response();
    }

    let sys_for_class = req.system_id.clone();
    let fname_for_class = job.original_filename.clone();
    let staged_for_class = PathBuf::from(&job.staged_path);
    let class = tokio::task::spawn_blocking(move || {
        classify_rom_content_with_path(&sys_for_class, &fname_for_class, Some(&staged_for_class))
    })
    .await
    .unwrap_or_else(|_| classify_rom_content(&req.system_id, &job.original_filename));
    let effective_title = req
        .custom_title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| class.clean_base_title.clone());

    if let Ok(conn) = state.db.get() {
        let _ = conn.execute(
            "UPDATE import_jobs SET
                status = 'prescraping',
                progress = 65,
                stage_detail = 'Console définie, pré-scraping en cours...',
                detected_system = ?1,
                detection_method = 'Sélection manuelle',
                detected_title = ?2,
                content_kind = ?3,
                title_id = ?4,
                version = ?5,
                error = NULL,
                updated_at = ?6
             WHERE id = ?7",
            params![
                req.system_id,
                effective_title,
                class.kind.as_str(),
                class.title_id,
                class.version,
                Utc::now().to_rfc3339(),
                job_id
            ],
        );
    }

    // Pre-scrape preview artwork & pause at `ready` for final batch validation!
    let state_clone = Arc::clone(&state);
    let jid = job_id.clone();
    let sys = req.system_id.clone();
    tokio::spawn(async move {
        prescrape_and_mark_ready(state_clone, jid, sys).await;
    });

    match load_job(&state.db, &job_id) {
        Some(updated) => Json(updated).into_response(),
        None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
pub struct CommitJobsRequest {
    pub job_ids: Vec<String>,
}

/// Validate & commit selected `ready` jobs: moves files into ES-DE folders (Base -> Update -> DLC),
/// creates games/extras, and finishes full scrape + RetroAchievements.
pub async fn commit_ready_jobs(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CommitJobsRequest>,
) -> impl IntoResponse {
    if !auth.can_import && !auth.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Permission d'importation requise" })),
        )
            .into_response();
    }

    let mut ready_jobs: Vec<ImportJob> = Vec::new();
    for jid in &req.job_ids {
        if let Some(job) = load_job(&state.db, jid) {
            if job.status == "ready" && job.detected_system.is_some() {
                ready_jobs.push(job);
            }
        }
    }

    if ready_jobs.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Aucun fichier prêt à valider" })),
        )
            .into_response();
    }

    // Sort strictly: Base Games -> Updates -> DLCs so grouping is 100% deterministic!
    ready_jobs.sort_by_key(|j| match j.content_kind.as_str() {
        "base" => 0,
        "update" => 1,
        _ => 2,
    });

    for j in &ready_jobs {
        update_job_stage(
            &state.db,
            &j.id,
            "moving",
            80,
            "Validé — en attente de placement ES-DE...",
        );
    }

    let count = ready_jobs.len();
    let state_clone = Arc::clone(&state);
    tokio::spawn(async move {
        for job in ready_jobs {
            if let Some(sys) = job.detected_system.clone() {
                finalize_import_job(
                    Arc::clone(&state_clone),
                    job.id,
                    sys,
                    job.detected_title,
                )
                .await;
            }
        }
    });

    Json(serde_json::json!({ "committed": count })).into_response()
}

pub async fn delete_import_job(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
) -> impl IntoResponse {
    if let Some(job) = load_job(&state.db, &job_id) {
        let staged = PathBuf::from(&job.staged_path);
        if let Some(parent) = staged.parent() {
            if parent.starts_with(state.config.staging_dir()) {
                let _ = fs::remove_dir_all(parent);
            }
        }
    }
    if let Ok(conn) = state.db.get() {
        let _ = conn.execute("DELETE FROM import_jobs WHERE id = ?1", params![job_id]);
    }
    Json(serde_json::json!({ "ok": true }))
}

pub async fn clear_finished_jobs(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    if let Ok(conn) = state.db.get() {
        let _ = conn.execute(
            "DELETE FROM import_jobs WHERE status IN ('completed', 'failed')",
            [],
        );
    }
    Json(serde_json::json!({ "ok": true }))
}

async fn process_import_job(
    state: Arc<AppState>,
    job_id: String,
    forced_system: Option<String>,
    custom_title: Option<String>,
) {
    let Some(job) = load_job(&state.db, &job_id) else {
        return;
    };
    let staged_path = PathBuf::from(&job.staged_path);

    // Step 1: Hashing
    update_job_stage(
        &state.db,
        &job_id,
        "hashing",
        20,
        "Calcul des empreintes CRC32 / MD5 / SHA1...",
    );

    let staged_for_hash = staged_path.clone();
    let hashes = match tokio::task::spawn_blocking(move || compute_file_hashes(&staged_for_hash)).await {
        Ok(Ok(h)) => h,
        _ => {
            if let Ok(conn) = state.db.get() {
                let _ = conn.execute(
                    "UPDATE import_jobs SET status = 'failed', error = 'Impossible de lire/hacher le fichier', updated_at = ?1 WHERE id = ?2",
                    params![Utc::now().to_rfc3339(), job_id],
                );
            }
            return;
        }
    };

    if let Ok(conn) = state.db.get() {
        let _ = conn.execute(
            "UPDATE import_jobs SET crc32 = ?1, md5 = ?2, sha1 = ?3, updated_at = ?4 WHERE id = ?5",
            params![
                hashes.crc32,
                if hashes.md5.is_empty() { None } else { Some(&hashes.md5) },
                if hashes.sha1.is_empty() { None } else { Some(&hashes.sha1) },
                Utc::now().to_rfc3339(),
                job_id
            ],
        );
    }

    // Step 2: Console detection
    update_job_stage(
        &state.db,
        &job_id,
        "detecting",
        38,
        "Détection de la console (extension, en-têtes binaires, ScreenScraper)...",
    );

    let mut chosen_system: Option<String> = forced_system.clone();
    let mut detection_method: Option<String> = forced_system
        .as_ref()
        .map(|_| "Pré-sélection utilisateur".to_string());
    let mut candidates: Vec<DetectionCandidate> = Vec::new();
    let mut detected_title: Option<String> = None;

    let mut inner_crc32: Option<String> = None;

    if chosen_system.is_none() {
        let p_clone = staged_path.clone();
        let fname_clone = job.original_filename.clone();
        let (local_match, local_cands, icrc) =
            tokio::task::spawn_blocking(move || detect_system_local(&p_clone, &fname_clone))
                .await
                .unwrap_or((None, vec![], None));

        candidates = local_cands;
        inner_crc32 = icrc;
        if let Some((sys_id, method)) = local_match {
            chosen_system = Some(sys_id.to_string());
            detection_method = Some(method);
        }
    }

    // Step 2b: If still unknown, try free Hasheous hash lookup (using inner archive CRC32 if compressed!)
    if chosen_system.is_none() {
        update_job_stage(
            &state.db,
            &job_id,
            "detecting",
            43,
            "Identification par empreinte via Hasheous (inclut CRC interne d'archive)...",
        );
        let lookup_crc = inner_crc32.as_deref().unwrap_or(&hashes.crc32);
        let use_outer_hashes = inner_crc32.is_none();
        if let Some(hm) = lookup_hasheous_by_hash(
            &state.http,
            if use_outer_hashes && !hashes.md5.is_empty() { Some(&hashes.md5) } else { None },
            if use_outer_hashes && !hashes.sha1.is_empty() { Some(&hashes.sha1) } else { None },
            Some(lookup_crc),
        )
        .await
        {
            detected_title = Some(hm.title);
            if let Some(h_sys) = hm.system_id {
                if let Some(sys_def) = find_system(&h_sys) {
                    candidates.insert(
                        0,
                        DetectionCandidate {
                            system_id: sys_def.id.to_string(),
                            system_name: sys_def.name.to_string(),
                            confidence: 0.96,
                            reason: "Identifié par empreinte sur Hasheous".to_string(),
                        },
                    );
                    chosen_system = Some(sys_def.id.to_string());
                    detection_method = Some("Hasheous (empreinte)".to_string());
                }
            }
        }
    }

    // Step 2c: If still unknown, try ScreenScraper hash lookup (when dev+user creds configured)
    if chosen_system.is_none() {
        if let Ok(settings) = crate::db::get_settings(&state.db, &state.config.jwt_secret) {
            if has_screenscraper_creds(&settings) && has_screenscraper_dev_creds(&settings) {
                update_job_stage(
                    &state.db,
                    &job_id,
                    "detecting",
                    46,
                    "Interrogation de ScreenScraper par empreinte pour identifier la console...",
                );
                if let Ok(Some(ss_info)) = query_screenscraper_by_rom(
                    &state.http,
                    &settings,
                    None,
                    &job.original_filename,
                    job.file_size,
                    Some(&hashes.crc32),
                    if hashes.md5.is_empty() { None } else { Some(&hashes.md5) },
                    if hashes.sha1.is_empty() { None } else { Some(&hashes.sha1) },
                )
                .await
                {
                    if let Some(t) = ss_info.title {
                        detected_title = Some(t);
                    }
                    if let Some(ss_sys) = ss_info.detected_system_id {
                        if let Some(sys_def) = find_system(&ss_sys) {
                            candidates.insert(
                                0,
                                DetectionCandidate {
                                    system_id: sys_def.id.to_string(),
                                    system_name: sys_def.name.to_string(),
                                    confidence: 0.96,
                                    reason: "Identifié par empreinte sur ScreenScraper".to_string(),
                                },
                            );
                            chosen_system = Some(sys_def.id.to_string());
                            detection_method = Some("ScreenScraper (empreinte)".to_string());
                        }
                    }
                }
            }
        }
    }

    // Save detection info
    if let Ok(conn) = state.db.get() {
        let cand_json = serde_json::to_string(&candidates).unwrap_or_else(|_| "[]".to_string());
        let _ = conn.execute(
            "UPDATE import_jobs SET detected_system = ?1, detection_method = ?2, candidates_json = ?3, detected_title = COALESCE(?4, detected_title), updated_at = ?5 WHERE id = ?6",
            params![
                chosen_system,
                detection_method,
                cand_json,
                detected_title,
                Utc::now().to_rfc3339(),
                job_id
            ],
        );
    }

    // If still unknown -> Pause for Manual Intervention BEFORE validation!
    let Some(system_id) = chosen_system else {
        update_job_stage(
            &state.db,
            &job_id,
            "needs_manual",
            50,
            "Intervention manuelle requise — choisissez la console pour pré-scraper et valider",
        );
        info!("Import job {} requires manual console selection", job_id);
        return;
    };

    // Classify Base vs Update vs DLC with exact detected system (and binary TitleID inspection for Switch)
    let sys_for_class = system_id.clone();
    let fname_for_class = job.original_filename.clone();
    let staged_for_class = staged_path.clone();
    let class = tokio::task::spawn_blocking(move || {
        classify_rom_content_with_path(&sys_for_class, &fname_for_class, Some(&staged_for_class))
    })
    .await
    .unwrap_or_else(|_| classify_rom_content(&system_id, &job.original_filename));
    if let Ok(conn) = state.db.get() {
        let _ = conn.execute(
            "UPDATE import_jobs SET content_kind = ?1, title_id = ?2, version = ?3, detected_title = COALESCE(?4, detected_title), updated_at = ?5 WHERE id = ?6",
            params![
                class.kind.as_str(),
                class.title_id,
                class.version,
                custom_title.as_deref().or(detected_title.as_deref()).or(Some(&class.clean_base_title)),
                Utc::now().to_rfc3339(),
                job_id
            ],
        );
    }

    // Run pre-scraping and pause at `ready` so the user can review everything before committing!
    prescrape_and_mark_ready(state, job_id, system_id).await;
}

/// Pre-scrape preview artwork & metadata while file is still in staging, then mark job `ready` for user validation.
async fn prescrape_and_mark_ready(
    state: Arc<AppState>,
    job_id: String,
    system_id: String,
) {
    let Some(job) = load_job(&state.db, &job_id) else {
        return;
    };

    update_job_stage(
        &state.db,
        &job_id,
        "prescraping",
        68,
        "Pré-scraping de la jaquette et des informations...",
    );

    let mut preview_box: Option<String> = None;
    if let Ok(settings) = crate::db::get_settings(&state.db, &state.config.jwt_secret) {
        let search_title = job
            .detected_title
            .clone()
            .unwrap_or_else(|| clean_title_from_filename(&job.original_filename));

        let cands = tokio::time::timeout(
            std::time::Duration::from_secs(25),
            crate::scraper::search_media_candidates(
                &state.http,
                &settings,
                &system_id,
                &job.original_filename,
                &search_title,
            ),
        )
        .await
        .unwrap_or_default();

        preview_box = cands
            .iter()
            .find(|c| c.suggested_kind == "box")
            .or_else(|| cands.first())
            .map(|c| c.url.clone());
    }

    if let Ok(conn) = state.db.get() {
        let _ = conn.execute(
            "UPDATE import_jobs SET preview_box_art = COALESCE(?1, preview_box_art), updated_at = ?2 WHERE id = ?3",
            params![preview_box, Utc::now().to_rfc3339(), job_id],
        );
    }

    let sys_label = find_system(&system_id)
        .map(|s| s.name)
        .unwrap_or(&system_id);
    update_job_stage(
        &state.db,
        &job_id,
        "ready",
        75,
        &format!("Prêt pour {} — en attente de votre validation", sys_label),
    );
}

/// Automatically recover any import jobs that were interrupted by a server restart / deploy.
pub fn recover_interrupted_jobs(state: Arc<AppState>) {
    let stuck_jobs: Vec<(String, String, Option<String>, String)> = {
        let Ok(conn) = state.db.get() else {
            return;
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, status, detected_system, staged_path FROM import_jobs
             WHERE status IN ('queued', 'hashing', 'detecting', 'prescraping', 'moving', 'scraping', 'checking_ra')",
        ) else {
            return;
        };
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map(|iter| iter.filter_map(|x| x.ok()).collect())
            .unwrap_or_default()
    };

    let mark_failed = |job_id: &str, msg: &str| {
        if let Ok(conn) = state.db.get() {
            let _ = conn.execute(
                "UPDATE import_jobs SET status = 'failed', error = ?1, updated_at = ?2 WHERE id = ?3",
                params![msg, Utc::now().to_rfc3339(), job_id],
            );
        }
    };

    for (job_id, status, detected_system, staged_path) in stuck_jobs {
        let staged_exists = !staged_path.is_empty() && Path::new(&staged_path).exists();
        match status.as_str() {
            "prescraping" => {
                if let Some(sys_id) = detected_system {
                    info!("Recovering interrupted prescraping job {} ({})", job_id, sys_id);
                    let st = state.clone();
                    tokio::spawn(async move {
                        prescrape_and_mark_ready(st, job_id, sys_id).await;
                    });
                } else if staged_exists {
                    info!("Re-processing interrupted job {} from scratch", job_id);
                    let st = state.clone();
                    tokio::spawn(async move {
                        process_import_job(st, job_id, None, None).await;
                    });
                } else {
                    mark_failed(&job_id, "Interrompu par un redémarrage serveur (fichier temporaire absent)");
                }
            }
            "queued" | "hashing" | "detecting" => {
                if staged_exists {
                    info!("Recovering interrupted analysis job {} (was {})", job_id, status);
                    let st = state.clone();
                    tokio::spawn(async move {
                        process_import_job(st, job_id, detected_system, None).await;
                    });
                } else {
                    mark_failed(&job_id, "Interrompu par un redémarrage serveur (fichier temporaire absent)");
                }
            }
            "moving" | "scraping" | "checking_ra" => {
                if staged_exists && detected_system.is_some() {
                    update_job_stage(
                        &state.db,
                        &job_id,
                        "ready",
                        75,
                        "Import interrompu par un redémarrage — prêt à être revalidé",
                    );
                } else {
                    mark_failed(&job_id, "Import interrompu par un redémarrage serveur");
                }
            }
            _ => {}
        }
    }
}

async fn finalize_import_job(
    state: Arc<AppState>,
    job_id: String,
    system_id: String,
    custom_title: Option<String>,
) {
    let Some(job) = load_job(&state.db, &job_id) else {
        return;
    };

    let settings = match crate::db::get_settings(&state.db, &state.config.jwt_secret) {
        Ok(s) => s,
        Err(e) => {
            error!("Settings error: {}", e);
            return;
        }
    };

    // Classify Base Game vs Update vs DLC with exact detected system_id (including binary Switch TitleID)
    let sys_for_class = system_id.clone();
    let fname_for_class = job.original_filename.clone();
    let staged_for_class = PathBuf::from(&job.staged_path);
    let classification = tokio::task::spawn_blocking(move || {
        classify_rom_content_with_path(&sys_for_class, &fname_for_class, Some(&staged_for_class))
    })
    .await
    .unwrap_or_else(|_| classify_rom_content(&system_id, &job.original_filename));
    if let Ok(conn) = state.db.get() {
        let _ = conn.execute(
            "UPDATE import_jobs SET content_kind = ?1, title_id = ?2, version = ?3, updated_at = ?4 WHERE id = ?5",
            params![
                classification.kind.as_str(),
                classification.title_id,
                classification.version,
                Utc::now().to_rfc3339(),
                job_id
            ],
        );
    }

    // Step 3: Move file to ES-DE folder (Base in /<system>/, Updates in /<system>/_updates/, DLCs in /<system>/_dlc/)
    let dest_dir = match classification.kind {
        ContentKind::Base => PathBuf::from(&settings.roms_dir).join(&system_id),
        ContentKind::Update => PathBuf::from(&settings.roms_dir).join(&system_id).join("_updates"),
        ContentKind::Dlc => PathBuf::from(&settings.roms_dir).join(&system_id).join("_dlc"),
    };

    let dest_display = match classification.kind {
        ContentKind::Base => format!("{}/{}/", settings.roms_dir, system_id),
        ContentKind::Update => format!("{}/{}/_updates/", settings.roms_dir, system_id),
        ContentKind::Dlc => format!("{}/{}/_dlc/", settings.roms_dir, system_id),
    };

    update_job_stage(
        &state.db,
        &job_id,
        "moving",
        60,
        &format!("Déplacement vers {}...", dest_display),
    );

    if let Err(e) = fs::create_dir_all(&dest_dir) {
        if let Ok(conn) = state.db.get() {
            let _ = conn.execute(
                "UPDATE import_jobs SET status = 'failed', error = ?1, updated_at = ?2 WHERE id = ?3",
                params![format!("Impossible de créer le dossier ES-DE : {}", e), Utc::now().to_rfc3339(), job_id],
            );
        }
        return;
    }

    let dest_path = dest_dir.join(&job.original_filename);
    let staged_path = PathBuf::from(&job.staged_path);

    // Try rename first (fast same-fs), fallback to copy + remove (cross-device between /data and /roms!)
    let move_res = fs::rename(&staged_path, &dest_path).or_else(|_| {
        fs::copy(&staged_path, &dest_path)?;
        let _ = fs::remove_file(&staged_path);
        Ok::<(), std::io::Error>(())
    });

    if let Err(e) = move_res {
        if let Ok(conn) = state.db.get() {
            let _ = conn.execute(
                "UPDATE import_jobs SET status = 'failed', error = ?1, updated_at = ?2 WHERE id = ?3",
                params![format!("Erreur de déplacement du fichier : {}", e), Utc::now().to_rfc3339(), job_id],
            );
        }
        return;
    }

    // Clean staging parent dir
    if let Some(parent) = staged_path.parent() {
        if parent.starts_with(state.config.staging_dir()) {
            let _ = fs::remove_dir_all(parent);
        }
    }

    let dest_str = dest_path.to_string_lossy().to_string();
    let title = if classification.kind == ContentKind::Base {
        custom_title
            .filter(|t| !t.trim().is_empty())
            .or_else(|| job.detected_title.clone())
            .unwrap_or_else(|| clean_title_from_filename(&job.original_filename))
    } else {
        // For Updates/DLCs, always ensure extra markers ("Expansion Pass", "DLC", "Upd"...) are stripped
        let candidate = custom_title
            .filter(|t| !t.trim().is_empty())
            .map(|t| {
                let s = strip_extra_markers(&t);
                if s.is_empty() { t } else { s }
            });
        match candidate {
            Some(c) if !c.trim().is_empty() => c,
            _ => classification.clean_base_title.clone(),
        }
    };

    let now = Utc::now().to_rfc3339();

    // Branch A: Update or DLC -> attach to matching base game (or create base game shell)
    if classification.kind != ContentKind::Base {
        let (parent_game_id, parent_title, created_shell): (i64, String, bool) = {
            let conn = match state.db.get() {
                Ok(c) => c,
                Err(_) => return,
            };

            if let Some((pid, ptitle)) = find_matching_base_game(
                &conn,
                &system_id,
                classification.base_title_id.as_deref(),
                &title,
            ) {
                // Backfill parent game's title_id if it didn't have one yet (so subsequent DLCs match by TitleID!)
                if let Some(ref btid) = classification.base_title_id {
                    let _ = conn.execute(
                        "UPDATE games SET title_id = COALESCE(title_id, ?1) WHERE id = ?2",
                        params![btid, pid],
                    );
                }
                (pid, ptitle, false)
            } else {
                // Base game not imported yet: create parent game entry so the extra is immediately browsable,
                // and will seamlessly upgrade when the base ROM is imported later.
                let placeholder_path = format!("pending://{}/{}", system_id, Uuid::new_v4());
                if let Err(e) = conn.execute(
                    "INSERT INTO games (
                        system_id, filename, file_path, file_size, title, title_id, created_at, updated_at
                    ) VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?7)",
                    params![
                        system_id,
                        format!("{} (Jeu de base non importé)", title),
                        placeholder_path,
                        title,
                        classification.base_title_id,
                        now,
                        now
                    ],
                ) {
                    let _ = conn.execute(
                        "UPDATE import_jobs SET status = 'failed', error = ?1, updated_at = ?2 WHERE id = ?3",
                        params![format!("Erreur base de données : {}", e), now, job_id],
                    );
                    return;
                }
                (conn.last_insert_rowid(), title.clone(), true)
            }
        };

        // Insert or update game_extras record
        if let Ok(conn) = state.db.get() {
            let _ = conn.execute(
                "INSERT INTO game_extras (
                    game_id, kind, title, version, title_id, filename, file_path, file_size, crc32, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                ON CONFLICT(file_path) DO UPDATE SET
                    game_id = excluded.game_id,
                    kind = excluded.kind,
                    title = excluded.title,
                    version = excluded.version,
                    title_id = excluded.title_id,
                    file_size = excluded.file_size,
                    crc32 = excluded.crc32",
                params![
                    parent_game_id,
                    classification.kind.as_str(),
                    classification.extra_label,
                    classification.version,
                    classification.title_id,
                    job.original_filename,
                    dest_str,
                    job.file_size,
                    job.crc32,
                    now
                ],
            );
            let _ = conn.execute(
                "UPDATE import_jobs SET game_id = ?1, updated_at = ?2 WHERE id = ?3",
                params![parent_game_id, now, job_id],
            );
        }

        if created_shell && settings.auto_scrape_on_import {
            update_job_stage(
                &state.db,
                &job_id,
                "scraping",
                82,
                "Récupération de la fiche du jeu parent...",
            );
            let _ = scrape_game_and_save(
                &state.http,
                &state.db,
                &state.config.jwt_secret,
                &state.config.media_dir(),
                parent_game_id,
                Some(&parent_title),
            )
            .await;
        }

        let kind_fr = if classification.kind == ContentKind::Update {
            "Mise à jour"
        } else {
            "DLC"
        };
        update_job_stage(
            &state.db,
            &job_id,
            "completed",
            100,
            &format!("{} rattaché au jeu « {} »", kind_fr, parent_title),
        );
        return;
    }

    // Branch B: Base Game -> insert, update existing path, or upgrade a pending shell created by an earlier Update/DLC!
    let reg_lang = crate::region_detect::detect_region_and_languages(
        &system_id,
        &job.original_filename,
        Some(&dest_path),
    );
    let game_id: i64 = {
        let conn = match state.db.get() {
            Ok(c) => c,
            Err(_) => return,
        };
        let existing_by_path: Option<i64> = conn
            .query_row(
                "SELECT id FROM games WHERE file_path = ?1",
                params![dest_str],
                |r| r.get(0),
            )
            .ok();

        let existing_shell: Option<i64> = if existing_by_path.is_none() {
            find_matching_base_game(
                &conn,
                &system_id,
                classification.base_title_id.as_deref(),
                &title,
            )
            .and_then(|(gid, _)| {
                let fp: String = conn
                    .query_row("SELECT file_path FROM games WHERE id = ?1", params![gid], |r| r.get(0))
                    .ok()?;
                if fp.starts_with("pending://") {
                    Some(gid)
                } else {
                    None
                }
            })
        } else {
            None
        };

        let final_id = if let Some(id) = existing_by_path.or(existing_shell) {
            let _ = conn.execute(
                "UPDATE games SET system_id = ?1, filename = ?2, file_path = ?3, file_size = ?4, crc32 = ?5, md5 = ?6, sha1 = ?7, title = ?8, title_id = COALESCE(?9, title_id), region = COALESCE(region, ?10), languages = COALESCE(languages, ?11), updated_at = ?12 WHERE id = ?13",
                params![
                    system_id,
                    job.original_filename,
                    dest_str,
                    job.file_size,
                    job.crc32,
                    job.md5,
                    job.sha1,
                    title,
                    classification.base_title_id,
                    reg_lang.region,
                    reg_lang.languages,
                    now,
                    id
                ],
            );
            id
        } else {
            if let Err(e) = conn.execute(
                "INSERT INTO games (
                    system_id, filename, file_path, file_size,
                    crc32, md5, sha1, title, title_id, region, languages, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    system_id,
                    job.original_filename,
                    dest_str,
                    job.file_size,
                    job.crc32,
                    job.md5,
                    job.sha1,
                    title,
                    classification.base_title_id,
                    reg_lang.region,
                    reg_lang.languages,
                    now,
                    now
                ],
            ) {
                let _ = conn.execute(
                    "UPDATE import_jobs SET status = 'failed', error = ?1, updated_at = ?2 WHERE id = ?3",
                    params![format!("Erreur base de données : {}", e), now, job_id],
                );
                return;
            }
            conn.last_insert_rowid()
        };

        // Merge any remaining matching pending:// shells (e.g. from multiple extras imported before the base ROM)
        let effective_tid: Option<String> = conn
            .query_row(
                "SELECT title_id FROM games WHERE id = ?1",
                params![final_id],
                |r| r.get(0),
            )
            .ok()
            .flatten()
            .or_else(|| classification.base_title_id.clone());
        let media_dir = state.config.media_dir();
        consolidate_pending_shells_for_game(
            &conn,
            &system_id,
            final_id,
            effective_tid.as_deref(),
            &title,
            &job.original_filename,
            Some(&media_dir),
        );

        final_id
    };

    if let Ok(conn) = state.db.get() {
        let _ = conn.execute(
            "UPDATE import_jobs SET game_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![game_id, Utc::now().to_rfc3339(), job_id],
        );
    }

    // Step 4: ScreenScraper / Libretro Thumbnails
    if settings.auto_scrape_on_import {
        update_job_stage(
            &state.db,
            &job_id,
            "scraping",
            76,
            "Scraping des métadonnées et jaquettes via ScreenScraper...",
        );
        match scrape_game_and_save(
            &state.http,
            &state.db,
            &state.config.jwt_secret,
            &state.config.media_dir(),
            game_id,
            None,
        )
        .await
        {
            Ok(true) => {
                update_job_stage(
                    &state.db,
                    &job_id,
                    "scraping",
                    85,
                    "Métadonnées et jaquettes téléchargées !",
                );
            }
            Ok(false) => {
                update_job_stage(
                    &state.db,
                    &job_id,
                    "scraping",
                    85,
                    "Aucun résultat trouvé sur ScreenScraper (métadonnées locales conservées)",
                );
            }
            Err(e) => {
                update_job_stage(
                    &state.db,
                    &job_id,
                    "scraping",
                    85,
                    &format!("ScreenScraper ignoré : {}", e),
                );
            }
        }
    }

    // Step 5: RetroAchievements
    if settings.auto_ra_on_import && has_ra_creds(&settings) {
        update_job_stage(
            &state.db,
            &job_id,
            "checking_ra",
            92,
            "Vérification des RetroAchievements...",
        );
        let _ = check_game_retroachievements(&state.http, &state.db, &state.config.jwt_secret, game_id).await;
    }

    // Done!
    update_job_stage(
        &state.db,
        &job_id,
        "completed",
        100,
        &format!("Importé avec succès dans {}/", system_id),
    );
}
