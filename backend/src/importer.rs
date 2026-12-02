use axum::{
    body::Bytes,
    extract::{Multipart, Path as AxumPath, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, NaiveDateTime, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tracing::{error, info, warn};
use uuid::Uuid;
use walkdir::WalkDir;

use crate::audit::log_event;
use crate::auth::AuthUser;
use crate::content_kind::{
    classify_rom_content, classify_rom_content_with_path, consolidate_pending_shells_for_game,
    find_matching_base_game, strip_extra_markers, ContentKind,
};
use crate::db::DbPool;
use crate::models::{DetectionCandidate, ImportJob};
use crate::retroachievements::check_game_retroachievements;
use crate::security::resolve_any_ra_api_key;
use crate::scanner::{
    compute_content_fingerprint, compute_file_hashes, compute_full_file_crc32, is_archive_path,
    ContentFingerprint, FULL_HASH_MAX_BYTES,
};
use crate::scraper::{
    has_screenscraper_creds, has_screenscraper_dev_creds, lookup_hasheous_by_hash,
    query_screenscraper_by_rom, scrape_game_and_save,
};
use crate::systems::{
    clean_title_from_filename, detect_system_local, find_system, inspect_archive_checked,
};
use crate::AppState;

static DEDUP_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn dedup_lock() -> &'static Mutex<()> {
    DEDUP_LOCK.get_or_init(|| Mutex::new(()))
}

#[derive(Debug, Clone)]
pub struct DuplicateMatch {
    pub existing_game_id: Option<i64>,
    pub message: String,
}

pub struct DuplicateCheckInput<'a> {
    pub current_job_id: &'a str,
    pub staged_path: &'a Path,
    pub original_filename: &'a str,
    pub file_size: i64,
    pub crc32: Option<&'a str>,
    pub md5: Option<&'a str>,
    pub sha1: Option<&'a str>,
    pub content_fp: Option<&'a ContentFingerprint>,
    pub system_id: Option<&'a str>,
    pub content_kind: Option<&'a str>,
    pub title_id: Option<&'a str>,
    pub version: Option<&'a str>,
    pub roms_dir: Option<&'a str>,
}

pub fn normalize_version_for_dedup(v: Option<&str>) -> Option<String> {
    let raw = v?.trim();
    if raw.is_empty() {
        return None;
    }
    let mut s = raw
        .trim_matches(&['[', ']', '(', ')', ' '][..])
        .to_ascii_lowercase();
    for prefix in ["update ", "upd ", "patch ", "tu"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim().to_string();
        }
    }
    if let Some(rest) = s.strip_prefix('v') {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '.') {
            s = rest.to_string();
        }
    }
    let cleaned = s.trim().to_string();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn is_existing_file_active(roms_dir: Option<&str>, file_path: &str) -> bool {
    if file_path.starts_with("pending://") {
        return false;
    }
    if let Some(rdir) = roms_dir {
        if Path::new(rdir).exists() && !Path::new(file_path).exists() {
            return false;
        }
    }
    true
}

fn mark_job_duplicate_and_cleanup(
    state: &AppState,
    job_id: &str,
    staged_path: &str,
    existing_game_id: Option<i64>,
    dup_msg: &str,
) {
    let freed = cleanup_job_staging(&state.config.staging_dir(), staged_path);
    if freed > 0 {
        info!(
            "Cleaned up {} bytes from staging for duplicate job {}",
            freed, job_id
        );
    }
    if let Ok(conn) = state.db.get() {
        let _ = conn.execute(
            "UPDATE import_jobs
             SET status = 'failed',
                 error = ?1,
                 stage_detail = 'Doublon rejeté — fichier temporaire purgé de la zone tampon',
                 game_id = COALESCE(?2, game_id),
                 updated_at = ?3
             WHERE id = ?4",
            params![dup_msg, existing_game_id, Utc::now().to_rfc3339(), job_id],
        );
    }
}

fn format_extra_kind_fr(kind: &str) -> &'static str {
    if kind.eq_ignore_ascii_case("update") {
        "la mise à jour"
    } else {
        "le DLC"
    }
}

/// Multi-layer infallible duplicate detection for Base ROMs, Updates, and DLCs:
/// 1. Canonical content fingerprint (handles renames, `.zip` <-> `.7z` <-> `.rar` <-> uncompressed, multi-file sets, sidecar junk, and >512 MiB cross-format exact size checks)
/// 2. Outer binary hashes (MD5 / SHA1 / CRC32 + size)
/// 3. Semantic TitleID (+ version for Updates/DLCs) matching (handles `.nsp` <-> `.nsz` <-> `.xci`)
/// 4. Exact destination path in ES-DE library
/// 5. Active import queue deduplication (same batch or pending ready/manual jobs)
pub fn find_duplicate_match(
    pool: &DbPool,
    input: &DuplicateCheckInput<'_>,
) -> Option<DuplicateMatch> {
    let Ok(conn) = pool.get() else {
        return None;
    };

    // --- LAYER 1: Canonical content_fingerprint against games & game_extras ---
    if let Some(cfp) = input.content_fp {
        // 1a. Direct content_fingerprint match on games
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, system_id, title, filename, file_path FROM games
             WHERE content_fingerprint = ?1 AND file_path NOT LIKE 'pending://%'",
        ) {
            if let Ok(rows) = stmt.query_map(params![cfp.fingerprint], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            }) {
                for (gid, sys, title, fname, fpath) in rows.flatten() {
                    if is_existing_file_active(input.roms_dir, &fpath) {
                        let hash_note = cfp
                            .inner_crc32
                            .as_deref()
                            .map(|c| format!(" (CRC32 interne {})", c))
                            .unwrap_or_default();
                        return Some(DuplicateMatch {
                            existing_game_id: Some(gid),
                            message: format!(
                                "Doublon détecté : contenu identique{} au jeu « {} » ({}) déjà présent dans {}/ — fichier supprimé de la zone tampon",
                                hash_note, title, fname, sys
                            ),
                        });
                    }
                }
            }
        }

        // 1b. Direct content_fingerprint match on game_extras (Updates & DLCs)
        if let Ok(mut stmt) = conn.prepare(
            "SELECT e.game_id, g.system_id, g.title, e.kind, e.title, e.filename, e.file_path
             FROM game_extras e
             JOIN games g ON g.id = e.game_id
             WHERE e.content_fingerprint = ?1",
        ) {
            if let Ok(rows) = stmt.query_map(params![cfp.fingerprint], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            }) {
                for (gid, _sys, gtitle, kind, etitle, efname, epath) in rows.flatten() {
                    if is_existing_file_active(input.roms_dir, &epath) {
                        let hash_note = cfp
                            .inner_crc32
                            .as_deref()
                            .map(|c| format!(" (CRC32 interne {})", c))
                            .unwrap_or_default();
                        return Some(DuplicateMatch {
                            existing_game_id: Some(gid),
                            message: format!(
                                "Doublon détecté : contenu identique{} à {} « {} » ({}) déjà rattaché(e) au jeu « {} » — fichier supprimé de la zone tampon",
                                hash_note,
                                format_extra_kind_fr(&kind),
                                etitle,
                                efname,
                                gtitle
                            ),
                        });
                    }
                }
            }
        }

        // 1c. Cross-format >512 MiB exact size verification:
        // Case A: Incoming archive has exact rom:<size>:<crc>, DB has uncompressed `large:...` with same file_size
        if cfp.fingerprint.starts_with("rom:")
            && cfp.inner_size > FULL_HASH_MAX_BYTES as i64
            && cfp.inner_crc32.is_some()
        {
            let target_crc = cfp.inner_crc32.as_deref().unwrap_or("");
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, system_id, title, filename, file_path FROM games
                 WHERE file_size = ?1 AND content_fingerprint LIKE 'large:%' AND file_path NOT LIKE 'pending://%'",
            ) {
                if let Ok(rows) = stmt.query_map(params![cfp.inner_size], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                }) {
                    for (gid, sys, title, fname, fpath) in rows.flatten() {
                        if Path::new(&fpath).is_file() {
                            if let Ok(full_crc) = compute_full_file_crc32(Path::new(&fpath)) {
                                let upgraded = format!("rom:{}:{}", cfp.inner_size, full_crc);
                                let _ = conn.execute(
                                    "UPDATE games SET content_fingerprint = ?1 WHERE id = ?2",
                                    params![upgraded, gid],
                                );
                                if full_crc.eq_ignore_ascii_case(target_crc) {
                                    return Some(DuplicateMatch {
                                        existing_game_id: Some(gid),
                                        message: format!(
                                            "Doublon détecté : contenu identique (CRC32 {}) au jeu « {} » ({}) déjà présent dans {}/ — fichier supprimé de la zone tampon",
                                            full_crc, title, fname, sys
                                        ),
                                    });
                                }
                            }
                        }
                    }
                }
            }
            if let Ok(mut stmt) = conn.prepare(
                "SELECT e.id, e.game_id, g.title, e.kind, e.title, e.filename, e.file_path
                 FROM game_extras e JOIN games g ON g.id = e.game_id
                 WHERE e.file_size = ?1 AND e.content_fingerprint LIKE 'large:%'",
            ) {
                if let Ok(rows) = stmt.query_map(params![cfp.inner_size], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                }) {
                    for (eid, gid, gtitle, kind, etitle, efname, epath) in rows.flatten() {
                        if Path::new(&epath).is_file() {
                            if let Ok(full_crc) = compute_full_file_crc32(Path::new(&epath)) {
                                let upgraded = format!("rom:{}:{}", cfp.inner_size, full_crc);
                                let _ = conn.execute(
                                    "UPDATE game_extras SET content_fingerprint = ?1 WHERE id = ?2",
                                    params![upgraded, eid],
                                );
                                if full_crc.eq_ignore_ascii_case(target_crc) {
                                    return Some(DuplicateMatch {
                                        existing_game_id: Some(gid),
                                        message: format!(
                                            "Doublon détecté : contenu identique (CRC32 {}) à {} « {} » ({}) déjà rattaché(e) à « {} » — fichier supprimé de la zone tampon",
                                            full_crc, format_extra_kind_fr(&kind), etitle, efname, gtitle
                                        ),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // Case B: Incoming uncompressed >512 MiB file (`large:...`), DB has a compressed archive with exact matching `inner_size`
        if cfp.fingerprint.starts_with("large:") && input.staged_path.is_file() {
            let has_game_cand: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM games WHERE inner_size = ?1 AND content_fingerprint LIKE 'rom:%' AND file_path NOT LIKE 'pending://%')",
                    params![cfp.inner_size],
                    |r| r.get(0),
                )
                .unwrap_or(false);
            let has_extra_cand: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM game_extras WHERE inner_size = ?1 AND content_fingerprint LIKE 'rom:%')",
                    params![cfp.inner_size],
                    |r| r.get(0),
                )
                .unwrap_or(false);
            if has_game_cand || has_extra_cand {
                if let Ok(full_crc) = compute_full_file_crc32(input.staged_path) {
                    let exact_fp = format!("rom:{}:{}", cfp.inner_size, full_crc);
                    if let Ok((gid, sys, title, fname, fpath)) = conn.query_row(
                        "SELECT id, system_id, title, filename, file_path FROM games WHERE content_fingerprint = ?1 AND file_path NOT LIKE 'pending://%' LIMIT 1",
                        params![exact_fp],
                        |r| {
                            Ok((
                                r.get::<_, i64>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, String>(2)?,
                                r.get::<_, String>(3)?,
                                r.get::<_, String>(4)?,
                            ))
                        },
                    ) {
                        if is_existing_file_active(input.roms_dir, &fpath) {
                            return Some(DuplicateMatch {
                                existing_game_id: Some(gid),
                                message: format!(
                                    "Doublon détecté : contenu identique (CRC32 {}) au jeu « {} » ({}) déjà présent dans {}/ — fichier supprimé de la zone tampon",
                                    full_crc, title, fname, sys
                                ),
                            });
                        }
                    }
                    if let Ok((gid, gtitle, kind, etitle, efname, epath)) = conn.query_row(
                        "SELECT e.game_id, g.title, e.kind, e.title, e.filename, e.file_path FROM game_extras e JOIN games g ON g.id = e.game_id WHERE e.content_fingerprint = ?1 LIMIT 1",
                        params![exact_fp],
                        |r| {
                            Ok((
                                r.get::<_, i64>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, String>(2)?,
                                r.get::<_, String>(3)?,
                                r.get::<_, String>(4)?,
                                r.get::<_, String>(5)?,
                            ))
                        },
                    ) {
                        if is_existing_file_active(input.roms_dir, &epath) {
                            return Some(DuplicateMatch {
                                existing_game_id: Some(gid),
                                message: format!(
                                    "Doublon détecté : contenu identique (CRC32 {}) à {} « {} » ({}) déjà rattaché(e) à « {} » — fichier supprimé de la zone tampon",
                                    full_crc, format_extra_kind_fr(&kind), etitle, efname, gtitle
                                ),
                            });
                        }
                    }
                }
            }
        }

        // 1d. Lazy fallback for legacy DB rows whose content_fingerprint is still NULL
        if let Some(ref icrc) = cfp.inner_crc32 {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, system_id, title, filename, file_path FROM games
                 WHERE content_fingerprint IS NULL AND UPPER(crc32) = UPPER(?1) AND file_size = ?2 AND file_path NOT LIKE 'pending://%'",
            ) {
                if let Ok(rows) = stmt.query_map(params![icrc, cfp.inner_size], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                }) {
                    for (gid, sys, title, fname, fpath) in rows.flatten() {
                        if !is_archive_path(Path::new(&fpath))
                            && is_existing_file_active(input.roms_dir, &fpath)
                        {
                            let _ = conn.execute(
                                "UPDATE games SET content_fingerprint = ?1, inner_size = ?2 WHERE id = ?3",
                                params![cfp.fingerprint, cfp.inner_size, gid],
                            );
                            return Some(DuplicateMatch {
                                existing_game_id: Some(gid),
                                message: format!(
                                    "Doublon détecté : contenu identique (CRC32 {}) au jeu « {} » ({}) déjà présent dans {}/ — fichier supprimé de la zone tampon",
                                    icrc, title, fname, sys
                                ),
                            });
                        }
                    }
                }
            }
        }

        // Lazy-inspect any un-fingerprinted archive rows on the same system so even pre-upgrade archives are caught immediately
        if let Some(sys) = input.system_id {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, title, filename, file_path FROM games
                 WHERE system_id = ?1 AND content_fingerprint IS NULL AND file_path NOT LIKE 'pending://%'",
            ) {
                if let Ok(rows) = stmt.query_map(params![sys], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                }) {
                    for (gid, title, fname, fpath) in rows.flatten() {
                        let p = Path::new(&fpath);
                        if p.is_file() {
                            if let Some(existing_cfp) = compute_content_fingerprint(p, None) {
                                let _ = conn.execute(
                                    "UPDATE games SET content_fingerprint = ?1, inner_size = ?2 WHERE id = ?3",
                                    params![existing_cfp.fingerprint, existing_cfp.inner_size, gid],
                                );
                                if existing_cfp.fingerprint == cfp.fingerprint {
                                    return Some(DuplicateMatch {
                                        existing_game_id: Some(gid),
                                        message: format!(
                                            "Doublon détecté : contenu identique au jeu « {} » ({}) déjà présent dans {}/ — fichier supprimé de la zone tampon",
                                            title, fname, sys
                                        ),
                                    });
                                }
                            }
                        }
                    }
                }
            }
            if let Ok(mut stmt) = conn.prepare(
                "SELECT e.id, e.game_id, g.title, e.kind, e.title, e.filename, e.file_path
                 FROM game_extras e JOIN games g ON g.id = e.game_id
                 WHERE g.system_id = ?1 AND e.content_fingerprint IS NULL",
            ) {
                if let Ok(rows) = stmt.query_map(params![sys], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                }) {
                    for (eid, gid, gtitle, kind, etitle, efname, epath) in rows.flatten() {
                        let p = Path::new(&epath);
                        if p.is_file() {
                            if let Some(existing_cfp) = compute_content_fingerprint(p, None) {
                                let _ = conn.execute(
                                    "UPDATE game_extras SET content_fingerprint = ?1, inner_size = ?2 WHERE id = ?3",
                                    params![existing_cfp.fingerprint, existing_cfp.inner_size, eid],
                                );
                                if existing_cfp.fingerprint == cfp.fingerprint {
                                    return Some(DuplicateMatch {
                                        existing_game_id: Some(gid),
                                        message: format!(
                                            "Doublon détecté : contenu identique à {} « {} » ({}) déjà rattaché(e) à « {} » — fichier supprimé de la zone tampon",
                                            format_extra_kind_fr(&kind), etitle, efname, gtitle
                                        ),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // --- LAYER 2: Outer binary hashes (MD5 / SHA1 / CRC32 + file_size) ---
    if let Some(md5) = input.md5.filter(|s| !s.is_empty()) {
        if let Ok((gid, sys, title, fname, fpath)) = conn.query_row(
            "SELECT id, system_id, title, filename, file_path FROM games
             WHERE md5 = ?1 AND file_size = ?2 AND file_path NOT LIKE 'pending://%' LIMIT 1",
            params![md5, input.file_size],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        ) {
            if is_existing_file_active(input.roms_dir, &fpath) {
                return Some(DuplicateMatch {
                    existing_game_id: Some(gid),
                    message: format!(
                        "Doublon détecté : fichier binaire identique (MD5) au jeu « {} » ({}) déjà présent dans {}/ — fichier supprimé de la zone tampon",
                        title, fname, sys
                    ),
                });
            }
        }
    }
    if let Some(sha1) = input.sha1.filter(|s| !s.is_empty()) {
        if let Ok((gid, sys, title, fname, fpath)) = conn.query_row(
            "SELECT id, system_id, title, filename, file_path FROM games
             WHERE sha1 = ?1 AND file_size = ?2 AND file_path NOT LIKE 'pending://%' LIMIT 1",
            params![sha1, input.file_size],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        ) {
            if is_existing_file_active(input.roms_dir, &fpath) {
                return Some(DuplicateMatch {
                    existing_game_id: Some(gid),
                    message: format!(
                        "Doublon détecté : fichier binaire identique (SHA1) au jeu « {} » ({}) déjà présent dans {}/ — fichier supprimé de la zone tampon",
                        title, fname, sys
                    ),
                });
            }
        }
    }
    if input.file_size <= FULL_HASH_MAX_BYTES as i64 {
        if let Some(crc) = input.crc32.filter(|s| !s.is_empty()) {
            if let Ok((gid, sys, title, fname, fpath)) = conn.query_row(
                "SELECT id, system_id, title, filename, file_path FROM games
                 WHERE UPPER(crc32) = UPPER(?1) AND file_size = ?2 AND file_path NOT LIKE 'pending://%' LIMIT 1",
                params![crc, input.file_size],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                },
            ) {
                if is_existing_file_active(input.roms_dir, &fpath) {
                    return Some(DuplicateMatch {
                        existing_game_id: Some(gid),
                        message: format!(
                            "Doublon détecté : fichier identique (CRC32 {}) au jeu « {} » ({}) déjà présent dans {}/ — fichier supprimé de la zone tampon",
                            crc, title, fname, sys
                        ),
                    });
                }
            }
            if let Ok((gid, gtitle, kind, etitle, efname, epath)) = conn.query_row(
                "SELECT e.game_id, g.title, e.kind, e.title, e.filename, e.file_path
                 FROM game_extras e JOIN games g ON g.id = e.game_id
                 WHERE UPPER(e.crc32) = UPPER(?1) AND e.file_size = ?2 LIMIT 1",
                params![crc, input.file_size],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                },
            ) {
                if is_existing_file_active(input.roms_dir, &epath) {
                    return Some(DuplicateMatch {
                        existing_game_id: Some(gid),
                        message: format!(
                            "Doublon détecté : fichier identique (CRC32 {}) à {} « {} » ({}) déjà rattaché(e) à « {} » — fichier supprimé de la zone tampon",
                            crc, format_extra_kind_fr(&kind), etitle, efname, gtitle
                        ),
                    });
                }
            }
        }
    }

    // --- LAYER 3: Semantic TitleID (+ Version) match (catches .nsp <-> .nsz <-> .xci & repacks) ---
    if let Some(tid) = input.title_id.filter(|t| !t.trim().is_empty()) {
        let kind = input.content_kind.unwrap_or("base");
        if kind == "base" {
            if let Some(sys) = input.system_id {
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT id, title, filename, file_path FROM games
                     WHERE system_id = ?1 AND UPPER(title_id) = UPPER(?2) AND file_path NOT LIKE 'pending://%'",
                ) {
                    if let Ok(rows) = stmt.query_map(params![sys, tid], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                        ))
                    }) {
                        for (gid, title, fname, fpath) in rows.flatten() {
                            if is_existing_file_active(input.roms_dir, &fpath) {
                                return Some(DuplicateMatch {
                                    existing_game_id: Some(gid),
                                    message: format!(
                                        "Doublon détecté : le jeu « {} » (TitleID {}, fichier {}) est déjà présent dans {}/ — fichier supprimé de la zone tampon",
                                        title, tid, fname, sys
                                    ),
                                });
                            }
                        }
                    }
                }
            }
        } else if kind == "dlc" {
            let norm_in = normalize_version_for_dedup(input.version);
            if let Ok(mut stmt) = conn.prepare(
                "SELECT e.game_id, g.system_id, g.title, e.title, e.version, e.filename, e.file_path
                 FROM game_extras e JOIN games g ON g.id = e.game_id
                 WHERE e.kind = 'dlc' AND UPPER(e.title_id) = UPPER(?1)",
            ) {
                if let Ok(rows) = stmt.query_map(params![tid], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                }) {
                    for (gid, sys, gtitle, etitle, ever, efname, epath) in rows.flatten() {
                        if input.system_id.is_some_and(|s| !s.eq_ignore_ascii_case(&sys)) {
                            continue;
                        }
                        if !is_existing_file_active(input.roms_dir, &epath) {
                            continue;
                        }
                        let norm_ex = normalize_version_for_dedup(ever.as_deref());
                        let versions_conflict = match (&norm_in, &norm_ex) {
                            (Some(a), Some(b)) => a == b,
                            _ => true,
                        };
                        if versions_conflict {
                            return Some(DuplicateMatch {
                                existing_game_id: Some(gid),
                                message: format!(
                                    "Doublon détecté : le DLC « {} » (TitleID {}, fichier {}) est déjà rattaché au jeu « {} » — fichier supprimé de la zone tampon",
                                    etitle, tid, efname, gtitle
                                ),
                            });
                        }
                    }
                }
            }
        } else if kind == "update" {
            let norm_in = normalize_version_for_dedup(input.version);
            if let Ok(mut stmt) = conn.prepare(
                "SELECT e.game_id, g.system_id, g.title, e.title, e.version, e.filename, e.file_path, e.file_size
                 FROM game_extras e JOIN games g ON g.id = e.game_id
                 WHERE e.kind = 'update' AND UPPER(e.title_id) = UPPER(?1)",
            ) {
                if let Ok(rows) = stmt.query_map(params![tid], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, i64>(7)?,
                    ))
                }) {
                    for (gid, sys, gtitle, _etitle, ever, efname, epath, esize) in rows.flatten() {
                        if input.system_id.is_some_and(|s| !s.eq_ignore_ascii_case(&sys)) {
                            continue;
                        }
                        if !is_existing_file_active(input.roms_dir, &epath) {
                            continue;
                        }
                        let norm_ex = normalize_version_for_dedup(ever.as_deref());
                        let is_same_update = match (&norm_in, &norm_ex) {
                            (Some(a), Some(b)) => a == b,
                            (None, None) => esize == input.file_size,
                            _ => false,
                        };
                        if is_same_update {
                            let ver_lbl = input
                                .version
                                .or(ever.as_deref())
                                .map(|v| format!(" {}", v))
                                .unwrap_or_default();
                            return Some(DuplicateMatch {
                                existing_game_id: Some(gid),
                                message: format!(
                                    "Doublon détecté : la mise à jour{} (TitleID {}, fichier {}) est déjà installée pour « {} » — fichier supprimé de la zone tampon",
                                    ver_lbl, tid, efname, gtitle
                                ),
                            });
                        }
                    }
                }
            }
        }
    }

    // --- LAYER 4: Exact destination file path in ES-DE library ---
    if let (Some(sys), Some(rdir)) = (input.system_id, input.roms_dir) {
        let kind = input.content_kind.unwrap_or("base");
        let dest_path = match kind {
            "update" => PathBuf::from(rdir).join(sys).join("_updates").join(input.original_filename),
            "dlc" => PathBuf::from(rdir).join(sys).join("_dlc").join(input.original_filename),
            _ => PathBuf::from(rdir).join(sys).join(input.original_filename),
        };
        let dest_str = dest_path.to_string_lossy().to_string();
        if kind == "base" {
            if let Ok((gid, title)) = conn.query_row(
                "SELECT id, title FROM games WHERE file_path = ?1 AND file_path NOT LIKE 'pending://%' LIMIT 1",
                params![dest_str],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            ) {
                if is_existing_file_active(input.roms_dir, &dest_str) {
                    return Some(DuplicateMatch {
                        existing_game_id: Some(gid),
                        message: format!(
                            "Doublon détecté : le fichier « {} » existe déjà dans {}/ (jeu « {} ») — fichier supprimé de la zone tampon",
                            input.original_filename, sys, title
                        ),
                    });
                }
            }
        } else if let Ok((gid, gtitle)) = conn.query_row(
            "SELECT e.game_id, g.title FROM game_extras e JOIN games g ON g.id = e.game_id WHERE e.file_path = ?1 LIMIT 1",
            params![dest_str],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        ) {
            if is_existing_file_active(input.roms_dir, &dest_str) {
                return Some(DuplicateMatch {
                    existing_game_id: Some(gid),
                    message: format!(
                        "Doublon détecté : le fichier « {} » existe déjà pour « {} » — fichier supprimé de la zone tampon",
                        input.original_filename, gtitle
                    ),
                });
            }
        }
    }

    // --- LAYER 5: Active import queue deduplication (same batch or pending ready/manual jobs) ---
    if let Some(cfp) = input.content_fp {
        if let Ok(other_fname) = conn.query_row(
            "SELECT original_filename FROM import_jobs
             WHERE id != ?1
               AND content_fingerprint = ?2
               AND status IN ('queued', 'hashing', 'detecting', 'prescraping', 'needs_manual', 'ready', 'moving', 'scraping', 'checking_ra')
             LIMIT 1",
            params![input.current_job_id, cfp.fingerprint],
            |r| r.get::<_, String>(0),
        ) {
            return Some(DuplicateMatch {
                existing_game_id: None,
                message: format!(
                    "Doublon détecté dans la file d'importation : contenu identique à « {} » déjà en attente de validation — fichier supprimé de la zone tampon",
                    other_fname
                ),
            });
        }
    }
    if let Some(tid) = input.title_id.filter(|t| !t.trim().is_empty()) {
        let kind = input.content_kind.unwrap_or("base");
        let norm_in = normalize_version_for_dedup(input.version);
        if let Ok(mut stmt) = conn.prepare(
            "SELECT original_filename, version FROM import_jobs
             WHERE id != ?1
               AND COALESCE(content_kind, 'base') = ?2
               AND UPPER(title_id) = UPPER(?3)
               AND status IN ('queued', 'hashing', 'detecting', 'prescraping', 'needs_manual', 'ready', 'moving', 'scraping', 'checking_ra')",
        ) {
            if let Ok(rows) = stmt.query_map(params![input.current_job_id, kind, tid], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            }) {
                for (other_fname, other_ver) in rows.flatten() {
                    let norm_other = normalize_version_for_dedup(other_ver.as_deref());
                    let matches = match kind {
                        "base" => true,
                        "dlc" => match (&norm_in, &norm_other) {
                            (Some(a), Some(b)) => a == b,
                            _ => true,
                        },
                        "update" => match (&norm_in, &norm_other) {
                            (Some(a), Some(b)) => a == b,
                            _ => false,
                        },
                        _ => false,
                    };
                    if matches {
                        return Some(DuplicateMatch {
                            existing_game_id: None,
                            message: format!(
                                "Doublon détecté dans la file d'importation : même TitleID {} que « {} » déjà en attente — fichier supprimé de la zone tampon",
                                tid, other_fname
                            ),
                        });
                    }
                }
            }
        }
    }

    None
}

pub const DEFAULT_MAX_UPLOAD_IDLE_SECS: i64 = 900; // 15 minutes

const ACTIVE_STAGING_STATUSES: &[&str] = &[
    "uploading",
    "queued",
    "hashing",
    "detecting",
    "prescraping",
    "needs_manual",
    "ready",
    "moving",
    "scraping",
    "checking_ra",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagingStatus {
    pub files_count: usize,
    pub total_bytes: u64,
    pub stale_uploads_count: usize,
    pub orphan_dirs_count: usize,
    pub orphan_bytes: u64,
    pub failed_with_staging_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagingCleanupReport {
    pub freed_bytes: u64,
    pub cleaned_jobs: usize,
    pub removed_orphan_dirs: usize,
    pub status: StagingStatus,
}

#[derive(Debug)]
pub enum ChunkWriteError {
    OffsetMismatch { expected_max: u64, got: u64 },
    ExceedsFileSize { max_size: u64, got: u64 },
    Io(std::io::Error),
}

/// Validates that `job_id` is a strict UUID and resolves its staging directory strictly inside `staging_root`.
pub fn safe_staging_job_dir(staging_root: &Path, job_id: &str) -> Result<PathBuf, &'static str> {
    let parsed = Uuid::parse_str(job_id.trim()).map_err(|_| "Identifiant de job invalide")?;
    let canonical_id = parsed.to_string();
    let job_dir = staging_root.join(&canonical_id);

    if job_dir.exists() {
        let canon_root = fs::canonicalize(staging_root)
            .map_err(|_| "Dossier staging introuvable")?;
        let canon_job = fs::canonicalize(&job_dir)
            .map_err(|_| "Dossier de job introuvable")?;
        if !canon_job.starts_with(&canon_root) || canon_job == canon_root {
            return Err("Chemin de job hors de la zone tampon");
        }
        return Ok(canon_job);
    }

    if !job_dir.starts_with(staging_root) || job_dir == staging_root {
        return Err("Chemin de job hors de la zone tampon");
    }

    Ok(job_dir)
}

impl From<std::io::Error> for ChunkWriteError {
    fn from(err: std::io::Error) -> Self {
        ChunkWriteError::Io(err)
    }
}

fn dir_stats(path: &Path) -> (usize, u64) {
    if !path.exists() {
        return (0, 0);
    }
    if path.is_file() {
        let len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        return (1, len);
    }
    let mut files = 0usize;
    let mut bytes = 0u64;
    for entry in WalkDir::new(path).into_iter().flatten() {
        if entry.file_type().is_file() {
            files += 1;
            bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    (files, bytes)
}

fn entry_age_secs(path: &Path) -> i64 {
    let mut newest = fs::metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH);
    if path.is_dir() {
        for entry in WalkDir::new(path).into_iter().flatten() {
            if let Some(m) = entry.metadata().ok().and_then(|md| md.modified().ok()) {
                if m > newest {
                    newest = m;
                }
            }
        }
    }
    SystemTime::now()
        .duration_since(newest)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn cleanup_job_staging_inner(staging_root: &Path, staged_path: &str) -> (bool, u64) {
    if staged_path.trim().is_empty() {
        return (false, 0);
    }
    let staged = Path::new(staged_path);
    let Some(parent) = staged.parent() else {
        return (false, 0);
    };
    if !parent.starts_with(staging_root) || parent == staging_root {
        return (false, 0);
    }
    if !parent.exists() {
        return (false, 0);
    }
    let (_, bytes) = dir_stats(parent);
    match fs::remove_dir_all(parent) {
        Ok(()) => (true, bytes),
        Err(e) => {
            warn!(
                "Failed to remove staging directory {:?}: {}",
                parent, e
            );
            (false, 0)
        }
    }
}

/// Safely removes the staging subdirectory containing `staged_path` (only if inside `staging_root`),
/// returning the number of bytes freed.
pub fn cleanup_job_staging(staging_root: &Path, staged_path: &str) -> u64 {
    cleanup_job_staging_inner(staging_root, staged_path).1
}

fn is_no_space_error(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::StorageFull
        || err.raw_os_error() == Some(28)
        || err.to_string().to_lowercase().contains("no space left")
}

fn mark_job_failed_and_cleanup(
    state: &AppState,
    job_id: &str,
    staged_path: &str,
    error_msg: &str,
) {
    let freed = cleanup_job_staging(&state.config.staging_dir(), staged_path);
    if freed > 0 {
        info!(
            "Cleaned up {} bytes from staging for failed job {}",
            freed, job_id
        );
    }
    if let Ok(conn) = state.db.get() {
        let _ = conn.execute(
            "UPDATE import_jobs
             SET status = 'failed',
                 error = ?1,
                 stage_detail = 'Échec — fichier temporaire purgé de la zone tampon',
                 updated_at = ?2
             WHERE id = ?3",
            params![error_msg, Utc::now().to_rfc3339(), job_id],
        );
    }
}

/// Validates that an uncompressed Nintendo Switch `.nsp`/`.nsz` package starts with the `PFS0` magic header.
pub fn validate_nsp_header(path: &Path) -> Result<(), String> {
    let mut f = fs::File::open(path)
        .map_err(|e| format!("Impossible d'ouvrir le fichier NSP/NSZ : {}", e))?;
    let mut magic = [0u8; 4];
    match f.read_exact(&mut magic) {
        Ok(()) if &magic == b"PFS0" => Ok(()),
        Ok(_) => Err("En-tête binaire PFS0 invalide (fichier NSP/NSZ corrompu ou format incorrect)".to_string()),
        Err(_) => Err("Fichier NSP/NSZ trop court ou tronqué (en-tête PFS0 absent)".to_string()),
    }
}

/// Writes a chunk idempotently at `offset` (when provided) so network retries never duplicate or truncate bytes.
pub async fn write_chunk_at_offset(
    path: &Path,
    data: &[u8],
    offset: Option<u64>,
    max_file_size: Option<u64>,
) -> Result<u64, ChunkWriteError> {
    if let Some(off) = offset {
        let new_end = off.saturating_add(data.len() as u64);
        if let Some(max_sz) = max_file_size {
            if new_end > max_sz {
                return Err(ChunkWriteError::ExceedsFileSize {
                    max_size: max_sz,
                    got: new_end,
                });
            }
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .open(path)
            .await?;
        let current_len = file.metadata().await?.len();
        if off > current_len {
            return Err(ChunkWriteError::OffsetMismatch {
                expected_max: current_len,
                got: off,
            });
        }
        file.seek(SeekFrom::Start(off)).await?;
        file.write_all(data).await?;
        let final_len = if new_end > current_len {
            file.set_len(new_end).await?;
            new_end
        } else {
            current_len
        };
        file.flush().await?;
        Ok(final_len)
    } else {
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .await?;
        let current_len = file.metadata().await?.len();
        let new_end = current_len.saturating_add(data.len() as u64);
        if let Some(max_sz) = max_file_size {
            if new_end > max_sz {
                return Err(ChunkWriteError::ExceedsFileSize {
                    max_size: max_sz,
                    got: new_end,
                });
            }
        }
        file.write_all(data).await?;
        file.flush().await?;
        Ok(file.metadata().await?.len())
    }
}

fn parse_timestamp_utc(raw: &str) -> Option<DateTime<Utc>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S") {
        return Some(ndt.and_utc());
    }
    None
}

fn staging_entry_name(staging_root: &Path, staged_path: &str) -> Option<String> {
    let rel = Path::new(staged_path).strip_prefix(staging_root).ok()?;
    for comp in rel.components() {
        if let Component::Normal(name) = comp {
            return Some(name.to_string_lossy().to_string());
        }
    }
    None
}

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
        let staged_str = staged_path.to_string_lossy().to_string();
        let mut out_file = match tokio::fs::File::create(&staged_path).await {
            Ok(f) => f,
            Err(e) => {
                cleanup_job_staging(&state.config.staging_dir(), &staged_str);
                let (status, msg) = if is_no_space_error(&e) {
                    (
                        StatusCode::INSUFFICIENT_STORAGE,
                        "Espace disque insuffisant dans la zone tampon — fichier partiel supprimé".to_string(),
                    )
                } else {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Impossible de créer le fichier temporaire : {}", e),
                    )
                };
                return (status, Json(serde_json::json!({ "error": msg }))).into_response();
            }
        };

        let mut total_bytes: i64 = 0;
        loop {
            match field.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = out_file.write_all(&chunk).await {
                        drop(out_file);
                        cleanup_job_staging(&state.config.staging_dir(), &staged_str);
                        let (status, msg) = if is_no_space_error(&e) {
                            (
                                StatusCode::INSUFFICIENT_STORAGE,
                                "Espace disque insuffisant dans la zone tampon — fichier partiel supprimé".to_string(),
                            )
                        } else {
                            (
                                StatusCode::INTERNAL_SERVER_ERROR,
                                format!("Erreur d'écriture disque dans la zone tampon ({}) — fichier partiel supprimé", e),
                            )
                        };
                        return (status, Json(serde_json::json!({ "error": msg }))).into_response();
                    }
                    total_bytes += chunk.len() as i64;
                }
                Ok(None) => break,
                Err(e) => {
                    drop(out_file);
                    cleanup_job_staging(&state.config.staging_dir(), &staged_str);
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({
                            "error": format!("Transfert interrompu avant la fin ({}) — fichier partiel supprimé", e)
                        })),
                    )
                        .into_response();
                }
            }
        }
        if let Err(e) = out_file.flush().await {
            drop(out_file);
            cleanup_job_staging(&state.config.staging_dir(), &staged_str);
            let (status, msg) = if is_no_space_error(&e) {
                (
                    StatusCode::INSUFFICIENT_STORAGE,
                    "Espace disque insuffisant dans la zone tampon — fichier partiel supprimé".to_string(),
                )
            } else {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Erreur lors de la finalisation disque ({}) — fichier partiel supprimé", e),
                )
            };
            return (status, Json(serde_json::json!({ "error": msg }))).into_response();
        }
        drop(out_file);

        if total_bytes == 0 {
            cleanup_job_staging(&state.config.staging_dir(), &staged_str);
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": format!("Le fichier « {} » est vide (0 octet) — supprimé de la zone tampon", safe_filename)
                })),
            )
                .into_response();
        }

        let now = Utc::now().to_rfc3339();
        let initial_class = classify_rom_content(
            forced_system.as_deref().unwrap_or(""),
            &safe_filename,
        );
        let clean_title = initial_class.clean_base_title.clone();

        {
            let conn = match state.db.get() {
                Ok(c) => c,
                Err(e) => {
                    cleanup_job_staging(&state.config.staging_dir(), &staged_str);
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({ "error": e.to_string() })),
                    )
                        .into_response();
                }
            };
            if let Err(e) = conn.execute(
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
            ) {
                cleanup_job_staging(&state.config.staging_dir(), &staged_str);
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": format!("Erreur base de données : {}", e) })),
                )
                    .into_response();
            }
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
    if req.total_size <= 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Fichier vide (0 octet) — transfert refusé" })),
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
        let (status, msg) = if is_no_space_error(&e) {
            (
                StatusCode::INSUFFICIENT_STORAGE,
                "Espace disque insuffisant dans la zone tampon".to_string(),
            )
        } else {
            (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
        };
        return (status, Json(serde_json::json!({ "error": msg }))).into_response();
    }

    let staged_path = job_dir.join(&safe_filename);
    let staged_str = staged_path.to_string_lossy().to_string();
    if let Err(e) = tokio::fs::File::create(&staged_path).await {
        cleanup_job_staging(&state.config.staging_dir(), &staged_str);
        let (status, msg) = if is_no_space_error(&e) {
            (
                StatusCode::INSUFFICIENT_STORAGE,
                "Espace disque insuffisant dans la zone tampon — fichier partiel supprimé".to_string(),
            )
        } else {
            (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
        };
        return (status, Json(serde_json::json!({ "error": msg }))).into_response();
    }

    let now = Utc::now().to_rfc3339();
    let initial_class = classify_rom_content(
        forced_system.as_deref().unwrap_or(""),
        &safe_filename,
    );

    match state.db.get() {
        Ok(conn) => {
            if let Err(e) = conn.execute(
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
            ) {
                cleanup_job_staging(&state.config.staging_dir(), &staged_str);
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": format!("Erreur base de données : {}", e) })),
                )
                    .into_response();
            }
        }
        Err(e) => {
            cleanup_job_staging(&state.config.staging_dir(), &staged_str);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("Erreur base de données : {}", e) })),
            )
                .into_response();
        }
    }

    (
        StatusCode::CREATED,
        Json(serde_json::json!({ "job_id": job_id })),
    )
        .into_response()
}

#[derive(Deserialize, Default)]
pub struct AppendChunkQuery {
    pub offset: Option<u64>,
}

pub async fn append_chunk(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
    Query(query): Query<AppendChunkQuery>,
    body: Bytes,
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
    if job.status != "uploading" {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": format!("Session d'upload non active (statut actuel : {})", job.status)
            })),
        )
            .into_response();
    }

    let max_size = if job.file_size > 0 {
        Some(job.file_size as u64)
    } else {
        None
    };

    match write_chunk_at_offset(Path::new(&job.staged_path), &body, query.offset, max_size).await {
        Ok(current_size) => {
            if let Ok(conn) = state.db.get() {
                let _ = conn.execute(
                    "UPDATE import_jobs SET updated_at = ?1 WHERE id = ?2",
                    params![Utc::now().to_rfc3339(), job_id],
                );
            }
            Json(serde_json::json!({ "received": current_size })).into_response()
        }
        Err(ChunkWriteError::OffsetMismatch { expected_max, got }) => (
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": format!(
                    "Décalage de bloc invalide (offset {} > taille reçue {})",
                    got, expected_max
                ),
                "received": expected_max
            })),
        )
            .into_response(),
        Err(ChunkWriteError::ExceedsFileSize { max_size, got }) => (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({
                "error": format!(
                    "Bloc trop volumineux : dépasse la taille déclarée ({} > {} octets)",
                    got, max_size
                )
            })),
        )
            .into_response(),
        Err(ChunkWriteError::Io(e)) => {
            let (status, msg) = if is_no_space_error(&e) {
                (
                    StatusCode::INSUFFICIENT_STORAGE,
                    "Espace disque insuffisant dans la zone tampon — fichier partiel supprimé".to_string(),
                )
            } else {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!(
                        "Erreur d'écriture disque dans la zone tampon ({}) — fichier partiel supprimé",
                        e
                    ),
                )
            };
            mark_job_failed_and_cleanup(&state, &job_id, &job.staged_path, &msg);
            (status, Json(serde_json::json!({ "error": msg }))).into_response()
        }
    }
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
    if job.status != "uploading" {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": format!("Session d'upload déjà finalisée ou non active (statut : {})", job.status)
            })),
        )
            .into_response();
    }

    let actual_size = fs::metadata(&job.staged_path)
        .map(|m| m.len() as i64)
        .unwrap_or(0);

    if actual_size == 0 {
        let msg = "Fichier vide (0 octet) — fichier supprimé de la zone tampon".to_string();
        mark_job_failed_and_cleanup(&state, &job_id, &job.staged_path, &msg);
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": msg })),
        )
            .into_response();
    }

    if job.file_size > 0 && actual_size != job.file_size {
        let msg = format!(
            "Fichier incomplet ou tronqué : {} octets reçus sur {} attendus — fichier partiel supprimé de la zone tampon",
            actual_size, job.file_size
        );
        mark_job_failed_and_cleanup(&state, &job_id, &job.staged_path, &msg);
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!(
                    "Fichier incomplet ({} / {} octets) — espace tampon libéré",
                    actual_size, job.file_size
                )
            })),
        )
            .into_response();
    }

    // Atomically transition uploading -> queued so concurrent /complete calls cannot double-enqueue
    let transitioned = match state.db.get() {
        Ok(conn) => conn
            .execute(
                "UPDATE import_jobs
                 SET status = 'queued', progress = 12, stage_detail = 'Fichier complet reçu, analyse en cours...', updated_at = ?1
                 WHERE id = ?2 AND status = 'uploading'",
                params![Utc::now().to_rfc3339(), job_id],
            )
            .unwrap_or(0),
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };
    if transitioned == 0 {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "Session d'upload déjà finalisée" })),
        )
            .into_response();
    }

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

    // Duplicate check once the target console & content kind (base/update/dlc + TitleID/version) are known
    let roms_dir = crate::db::get_settings(&state.db, &state.config.jwt_secret)
        .ok()
        .map(|s| s.roms_dir);
    let state_for_dup = Arc::clone(&state);
    let job_for_dup = job.clone();
    let sys_for_dup = req.system_id.clone();
    let kind_for_dup = class.kind.as_str().to_string();
    let tid_for_dup = class.title_id.clone();
    let ver_for_dup = class.version.clone();
    let dup_res = tokio::task::spawn_blocking(move || {
        let _guard = dedup_lock().lock().unwrap_or_else(|e| e.into_inner());
        let cfp = compute_content_fingerprint(Path::new(&job_for_dup.staged_path), None);
        let input = DuplicateCheckInput {
            current_job_id: &job_for_dup.id,
            staged_path: Path::new(&job_for_dup.staged_path),
            original_filename: &job_for_dup.original_filename,
            file_size: job_for_dup.file_size,
            crc32: job_for_dup.crc32.as_deref(),
            md5: job_for_dup.md5.as_deref(),
            sha1: job_for_dup.sha1.as_deref(),
            content_fp: cfp.as_ref(),
            system_id: Some(&sys_for_dup),
            content_kind: Some(&kind_for_dup),
            title_id: tid_for_dup.as_deref(),
            version: ver_for_dup.as_deref(),
            roms_dir: roms_dir.as_deref(),
        };
        find_duplicate_match(&state_for_dup.db, &input)
    })
    .await
    .ok()
    .flatten();

    if let Some(dup) = dup_res {
        mark_job_duplicate_and_cleanup(
            &state,
            &job_id,
            &job.staged_path,
            dup.existing_game_id,
            &dup.message,
        );
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": dup.message })),
        )
            .into_response();
    }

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

    // Atomically claim each `ready` job in SQLite so concurrent commits cannot double-commit the same job
    let mut ready_jobs: Vec<ImportJob> = Vec::new();
    let now = Utc::now().to_rfc3339();
    if let Ok(conn) = state.db.get() {
        for jid in &req.job_ids {
            let claimed = conn
                .execute(
                    "UPDATE import_jobs
                     SET status = 'committing', progress = 80, stage_detail = 'Validé — en attente de placement ES-DE...', updated_at = ?1
                     WHERE id = ?2 AND status = 'ready' AND detected_system IS NOT NULL",
                    params![now, jid],
                )
                .unwrap_or(0);
            if claimed > 0 {
                if let Some(job) = load_job(&state.db, jid) {
                    if job.detected_system.is_some() {
                        ready_jobs.push(job);
                    }
                }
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
    if Uuid::parse_str(&job_id).is_err() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Identifiant de job invalide" })),
        )
            .into_response();
    }
    if let Some(job) = load_job(&state.db, &job_id) {
        cleanup_job_staging(&state.config.staging_dir(), &job.staged_path);
    } else if let Ok(candidate_dir) = safe_staging_job_dir(&state.config.staging_dir(), &job_id) {
        // Fallback: if job row was already removed, clean direct staging/<job_id> folder safely
        if candidate_dir.is_dir() {
            if let (Ok(canon_root), Ok(canon_dir)) = (
                fs::canonicalize(state.config.staging_dir()),
                fs::canonicalize(&candidate_dir),
            ) {
                if canon_dir.starts_with(&canon_root) && canon_dir != canon_root {
                    let _ = fs::remove_dir_all(&canon_dir);
                }
            }
        }
    }
    if let Ok(conn) = state.db.get() {
        let _ = conn.execute("DELETE FROM import_jobs WHERE id = ?1", params![job_id]);
    }
    Json(serde_json::json!({ "ok": true })).into_response()
}

pub async fn clear_finished_jobs(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    if !auth.can_import && !auth.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Permission d'importation requise" })),
        )
            .into_response();
    }
    if let Ok(conn) = state.db.get() {
        // Purge any residual staging directories belonging to completed/failed jobs before deleting DB rows
        let staged_paths: Vec<String> = conn
            .prepare("SELECT staged_path FROM import_jobs WHERE status IN ('completed', 'failed')")
            .and_then(|mut stmt| {
                let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.filter_map(|x| x.ok()).collect())
            })
            .unwrap_or_default();

        let staging_root = state.config.staging_dir();
        for sp in staged_paths {
            cleanup_job_staging(&staging_root, &sp);
        }

        let _ = conn.execute(
            "DELETE FROM import_jobs WHERE status IN ('completed', 'failed')",
            [],
        );
    }
    Json(serde_json::json!({ "ok": true })).into_response()
}

pub fn compute_staging_status(state: &AppState, max_upload_idle_secs: i64) -> StagingStatus {
    let staging_root = state.config.staging_dir();
    let now = Utc::now();

    let jobs: Vec<(String, String, String, String)> = state
        .db
        .get()
        .ok()
        .and_then(|conn| {
            let mut stmt = conn
                .prepare("SELECT id, status, staged_path, updated_at FROM import_jobs")
                .ok()?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .ok()?;
            Some(rows.filter_map(|x| x.ok()).collect())
        })
        .unwrap_or_default();

    let mut active_dirs: HashSet<String> = HashSet::new();
    let mut finished_dirs: HashSet<String> = HashSet::new();
    let mut stale_uploads_count = 0usize;
    let mut failed_with_staging_count = 0usize;

    for (id, status, staged_path, updated_at) in &jobs {
        let entry_name = staging_entry_name(&staging_root, staged_path).unwrap_or_else(|| id.clone());
        if ACTIVE_STAGING_STATUSES.contains(&status.as_str()) {
            active_dirs.insert(entry_name);
            if status == "uploading" {
                let is_stale = parse_timestamp_utc(updated_at)
                    .map(|dt| (now - dt).num_seconds() > max_upload_idle_secs)
                    .unwrap_or(true);
                if is_stale {
                    stale_uploads_count += 1;
                }
            }
        } else if status == "failed" || status == "completed" {
            finished_dirs.insert(entry_name.clone());
            let dir_path = staging_root.join(&entry_name);
            if dir_path.exists() {
                failed_with_staging_count += 1;
            }
        }
    }

    let mut files_count = 0usize;
    let mut total_bytes = 0u64;
    let mut orphan_dirs_count = 0usize;
    let mut orphan_bytes = 0u64;

    if let Ok(read_dir) = fs::read_dir(&staging_root) {
        for entry in read_dir.flatten() {
            let path = entry.path();
            let (fc, bytes) = dir_stats(&path);
            files_count += fc;
            total_bytes += bytes;

            let name = entry.file_name().to_string_lossy().to_string();
            if !active_dirs.contains(&name) && !finished_dirs.contains(&name) {
                orphan_dirs_count += 1;
                orphan_bytes += bytes;
            }
        }
    }

    StagingStatus {
        files_count,
        total_bytes,
        stale_uploads_count,
        orphan_dirs_count,
        orphan_bytes,
        failed_with_staging_count,
    }
}

fn cleanup_stale_staging_impl(
    state: &AppState,
    max_upload_idle_secs: i64,
    orphan_min_age_secs: Option<i64>,
) -> StagingCleanupReport {
    let staging_root = state.config.staging_dir();
    let now = Utc::now();
    let mut freed_bytes = 0u64;
    let mut cleaned_jobs = 0usize;
    let mut removed_orphan_dirs = 0usize;

    let jobs: Vec<(String, String, String, String)> = state
        .db
        .get()
        .ok()
        .and_then(|conn| {
            let mut stmt = conn
                .prepare("SELECT id, status, staged_path, updated_at FROM import_jobs")
                .ok()?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .ok()?;
            Some(rows.filter_map(|x| x.ok()).collect())
        })
        .unwrap_or_default();

    let mut active_dirs: HashSet<String> = HashSet::new();

    for (id, status, staged_path, updated_at) in &jobs {
        let entry_name = staging_entry_name(&staging_root, staged_path).unwrap_or_else(|| id.clone());
        if status == "uploading" {
            let is_stale = parse_timestamp_utc(updated_at)
                .map(|dt| (now - dt).num_seconds() > max_upload_idle_secs)
                .unwrap_or(true);
            if is_stale {
                let (_, bytes) = cleanup_job_staging_inner(&staging_root, staged_path);
                freed_bytes += bytes;
                if let Ok(conn) = state.db.get() {
                    let _ = conn.execute(
                        "UPDATE import_jobs
                         SET status = 'failed',
                             error = 'Transfert interrompu (délai d''inactivité dépassé) — espace tampon libéré',
                             stage_detail = 'Échec — fichier temporaire purgé de la zone tampon',
                             updated_at = ?1
                         WHERE id = ?2",
                        params![now.to_rfc3339(), id],
                    );
                }
                cleaned_jobs += 1;
            } else {
                active_dirs.insert(entry_name);
            }
        } else if ACTIVE_STAGING_STATUSES.contains(&status.as_str()) {
            active_dirs.insert(entry_name);
        } else if status == "failed" || status == "completed" {
            let (removed, bytes) = cleanup_job_staging_inner(&staging_root, staged_path);
            if removed {
                freed_bytes += bytes;
                cleaned_jobs += 1;
            }
        }
    }

    // Remove orphan directories / stray files on disk not belonging to any active job
    if let Ok(read_dir) = fs::read_dir(&staging_root) {
        for entry in read_dir.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if active_dirs.contains(&name) {
                continue;
            }
            if let Some(min_age) = orphan_min_age_secs {
                if entry_age_secs(&path) < min_age {
                    continue;
                }
            }
            let (_, bytes) = dir_stats(&path);
            let res = if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            if res.is_ok() {
                freed_bytes += bytes;
                removed_orphan_dirs += 1;
            }
        }
    }

    let status = compute_staging_status(state, max_upload_idle_secs);
    StagingCleanupReport {
        freed_bytes,
        cleaned_jobs,
        removed_orphan_dirs,
        status,
    }
}

/// Immediately purges expired uploads (> `max_upload_idle_secs`), residual failed/completed staging dirs,
/// and all orphan directories on disk while preserving active/ready/manual jobs.
pub fn cleanup_stale_staging(state: &AppState, max_upload_idle_secs: i64) -> StagingCleanupReport {
    cleanup_stale_staging_impl(state, max_upload_idle_secs, None)
}

/// Periodic janitor variant: also requires orphan directories on disk to be older than `max_upload_idle_secs`
/// so it can never race with an upload whose DB row is still being inserted.
pub fn cleanup_stale_staging_auto(
    state: &AppState,
    max_upload_idle_secs: i64,
) -> StagingCleanupReport {
    cleanup_stale_staging_impl(state, max_upload_idle_secs, Some(max_upload_idle_secs))
}

pub async fn get_staging_status(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    if !auth.can_import && !auth.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Permission d'importation requise" })),
        )
            .into_response();
    }
    let st = Arc::clone(&state);
    let report = tokio::task::spawn_blocking(move || {
        compute_staging_status(&st, DEFAULT_MAX_UPLOAD_IDLE_SECS)
    })
    .await
    .unwrap_or(StagingStatus {
        files_count: 0,
        total_bytes: 0,
        stale_uploads_count: 0,
        orphan_dirs_count: 0,
        orphan_bytes: 0,
        failed_with_staging_count: 0,
    });
    Json(report).into_response()
}

pub async fn cleanup_staging_handler(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    if !auth.can_import && !auth.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Permission d'importation requise" })),
        )
            .into_response();
    }
    let st = Arc::clone(&state);
    let report = tokio::task::spawn_blocking(move || {
        cleanup_stale_staging(&st, DEFAULT_MAX_UPLOAD_IDLE_SECS)
    })
    .await;

    match report {
        Ok(r) => Json(r).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("Erreur lors du nettoyage de la zone tampon : {}", e) })),
        )
            .into_response(),
    }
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

    // Step 0: Basic integrity checks (exists, non-empty, valid archive / NSP header)
    match fs::metadata(&staged_path) {
        Ok(meta) if meta.len() == 0 => {
            mark_job_failed_and_cleanup(
                &state,
                &job_id,
                &job.staged_path,
                "Fichier vide (0 octet) — fichier supprimé de la zone tampon",
            );
            return;
        }
        Err(_) => {
            mark_job_failed_and_cleanup(
                &state,
                &job_id,
                &job.staged_path,
                "Fichier temporaire introuvable dans la zone tampon",
            );
            return;
        }
        Ok(_) => {}
    }

    let ext = Path::new(&job.original_filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if matches!(ext.as_str(), "zip" | "7z" | "rar") {
        update_job_stage(
            &state.db,
            &job_id,
            "hashing",
            15,
            "Vérification de l'intégrité de l'archive...",
        );
        let p_check = staged_path.clone();
        let archive_res = tokio::task::spawn_blocking(move || inspect_archive_checked(&p_check))
            .await
            .unwrap_or_else(|e| Err(format!("Erreur interne d'inspection : {}", e)));
        if let Err(reason) = archive_res {
            let msg = format!(
                "Archive corrompue ou incomplète : {} — fichier supprimé de la zone tampon",
                reason
            );
            mark_job_failed_and_cleanup(&state, &job_id, &job.staged_path, &msg);
            return;
        }
    } else if matches!(ext.as_str(), "nsp" | "nsz") {
        let p_check = staged_path.clone();
        let nsp_res = tokio::task::spawn_blocking(move || validate_nsp_header(&p_check))
            .await
            .unwrap_or_else(|e| Err(format!("Erreur interne de vérification : {}", e)));
        if let Err(reason) = nsp_res {
            let msg = format!(
                "Fichier corrompu ou invalide : {} — fichier supprimé de la zone tampon",
                reason
            );
            mark_job_failed_and_cleanup(&state, &job_id, &job.staged_path, &msg);
            return;
        }
    }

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
            mark_job_failed_and_cleanup(
                &state,
                &job_id,
                &job.staged_path,
                "Impossible de lire ou hacher le fichier (corrompu ou illisible) — fichier supprimé de la zone tampon",
            );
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

    // Step 1b: Canonical content fingerprint + early duplicate check (before Hasheous/ScreenScraper/pre-scraping!)
    update_job_stage(
        &state.db,
        &job_id,
        "hashing",
        28,
        "Vérification anti-doublon (empreinte interne, archives, bibliothèque)...",
    );
    let roms_dir_for_dup = crate::db::get_settings(&state.db, &state.config.jwt_secret)
        .ok()
        .map(|s| s.roms_dir);
    let staged_for_fp = staged_path.clone();
    let hashes_for_fp = hashes.clone();
    let state_for_early_dup = Arc::clone(&state);
    let job_id_early = job_id.clone();
    let orig_fname_early = job.original_filename.clone();
    let file_size_early = job.file_size;
    let forced_sys_early = forced_system.clone();
    let roms_dir_early = roms_dir_for_dup.clone();

    let (content_fp, early_dup) = tokio::task::spawn_blocking(move || {
        let cfp = compute_content_fingerprint(&staged_for_fp, Some(&hashes_for_fp));
        let _guard = dedup_lock().lock().unwrap_or_else(|e| e.into_inner());
        let input = DuplicateCheckInput {
            current_job_id: &job_id_early,
            staged_path: &staged_for_fp,
            original_filename: &orig_fname_early,
            file_size: file_size_early,
            crc32: Some(&hashes_for_fp.crc32),
            md5: if hashes_for_fp.md5.is_empty() {
                None
            } else {
                Some(&hashes_for_fp.md5)
            },
            sha1: if hashes_for_fp.sha1.is_empty() {
                None
            } else {
                Some(&hashes_for_fp.sha1)
            },
            content_fp: cfp.as_ref(),
            system_id: forced_sys_early.as_deref(),
            content_kind: None,
            title_id: None,
            version: None,
            roms_dir: roms_dir_early.as_deref(),
        };
        let dup = find_duplicate_match(&state_for_early_dup.db, &input);
        if dup.is_none() {
            if let (Some(ref fp), Ok(conn)) = (&cfp, state_for_early_dup.db.get()) {
                let _ = conn.execute(
                    "UPDATE import_jobs SET content_fingerprint = ?1, inner_size = ?2, updated_at = ?3 WHERE id = ?4",
                    params![fp.fingerprint, fp.inner_size, Utc::now().to_rfc3339(), job_id_early],
                );
            }
        }
        (cfp, dup)
    })
    .await
    .unwrap_or((None, None));

    if let Some(dup) = early_dup {
        mark_job_duplicate_and_cleanup(
            &state,
            &job_id,
            &job.staged_path,
            dup.existing_game_id,
            &dup.message,
        );
        return;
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

    // Step 2d: Semantic & destination duplicate check (TitleID + version for Base/Update/DLC, .nsp vs .nsz, exact destination path, lazy system archive check)
    let state_for_sem_dup = Arc::clone(&state);
    let job_id_sem = job_id.clone();
    let staged_sem = staged_path.clone();
    let orig_fname_sem = job.original_filename.clone();
    let file_size_sem = job.file_size;
    let hashes_sem = hashes.clone();
    let cfp_sem = content_fp.clone();
    let sys_sem = system_id.clone();
    let kind_sem = class.kind.as_str().to_string();
    let tid_sem = class.title_id.clone();
    let ver_sem = class.version.clone();
    let roms_dir_sem = roms_dir_for_dup.clone();

    let sem_dup = tokio::task::spawn_blocking(move || {
        let _guard = dedup_lock().lock().unwrap_or_else(|e| e.into_inner());
        let input = DuplicateCheckInput {
            current_job_id: &job_id_sem,
            staged_path: &staged_sem,
            original_filename: &orig_fname_sem,
            file_size: file_size_sem,
            crc32: Some(&hashes_sem.crc32),
            md5: if hashes_sem.md5.is_empty() {
                None
            } else {
                Some(&hashes_sem.md5)
            },
            sha1: if hashes_sem.sha1.is_empty() {
                None
            } else {
                Some(&hashes_sem.sha1)
            },
            content_fp: cfp_sem.as_ref(),
            system_id: Some(&sys_sem),
            content_kind: Some(&kind_sem),
            title_id: tid_sem.as_deref(),
            version: ver_sem.as_deref(),
            roms_dir: roms_dir_sem.as_deref(),
        };
        find_duplicate_match(&state_for_sem_dup.db, &input)
    })
    .await
    .ok()
    .flatten();

    if let Some(dup) = sem_dup {
        mark_job_duplicate_and_cleanup(
            &state,
            &job_id,
            &job.staged_path,
            dup.existing_game_id,
            &dup.message,
        );
        return;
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

/// Automatically recover any import jobs that were interrupted by a server restart / deploy,
/// mark unfinished uploads as failed, and purge orphan staging folders on disk.
pub fn recover_interrupted_jobs(state: Arc<AppState>) {
    let stuck_jobs: Vec<(String, String, Option<String>, String)> = {
        let Ok(conn) = state.db.get() else {
            return;
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, status, detected_system, staged_path FROM import_jobs
             WHERE status IN ('uploading', 'queued', 'hashing', 'detecting', 'prescraping', 'moving', 'scraping', 'checking_ra')",
        ) else {
            return;
        };
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map(|iter| iter.filter_map(|x| x.ok()).collect())
            .unwrap_or_default()
    };

    for (job_id, status, detected_system, staged_path) in stuck_jobs {
        let staged_exists = !staged_path.is_empty() && Path::new(&staged_path).exists();
        match status.as_str() {
            "uploading" => {
                info!("Purging interrupted upload job {} after server restart", job_id);
                mark_job_failed_and_cleanup(
                    &state,
                    &job_id,
                    &staged_path,
                    "Envoi interrompu avant la fin (redémarrage serveur) — espace tampon libéré",
                );
            }
            "prescraping" => {
                if let Some(sys_id) = detected_system {
                    if staged_exists {
                        info!("Recovering interrupted prescraping job {} ({})", job_id, sys_id);
                        let st = state.clone();
                        tokio::spawn(async move {
                            prescrape_and_mark_ready(st, job_id, sys_id).await;
                        });
                    } else {
                        mark_job_failed_and_cleanup(
                            &state,
                            &job_id,
                            &staged_path,
                            "Interrompu par un redémarrage serveur (fichier temporaire absent)",
                        );
                    }
                } else if staged_exists {
                    info!("Re-processing interrupted job {} from scratch", job_id);
                    let st = state.clone();
                    tokio::spawn(async move {
                        process_import_job(st, job_id, None, None).await;
                    });
                } else {
                    mark_job_failed_and_cleanup(
                        &state,
                        &job_id,
                        &staged_path,
                        "Interrompu par un redémarrage serveur (fichier temporaire absent)",
                    );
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
                    mark_job_failed_and_cleanup(
                        &state,
                        &job_id,
                        &staged_path,
                        "Interrompu par un redémarrage serveur (fichier temporaire absent)",
                    );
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
                    mark_job_failed_and_cleanup(
                        &state,
                        &job_id,
                        &staged_path,
                        "Import interrompu par un redémarrage serveur",
                    );
                }
            }
            _ => {}
        }
    }

    // Purge any residual staging folders for completed/failed jobs and orphan directories on disk
    let report = cleanup_stale_staging(&state, DEFAULT_MAX_UPLOAD_IDLE_SECS);
    if report.freed_bytes > 0 || report.removed_orphan_dirs > 0 || report.cleaned_jobs > 0 {
        info!(
            "Startup staging sweep cleaned {} job(s), {} orphan dir(s), freed {} bytes",
            report.cleaned_jobs, report.removed_orphan_dirs, report.freed_bytes
        );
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
            mark_job_failed_and_cleanup(
                &state,
                &job_id,
                &job.staged_path,
                &format!("Erreur de configuration : {} — fichier temporaire supprimé", e),
            );
            return;
        }
    };

    let staged_path = PathBuf::from(&job.staged_path);
    if !staged_path.exists() {
        mark_job_failed_and_cleanup(
            &state,
            &job_id,
            &job.staged_path,
            "Le fichier temporaire n'existe plus dans la zone tampon",
        );
        return;
    }

    // Classify Base Game vs Update vs DLC with exact detected system_id (including binary Switch TitleID)
    let sys_for_class = system_id.clone();
    let fname_for_class = job.original_filename.clone();
    let staged_for_class = staged_path.clone();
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
        let msg = if is_no_space_error(&e) {
            "Espace disque insuffisant pour créer le dossier ES-DE — fichier temporaire supprimé"
                .to_string()
        } else {
            format!(
                "Impossible de créer le dossier ES-DE : {} — fichier temporaire supprimé",
                e
            )
        };
        mark_job_failed_and_cleanup(&state, &job_id, &job.staged_path, &msg);
        return;
    }

    let dest_path = dest_dir.join(&job.original_filename);

    // Final safety duplicate check right before moving into the ES-DE library
    let state_final_dup = Arc::clone(&state);
    let job_final_dup = job.clone();
    let staged_final_dup = staged_path.clone();
    let sys_final_dup = system_id.clone();
    let kind_final_dup = classification.kind.as_str().to_string();
    let tid_final_dup = classification.title_id.clone();
    let ver_final_dup = classification.version.clone();
    let roms_dir_final_dup = settings.roms_dir.clone();

    let (final_cfp, final_dup) = tokio::task::spawn_blocking(move || {
        let cfp = compute_content_fingerprint(&staged_final_dup, None);
        let _guard = dedup_lock().lock().unwrap_or_else(|e| e.into_inner());
        let input = DuplicateCheckInput {
            current_job_id: &job_final_dup.id,
            staged_path: &staged_final_dup,
            original_filename: &job_final_dup.original_filename,
            file_size: job_final_dup.file_size,
            crc32: job_final_dup.crc32.as_deref(),
            md5: job_final_dup.md5.as_deref(),
            sha1: job_final_dup.sha1.as_deref(),
            content_fp: cfp.as_ref(),
            system_id: Some(&sys_final_dup),
            content_kind: Some(&kind_final_dup),
            title_id: tid_final_dup.as_deref(),
            version: ver_final_dup.as_deref(),
            roms_dir: Some(&roms_dir_final_dup),
        };
        let dup = find_duplicate_match(&state_final_dup.db, &input);
        (cfp, dup)
    })
    .await
    .unwrap_or((None, None));

    if let Some(dup) = final_dup {
        mark_job_duplicate_and_cleanup(
            &state,
            &job_id,
            &job.staged_path,
            dup.existing_game_id,
            &dup.message,
        );
        return;
    }

    // Try rename first (fast same-fs), fallback to copy + remove (cross-device between /data and /roms!)
    // Run heavy disk I/O inside spawn_blocking so we never block the Tokio executor or hold a DB connection.
    let staged_for_move = staged_path.clone();
    let dest_for_move = dest_path.clone();
    let move_res = tokio::task::spawn_blocking(move || {
        fs::rename(&staged_for_move, &dest_for_move).or_else(|_| {
            match fs::copy(&staged_for_move, &dest_for_move) {
                Ok(_) => {
                    let _ = fs::remove_file(&staged_for_move);
                    Ok(())
                }
                Err(copy_err) => {
                    // Remove partially copied ROM in destination so no truncated file remains in the library
                    let _ = fs::remove_file(&dest_for_move);
                    Err(copy_err)
                }
            }
        })
    })
    .await
    .unwrap_or_else(|e| Err(std::io::Error::new(std::io::ErrorKind::Other, e.to_string())));

    if let Err(e) = move_res {
        let msg = if is_no_space_error(&e) {
            "Espace disque insuffisant dans la bibliothèque de ROMs — copie partielle et fichier temporaire supprimés"
                .to_string()
        } else {
            format!(
                "Erreur de déplacement du fichier : {} — fichier temporaire supprimé",
                e
            )
        };
        mark_job_failed_and_cleanup(&state, &job_id, &job.staged_path, &msg);
        return;
    }

    // Clean staging parent dir
    let staging_root_clean = state.config.staging_dir();
    let staged_path_clean = job.staged_path.clone();
    let _ = tokio::task::spawn_blocking(move || {
        cleanup_job_staging(&staging_root_clean, &staged_path_clean);
    })
    .await;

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
                Err(e) => {
                    mark_job_failed_and_cleanup(
                        &state,
                        &job_id,
                        &job.staged_path,
                        &format!("Erreur base de données : {}", e),
                    );
                    return;
                }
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
                    drop(conn);
                    mark_job_failed_and_cleanup(
                        &state,
                        &job_id,
                        &job.staged_path,
                        &format!("Erreur base de données : {}", e),
                    );
                    return;
                }
                (conn.last_insert_rowid(), title.clone(), true)
            }
        };

        // Insert or update game_extras record
        if let Ok(conn) = state.db.get() {
            if let Err(e) = conn.execute(
                "INSERT INTO game_extras (
                    game_id, kind, title, version, title_id, filename, file_path, file_size, crc32, content_fingerprint, inner_size, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ON CONFLICT(file_path) DO UPDATE SET
                    game_id = excluded.game_id,
                    kind = excluded.kind,
                    title = excluded.title,
                    version = excluded.version,
                    title_id = excluded.title_id,
                    file_size = excluded.file_size,
                    crc32 = excluded.crc32,
                    content_fingerprint = COALESCE(excluded.content_fingerprint, game_extras.content_fingerprint),
                    inner_size = COALESCE(excluded.inner_size, game_extras.inner_size)",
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
                    final_cfp.as_ref().map(|c| c.fingerprint.clone()),
                    final_cfp.as_ref().map(|c| c.inner_size),
                    now
                ],
            ) {
                drop(conn);
                mark_job_failed_and_cleanup(
                    &state,
                    &job_id,
                    &job.staged_path,
                    &format!("Erreur base de données : {}", e),
                );
                return;
            }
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
    let sys_for_reg = system_id.clone();
    let fname_for_reg = job.original_filename.clone();
    let dest_for_reg = dest_path.clone();
    let reg_lang = tokio::task::spawn_blocking(move || {
        crate::region_detect::detect_region_and_languages(&sys_for_reg, &fname_for_reg, Some(&dest_for_reg))
    })
    .await
    .unwrap_or_else(|_| crate::region_detect::detect_region_and_languages(&system_id, &job.original_filename, None));
    let game_id: i64 = {
        let conn = match state.db.get() {
            Ok(c) => c,
            Err(e) => {
                mark_job_failed_and_cleanup(
                    &state,
                    &job_id,
                    &job.staged_path,
                    &format!("Erreur base de données : {}", e),
                );
                return;
            }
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
                "UPDATE games SET system_id = ?1, filename = ?2, file_path = ?3, file_size = ?4, crc32 = ?5, md5 = ?6, sha1 = ?7, title = ?8, title_id = COALESCE(?9, title_id), region = COALESCE(region, ?10), languages = COALESCE(languages, ?11), content_fingerprint = COALESCE(?12, content_fingerprint), inner_size = COALESCE(?13, inner_size), updated_at = ?14 WHERE id = ?15",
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
                    final_cfp.as_ref().map(|c| c.fingerprint.clone()),
                    final_cfp.as_ref().map(|c| c.inner_size),
                    now,
                    id
                ],
            );
            id
        } else {
            if let Err(e) = conn.execute(
                "INSERT INTO games (
                    system_id, filename, file_path, file_size,
                    crc32, md5, sha1, title, title_id, region, languages, content_fingerprint, inner_size, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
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
                    final_cfp.as_ref().map(|c| c.fingerprint.clone()),
                    final_cfp.as_ref().map(|c| c.inner_size),
                    now,
                    now
                ],
            ) {
                drop(conn);
                mark_job_failed_and_cleanup(
                    &state,
                    &job_id,
                    &job.staged_path,
                    &format!("Erreur base de données : {}", e),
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
    if settings.auto_ra_on_import
        && resolve_any_ra_api_key(&state.db, &state.config.jwt_secret).is_some()
    {
        update_job_stage(
            &state.db,
            &job_id,
            "checking_ra",
            92,
            "Vérification des RetroAchievements...",
        );
        let _ = check_game_retroachievements(
            &state.http,
            &state.db,
            &state.config.jwt_secret,
            game_id,
            None,
        )
        .await;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use chrono::Duration;

    fn make_test_state() -> (AppState, PathBuf) {
        let root = std::env::temp_dir().join(format!("romvault_importer_test_{}", Uuid::new_v4()));
        let data_dir = root.join("data");
        let roms_dir = root.join("roms");
        fs::create_dir_all(data_dir.join("staging")).unwrap();
        fs::create_dir_all(data_dir.join("media")).unwrap();
        fs::create_dir_all(&roms_dir).unwrap();

        let cfg = AppConfig {
            port: 0,
            data_dir: data_dir.clone(),
            bios_dir: data_dir.join("bios"),
            default_roms_dir: roms_dir.clone(),
            static_dir: root.join("static"),
            jwt_secret: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
        };
        let pool = crate::db::init_pool(&cfg.db_path(), &roms_dir.to_string_lossy()).unwrap();
        let state = AppState {
            config: cfg,
            db: pool,
            http: reqwest::Client::new(),
        };
        (state, root)
    }

    #[test]
    fn test_validate_nsp_header_valid_vs_corrupt() {
        let dir = std::env::temp_dir().join(format!("romvault_nsp_test_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let valid_nsp = dir.join("game.nsp");
        let mut valid_bytes = b"PFS0".to_vec();
        valid_bytes.extend_from_slice(&[0u8; 64]);
        fs::write(&valid_nsp, &valid_bytes).unwrap();
        assert!(validate_nsp_header(&valid_nsp).is_ok());

        let corrupt_nsp = dir.join("corrupt.nsp");
        fs::write(&corrupt_nsp, b"XXXXinvalid_nsp_payload").unwrap();
        let err = validate_nsp_header(&corrupt_nsp).expect_err("corrupt NSP must fail");
        assert!(err.contains("PFS0"));

        let short_nsp = dir.join("short.nsz");
        fs::write(&short_nsp, b"PF").unwrap();
        assert!(validate_nsp_header(&short_nsp).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_write_chunk_at_offset_is_idempotent_on_retry() {
        let dir = std::env::temp_dir().join(format!("romvault_chunk_test_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("big.iso");
        fs::write(&file_path, b"").unwrap();

        // Chunk 1: bytes 0..10
        let c1 = b"0123456789";
        let sz1 = write_chunk_at_offset(&file_path, c1, Some(0), Some(25)).await.unwrap();
        assert_eq!(sz1, 10);

        // Chunk 2: bytes 10..20
        let c2 = b"ABCDEFGHIJ";
        let sz2 = write_chunk_at_offset(&file_path, c2, Some(10), Some(25)).await.unwrap();
        assert_eq!(sz2, 20);

        // Simulated network retry of Chunk 2 at same offset 10 (must NOT duplicate bytes!)
        let sz2_retry = write_chunk_at_offset(&file_path, c2, Some(10), Some(25)).await.unwrap();
        assert_eq!(sz2_retry, 20);

        // Chunk 3: bytes 20..25
        let c3 = b"vwxyz";
        let sz3 = write_chunk_at_offset(&file_path, c3, Some(20), Some(25)).await.unwrap();
        assert_eq!(sz3, 25);

        // Out-of-order retry of earlier Chunk 1 (offset 0..10) MUST NOT truncate the 25-byte file!
        let sz1_late_retry = write_chunk_at_offset(&file_path, c1, Some(0), Some(25)).await.unwrap();
        assert_eq!(sz1_late_retry, 25);

        // Out-of-order offset beyond current length (within max_size) must fail with OffsetMismatch
        let mismatch = write_chunk_at_offset(&file_path, b"zzz", Some(100), None).await;
        assert!(matches!(
            mismatch,
            Err(ChunkWriteError::OffsetMismatch {
                expected_max: 25,
                got: 100
            })
        ));

        // Oversized chunk exceeding declared max_file_size must fail with ExceedsFileSize
        let oversized = write_chunk_at_offset(&file_path, b"EXTRA!", Some(22), Some(25)).await;
        assert!(matches!(
            oversized,
            Err(ChunkWriteError::ExceedsFileSize {
                max_size: 25,
                got: 28
            })
        ));

        let final_content = fs::read(&file_path).unwrap();
        assert_eq!(final_content, b"0123456789ABCDEFGHIJvwxyz");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_safe_staging_job_dir_rejects_traversal_and_non_uuids() {
        let dir = std::env::temp_dir().join(format!("romvault_staging_sec_{}", Uuid::new_v4()));
        let staging_root = dir.join("staging");
        let sibling_media = dir.join("media");
        fs::create_dir_all(&staging_root).unwrap();
        fs::create_dir_all(&sibling_media).unwrap();

        // Path traversal & non-UUIDs must be rejected
        assert!(safe_staging_job_dir(&staging_root, "../media").is_err());
        assert!(safe_staging_job_dir(&staging_root, "..").is_err());
        assert!(safe_staging_job_dir(&staging_root, "/etc").is_err());
        assert!(safe_staging_job_dir(&staging_root, "not-a-uuid").is_err());
        assert!(safe_staging_job_dir(&staging_root, "").is_err());

        // Valid UUID succeeds (both before and after directory creation)
        let valid_id = Uuid::new_v4().to_string();
        let resolved_before = safe_staging_job_dir(&staging_root, &valid_id).unwrap();
        assert_eq!(resolved_before, staging_root.join(&valid_id));

        fs::create_dir_all(&resolved_before).unwrap();
        let resolved_after = safe_staging_job_dir(&staging_root, &valid_id).unwrap();
        assert_eq!(resolved_after, fs::canonicalize(&resolved_before).unwrap());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cleanup_stale_staging_purges_expired_and_orphans_but_preserves_ready() {
        let (state, root) = make_test_state();
        let staging = state.config.staging_dir();
        let now = Utc::now();
        let expired_ts = (now - Duration::minutes(30)).to_rfc3339();
        let fresh_ts = now.to_rfc3339();

        // 1. Expired upload (> 15 min idle)
        let expired_id = "job-expired-upload";
        let expired_dir = staging.join(expired_id);
        fs::create_dir_all(&expired_dir).unwrap();
        let expired_file = expired_dir.join("broken.nsp");
        fs::write(&expired_file, vec![0x11; 4096]).unwrap();

        // 2. Fresh active upload (< 15 min idle) -> must be preserved
        let fresh_id = "job-fresh-upload";
        let fresh_dir = staging.join(fresh_id);
        fs::create_dir_all(&fresh_dir).unwrap();
        let fresh_file = fresh_dir.join("active.nsp");
        fs::write(&fresh_file, vec![0x22; 2048]).unwrap();

        // 3. Valid ready job -> must be preserved
        let ready_id = "job-ready-valid";
        let ready_dir = staging.join(ready_id);
        fs::create_dir_all(&ready_dir).unwrap();
        let ready_file = ready_dir.join("zelda.gba");
        fs::write(&ready_file, vec![0x33; 1024]).unwrap();

        // 4. Residual failed job still having staging file -> must be purged
        let failed_id = "job-failed-leftover";
        let failed_dir = staging.join(failed_id);
        fs::create_dir_all(&failed_dir).unwrap();
        let failed_file = failed_dir.join("bad.zip");
        fs::write(&failed_file, vec![0x44; 512]).unwrap();

        // 5. Orphan directory on disk with no DB row -> must be purged
        let orphan_dir = staging.join("orphan-uuid-not-in-db");
        fs::create_dir_all(&orphan_dir).unwrap();
        fs::write(orphan_dir.join("stray.iso"), vec![0x55; 8192]).unwrap();

        {
            let conn = state.db.get().unwrap();
            for (id, fname, path, sz, status, ts) in [
                (expired_id, "broken.nsp", expired_file.to_string_lossy().to_string(), 4096i64, "uploading", expired_ts.clone()),
                (fresh_id, "active.nsp", fresh_file.to_string_lossy().to_string(), 2048i64, "uploading", fresh_ts.clone()),
                (ready_id, "zelda.gba", ready_file.to_string_lossy().to_string(), 1024i64, "ready", expired_ts.clone()),
                (failed_id, "bad.zip", failed_file.to_string_lossy().to_string(), 512i64, "failed", expired_ts.clone()),
            ] {
                conn.execute(
                    "INSERT INTO import_jobs (
                        id, original_filename, staged_path, file_size, status, progress,
                        stage_detail, created_at, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, 10, 'test', ?6, ?6)",
                    params![id, fname, path, sz, status, ts],
                )
                .unwrap();
            }
        }

        let before = compute_staging_status(&state, DEFAULT_MAX_UPLOAD_IDLE_SECS);
        assert_eq!(before.files_count, 5);
        assert_eq!(before.total_bytes, 4096 + 2048 + 1024 + 512 + 8192);
        assert_eq!(before.stale_uploads_count, 1);
        assert_eq!(before.orphan_dirs_count, 1);
        assert_eq!(before.orphan_bytes, 8192);
        assert_eq!(before.failed_with_staging_count, 1);

        let report = cleanup_stale_staging(&state, DEFAULT_MAX_UPLOAD_IDLE_SECS);
        assert_eq!(report.freed_bytes, 4096 + 512 + 8192);
        assert_eq!(report.cleaned_jobs, 2); // expired upload + failed leftover
        assert_eq!(report.removed_orphan_dirs, 1);

        // Expired upload must be marked failed & deleted from disk
        assert!(!expired_dir.exists());
        let exp_job = load_job(&state.db, expired_id).unwrap();
        assert_eq!(exp_job.status, "failed");
        assert!(exp_job.error.unwrap_or_default().contains("délai"));

        // Orphan and failed residual must be gone
        assert!(!orphan_dir.exists());
        assert!(!failed_dir.exists());

        // Ready job & fresh upload MUST be preserved untouched!
        assert!(ready_file.exists());
        let ready_job = load_job(&state.db, ready_id).unwrap();
        assert_eq!(ready_job.status, "ready");
        assert!(fresh_file.exists());
        let fresh_job = load_job(&state.db, fresh_id).unwrap();
        assert_eq!(fresh_job.status, "uploading");

        // Post-cleanup status should report 0 stale / 0 orphans / 0 failed leftovers
        assert_eq!(report.status.files_count, 2);
        assert_eq!(report.status.total_bytes, 2048 + 1024);
        assert_eq!(report.status.stale_uploads_count, 0);
        assert_eq!(report.status.orphan_dirs_count, 0);
        assert_eq!(report.status.failed_with_staging_count, 0);

        let _ = fs::remove_dir_all(&root);
    }

    fn write_test_zip(path: &Path, files: &[(&str, &[u8])]) {
        use std::io::Write;
        let f = fs::File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }

    fn write_test_7z(archive_path: &Path, work_dir: &Path, files: &[(&str, &[u8])]) {
        let src_dir = work_dir.join(format!("7z_src_{}", Uuid::new_v4()));
        fs::create_dir_all(&src_dir).unwrap();
        for (rel, data) in files {
            let p = src_dir.join(rel);
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&p, data).unwrap();
        }
        let bin = if Path::new("/usr/bin/7zz").exists() {
            "7zz"
        } else {
            "7z"
        };
        let status = std::process::Command::new(bin)
            .arg("a")
            .arg("-y")
            .arg(archive_path)
            .arg(".")
            .current_dir(&src_dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("7z/7zz must be available");
        assert!(status.success(), "7z archive creation failed");
        let _ = fs::remove_dir_all(&src_dir);
    }

    #[test]
    fn test_duplicate_detection_cross_format_zip_7z_raw_and_multifile() {
        let (state, root) = make_test_state();
        let roms_snes = state.config.default_roms_dir.join("snes");
        fs::create_dir_all(&roms_snes).unwrap();
        let staging = state.config.staging_dir();

        // Prepare identical ROM payload
        let mut rom_bytes = vec![0x55u8; 4096];
        rom_bytes[0..8].copy_from_slice(b"SMW_TEST");

        // 1. Existing game in library stored as `.zip` with an extra readme.txt
        let existing_zip = roms_snes.join("Super Mario World (USA).zip");
        write_test_zip(
            &existing_zip,
            &[
                ("Super Mario World (USA).sfc", &rom_bytes),
                ("readme.txt", b"Downloaded from archive"),
            ],
        );
        let zip_fp = compute_content_fingerprint(&existing_zip, None).unwrap();
        let zip_hashes = compute_file_hashes(&existing_zip).unwrap();

        let existing_game_id: i64 = {
            let conn = state.db.get().unwrap();
            let now = Utc::now().to_rfc3339();
            conn.execute(
                "INSERT INTO games (
                    system_id, filename, file_path, file_size, crc32, md5, sha1, title,
                    content_fingerprint, inner_size, created_at, updated_at
                ) VALUES ('snes', 'Super Mario World (USA).zip', ?1, ?2, ?3, ?4, ?5, 'Super Mario World', ?6, ?7, ?8, ?8)",
                params![
                    existing_zip.to_string_lossy().to_string(),
                    fs::metadata(&existing_zip).unwrap().len() as i64,
                    zip_hashes.crc32,
                    zip_hashes.md5,
                    zip_hashes.sha1,
                    zip_fp.fingerprint,
                    zip_fp.inner_size,
                    now
                ],
            )
            .unwrap();
            conn.last_insert_rowid()
        };

        // 2. Incoming `.7z` containing the exact same ROM renamed inside a subfolder!
        let incoming_7z = staging.join("SMW_French_Backup.7z");
        write_test_7z(&incoming_7z, &root, &[("sub/smw_renamed.sfc", &rom_bytes)]);
        let fp_7z = compute_content_fingerprint(&incoming_7z, None).unwrap();
        assert_eq!(zip_fp.fingerprint, fp_7z.fingerprint);

        let dup_7z = find_duplicate_match(
            &state.db,
            &DuplicateCheckInput {
                current_job_id: "job-incoming-7z",
                staged_path: &incoming_7z,
                original_filename: "SMW_French_Backup.7z",
                file_size: fs::metadata(&incoming_7z).unwrap().len() as i64,
                crc32: None,
                md5: None,
                sha1: None,
                content_fp: Some(&fp_7z),
                system_id: Some("snes"),
                content_kind: Some("base"),
                title_id: None,
                version: None,
                roms_dir: Some(&state.config.default_roms_dir.to_string_lossy()),
            },
        )
        .expect("identical ROM inside .7z must be detected as duplicate of .zip");
        assert_eq!(dup_7z.existing_game_id, Some(existing_game_id));
        assert!(dup_7z.message.contains("Doublon"));

        // 3. Incoming uncompressed `.sfc` (renamed!) -> must ALSO match the `.zip` in library
        let incoming_raw = staging.join("Mon_Super_Mario.sfc");
        fs::write(&incoming_raw, &rom_bytes).unwrap();
        let fp_raw = compute_content_fingerprint(&incoming_raw, None).unwrap();
        assert_eq!(zip_fp.fingerprint, fp_raw.fingerprint);

        let dup_raw = find_duplicate_match(
            &state.db,
            &DuplicateCheckInput {
                current_job_id: "job-incoming-raw",
                staged_path: &incoming_raw,
                original_filename: "Mon_Super_Mario.sfc",
                file_size: rom_bytes.len() as i64,
                crc32: fp_raw.inner_crc32.as_deref(),
                md5: None,
                sha1: None,
                content_fp: Some(&fp_raw),
                system_id: Some("snes"),
                content_kind: Some("base"),
                title_id: None,
                version: None,
                roms_dir: Some(&state.config.default_roms_dir.to_string_lossy()),
            },
        )
        .expect("uncompressed ROM must match existing .zip duplicate");
        assert_eq!(dup_raw.existing_game_id, Some(existing_game_id));

        // 4. Multi-file archive `.zip` vs `.7z` (different filenames/folders inside) -> identical set fingerprint
        let multi_zip = staging.join("arcade_set.zip");
        let multi_7z = staging.join("arcade_repack.7z");
        let chip_a = b"ROM_CHIP_A_DATA_0123456789";
        let chip_b = b"ROM_CHIP_B_DATA_ABCDEFGHIJ_EXTRA";
        write_test_zip(&multi_zip, &[("rom1.bin", chip_a), ("rom2.bin", chip_b)]);
        write_test_7z(
            &multi_7z,
            &root,
            &[("folder/b_renamed.bin", chip_b), ("folder/a_renamed.bin", chip_a)],
        );
        let mfp_zip = compute_content_fingerprint(&multi_zip, None).unwrap();
        let mfp_7z = compute_content_fingerprint(&multi_7z, None).unwrap();
        assert!(mfp_zip.fingerprint.starts_with("set:2:"));
        assert_eq!(mfp_zip.fingerprint, mfp_7z.fingerprint);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_duplicate_detection_updates_dlcs_title_id_and_active_queue() {
        let (state, root) = make_test_state();
        let roms_switch = state.config.default_roms_dir.join("switch");
        let updates_dir = roms_switch.join("_updates");
        let dlc_dir = roms_switch.join("_dlc");
        fs::create_dir_all(&updates_dir).unwrap();
        fs::create_dir_all(&dlc_dir).unwrap();
        let staging = state.config.staging_dir();
        let now = Utc::now().to_rfc3339();

        // Create a real base game + existing Update v393216 (.nsp) + existing DLC (.nsp)
        let base_file = roms_switch.join("Pokemon Sword [0100ABF008968000].nsp");
        let upd_file = updates_dir.join("Pokemon Sword [0100ABF008968800][v393216].nsp");
        let dlc_file = dlc_dir.join("Pokemon Sword Expansion Pass [0100ABF008969001].nsp");
        fs::write(&base_file, b"PFS0base_game_payload_1234").unwrap();
        fs::write(&upd_file, b"PFS0update_v393216_payload").unwrap();
        fs::write(&dlc_file, b"PFS0dlc_001_payload_bytes").unwrap();

        let base_fp = compute_content_fingerprint(&base_file, None).unwrap();
        let upd_fp = compute_content_fingerprint(&upd_file, None).unwrap();
        let dlc_fp = compute_content_fingerprint(&dlc_file, None).unwrap();

        let base_game_id: i64 = {
            let conn = state.db.get().unwrap();
            conn.execute(
                "INSERT INTO games (
                    system_id, filename, file_path, file_size, title, title_id,
                    content_fingerprint, inner_size, created_at, updated_at
                ) VALUES ('switch', 'Pokemon Sword [0100ABF008968000].nsp', ?1, 26, 'Pokemon Sword', '0100ABF008968000', ?2, ?3, ?4, ?4)",
                params![base_file.to_string_lossy().to_string(), base_fp.fingerprint, base_fp.inner_size, now],
            )
            .unwrap();
            let gid = conn.last_insert_rowid();

            conn.execute(
                "INSERT INTO game_extras (
                    game_id, kind, title, version, title_id, filename, file_path, file_size,
                    content_fingerprint, inner_size, created_at
                ) VALUES (?1, 'update', 'Mise à jour v393216', 'v393216', '0100ABF008968800', 'Pokemon Sword [0100ABF008968800][v393216].nsp', ?2, 26, ?3, ?4, ?5)",
                params![gid, upd_file.to_string_lossy().to_string(), upd_fp.fingerprint, upd_fp.inner_size, now],
            )
            .unwrap();

            conn.execute(
                "INSERT INTO game_extras (
                    game_id, kind, title, version, title_id, filename, file_path, file_size,
                    content_fingerprint, inner_size, created_at
                ) VALUES (?1, 'dlc', 'Expansion Pass', NULL, '0100ABF008969001', 'Pokemon Sword Expansion Pass [0100ABF008969001].nsp', ?2, 25, ?3, ?4, ?5)",
                params![gid, dlc_file.to_string_lossy().to_string(), dlc_fp.fingerprint, dlc_fp.inner_size, now],
            )
            .unwrap();

            // Also insert an active pending:// shell for another game to confirm it NEVER triggers false duplicate!
            conn.execute(
                "INSERT INTO games (
                    system_id, filename, file_path, file_size, title, title_id, created_at, updated_at
                ) VALUES ('switch', 'Zelda (Jeu de base non importé)', 'pending://switch/test-shell', 0, 'Zelda', '0100F2C0115B6000', ?1, ?1)",
                params![now],
            )
            .unwrap();
            gid
        };

        // 1. Same Update as .nsz (different bytes/CRC32, SAME TitleID + same version v393216) -> MUST be caught!
        let incoming_upd_nsz = staging.join("Pokemon_Sword_Upd_1.3.2.nsz");
        fs::write(&incoming_upd_nsz, b"PFS0compressed_nsz_different_bytes").unwrap();
        let incoming_upd_fp = compute_content_fingerprint(&incoming_upd_nsz, None).unwrap();
        let dup_upd = find_duplicate_match(
            &state.db,
            &DuplicateCheckInput {
                current_job_id: "job-upd-nsz",
                staged_path: &incoming_upd_nsz,
                original_filename: "Pokemon_Sword_Upd_1.3.2.nsz",
                file_size: 34,
                crc32: incoming_upd_fp.inner_crc32.as_deref(),
                md5: None,
                sha1: None,
                content_fp: Some(&incoming_upd_fp),
                system_id: Some("switch"),
                content_kind: Some("update"),
                title_id: Some("0100ABF008968800"),
                version: Some("v393216"),
                roms_dir: Some(&state.config.default_roms_dir.to_string_lossy()),
            },
        )
        .expect("same Update TitleID + version in .nsz must be caught as duplicate");
        assert_eq!(dup_upd.existing_game_id, Some(base_game_id));

        // 2. NEWER Update version v458752 for the same Update TitleID -> MUST BE ALLOWED!
        let incoming_newer_upd = staging.join("Pokemon_Sword_Upd_v458752.nsz");
        fs::write(&incoming_newer_upd, b"PFS0newer_update_v458752_bytes").unwrap();
        let newer_fp = compute_content_fingerprint(&incoming_newer_upd, None).unwrap();
        let not_dup_newer = find_duplicate_match(
            &state.db,
            &DuplicateCheckInput {
                current_job_id: "job-upd-newer",
                staged_path: &incoming_newer_upd,
                original_filename: "Pokemon_Sword_Upd_v458752.nsz",
                file_size: 30,
                crc32: newer_fp.inner_crc32.as_deref(),
                md5: None,
                sha1: None,
                content_fp: Some(&newer_fp),
                system_id: Some("switch"),
                content_kind: Some("update"),
                title_id: Some("0100ABF008968800"),
                version: Some("v458752"),
                roms_dir: Some(&state.config.default_roms_dir.to_string_lossy()),
            },
        );
        assert!(not_dup_newer.is_none(), "newer update version must not be flagged as duplicate");

        // 3. Same DLC as .nsz (different bytes, SAME DLC TitleID 0100ABF008969001) -> MUST be caught!
        let incoming_dlc_nsz = staging.join("Sword_DLC_repack.nsz");
        fs::write(&incoming_dlc_nsz, b"PFS0different_dlc_nsz_bytes").unwrap();
        let dlc_nsz_fp = compute_content_fingerprint(&incoming_dlc_nsz, None).unwrap();
        let dup_dlc = find_duplicate_match(
            &state.db,
            &DuplicateCheckInput {
                current_job_id: "job-dlc-nsz",
                staged_path: &incoming_dlc_nsz,
                original_filename: "Sword_DLC_repack.nsz",
                file_size: 27,
                crc32: dlc_nsz_fp.inner_crc32.as_deref(),
                md5: None,
                sha1: None,
                content_fp: Some(&dlc_nsz_fp),
                system_id: Some("switch"),
                content_kind: Some("dlc"),
                title_id: Some("0100ABF008969001"),
                version: None,
                roms_dir: Some(&state.config.default_roms_dir.to_string_lossy()),
            },
        )
        .expect("same DLC TitleID in .nsz must be caught as duplicate");
        assert_eq!(dup_dlc.existing_game_id, Some(base_game_id));

        // 4. Real Base Game upgrading a `pending://` shell -> MUST NOT be flagged as duplicate!
        let zelda_base = staging.join("Zelda TOTK [0100F2C0115B6000].nsp");
        fs::write(&zelda_base, b"PFS0zelda_real_base_game_rom").unwrap();
        let zelda_fp = compute_content_fingerprint(&zelda_base, None).unwrap();
        let not_dup_shell = find_duplicate_match(
            &state.db,
            &DuplicateCheckInput {
                current_job_id: "job-zelda-base",
                staged_path: &zelda_base,
                original_filename: "Zelda TOTK [0100F2C0115B6000].nsp",
                file_size: 28,
                crc32: zelda_fp.inner_crc32.as_deref(),
                md5: None,
                sha1: None,
                content_fp: Some(&zelda_fp),
                system_id: Some("switch"),
                content_kind: Some("base"),
                title_id: Some("0100F2C0115B6000"),
                version: None,
                roms_dir: Some(&state.config.default_roms_dir.to_string_lossy()),
            },
        );
        assert!(not_dup_shell.is_none(), "pending:// shell must never block importing the real base ROM");

        // 5. Same-batch active queue deduplication (Job 1 is `ready` with zelda_fp, Job 2 has same content!)
        {
            let conn = state.db.get().unwrap();
            conn.execute(
                "INSERT INTO import_jobs (
                    id, original_filename, staged_path, file_size, status, progress,
                    stage_detail, content_kind, title_id, content_fingerprint, inner_size, created_at, updated_at
                ) VALUES ('job-zelda-1', 'Zelda.zip', '/tmp/z1', 28, 'ready', 75, 'ready', 'base', '0100F2C0115B6000', ?1, ?2, ?3, ?3)",
                params![zelda_fp.fingerprint, zelda_fp.inner_size, now],
            )
            .unwrap();
        }
        let dup_queue = find_duplicate_match(
            &state.db,
            &DuplicateCheckInput {
                current_job_id: "job-zelda-2",
                staged_path: &zelda_base,
                original_filename: "Zelda.7z",
                file_size: 28,
                crc32: zelda_fp.inner_crc32.as_deref(),
                md5: None,
                sha1: None,
                content_fp: Some(&zelda_fp),
                system_id: Some("switch"),
                content_kind: Some("base"),
                title_id: Some("0100F2C0115B6000"),
                version: None,
                roms_dir: Some(&state.config.default_roms_dir.to_string_lossy()),
            },
        )
        .expect("duplicate file in active import queue must be rejected");
        assert!(dup_queue.message.contains("file d'importation"));

        let _ = fs::remove_dir_all(&root);
    }
}
