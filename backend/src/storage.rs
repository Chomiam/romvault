use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use walkdir::WalkDir;

use crate::auth::AuthUser;
use crate::compressor::{
    analyze_library_candidates, detect_available_tools, tool_info_for_policy, AnalysisOptions,
    CompressionToolsStatus,
};
use crate::db::get_settings;
use crate::systems::{
    compression_policy_for_system, find_system, CompressionStrategy, ESDE_SYSTEMS,
};
use crate::AppState;

const DISK_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeInfo {
    pub path: String,
    pub exists: bool,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub used_percent: f64,
    pub device_id: u64,
    /// "ok" (< 75%), "warning" (75-89.9%), "critical" (>= 90%)
    pub alert_level: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataBreakdown {
    pub db_bytes: u64,
    pub media_bytes: u64,
    pub media_files_count: u64,
    pub staging_bytes: u64,
    pub staging_files_count: u64,
    pub temp_compress_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageTotals {
    pub games_count: i64,
    pub extras_count: i64,
    pub base_bytes: i64,
    pub updates_bytes: i64,
    pub dlcs_bytes: i64,
    pub total_roms_bytes: i64,
    pub unindexed_roms_bytes: u64,
    pub optimizable_count: i64,
    pub optimizable_bytes: i64,
    pub estimated_savings_bytes: i64,
    pub already_saved_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageConsoleBreakdown {
    pub system_id: String,
    pub name: String,
    pub short_name: String,
    pub accent_color: String,
    pub category: String,
    pub games_count: i64,
    pub extras_count: i64,
    pub base_bytes: i64,
    pub updates_bytes: i64,
    pub dlcs_bytes: i64,
    pub total_bytes: i64,
    pub strategy: CompressionStrategy,
    pub target_format: String,
    pub playable_directly: bool,
    pub tool_available: bool,
    pub tool_name: String,
    pub optimizable_count: i64,
    pub optimizable_bytes: i64,
    pub estimated_savings_bytes: i64,
    pub already_saved_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageLargestFile {
    pub item_key: String,
    /// "game" | "extra"
    pub kind: String,
    pub extra_kind: Option<String>,
    pub id: i64,
    pub game_id: i64,
    pub system_id: String,
    pub system_name: String,
    pub accent_color: String,
    pub title: String,
    pub filename: String,
    pub file_size: i64,
    pub current_format: String,
    pub target_format: String,
    pub compression_status: String,
    pub reason: Option<String>,
    pub estimated_savings_bytes: i64,
    pub playable_directly: bool,
    pub tool_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageOverviewResponse {
    pub roms_volume: VolumeInfo,
    pub data_volume: VolumeInfo,
    pub same_filesystem: bool,
    pub data_breakdown: DataBreakdown,
    pub totals: StorageTotals,
    pub consoles: Vec<StorageConsoleBreakdown>,
    pub largest_files: Vec<StorageLargestFile>,
    pub tools: CompressionToolsStatus,
}

#[derive(Debug, Clone)]
struct DiskScanSnapshot {
    roms_dir: PathBuf,
    data_dir: PathBuf,
    captured_at: Instant,
    media_bytes: u64,
    media_files_count: u64,
    staging_bytes: u64,
    staging_files_count: u64,
    temp_compress_bytes: u64,
    unindexed_roms_bytes: u64,
}

static DISK_CACHE: OnceLock<Mutex<Option<DiskScanSnapshot>>> = OnceLock::new();

fn disk_cache() -> &'static Mutex<Option<DiskScanSnapshot>> {
    DISK_CACHE.get_or_init(|| Mutex::new(None))
}

pub fn invalidate_storage_cache() {
    if let Ok(mut guard) = disk_cache().lock() {
        *guard = None;
    }
}

/// Inspect a filesystem mount via POSIX `statvfs` + `MetadataExt::dev()` (zero subprocesses, < 1 ms).
/// Uses `f_bavail * f_frsize` for real non-root available space.
pub fn get_volume_info(path: &Path) -> VolumeInfo {
    let display_path = path.to_string_lossy().to_string();
    let probe_path = if path.exists() {
        path.to_path_buf()
    } else {
        return VolumeInfo {
            path: display_path,
            exists: false,
            total_bytes: 0,
            used_bytes: 0,
            available_bytes: 0,
            used_percent: 0.0,
            device_id: 0,
            alert_level: "ok".to_string(),
        };
    };

    let device_id = fs::metadata(&probe_path).map(|m| m.dev()).unwrap_or(0);

    let Ok(c_path) = CString::new(probe_path.as_os_str().as_bytes()) else {
        return VolumeInfo {
            path: display_path,
            exists: true,
            total_bytes: 0,
            used_bytes: 0,
            available_bytes: 0,
            used_percent: 0.0,
            device_id,
            alert_level: "ok".to_string(),
        };
    };

    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return VolumeInfo {
            path: display_path,
            exists: true,
            total_bytes: 0,
            used_bytes: 0,
            available_bytes: 0,
            used_percent: 0.0,
            device_id,
            alert_level: "ok".to_string(),
        };
    }

    let frsize = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    let total_bytes = (stat.f_blocks as u64).saturating_mul(frsize);
    let free_bytes = (stat.f_bfree as u64).saturating_mul(frsize);
    let available_bytes = (stat.f_bavail as u64).saturating_mul(frsize);
    let used_bytes = total_bytes.saturating_sub(free_bytes);

    let effective_total = used_bytes.saturating_add(available_bytes);
    let used_percent = if effective_total > 0 {
        ((used_bytes as f64 / effective_total as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };

    let alert_level = if used_percent >= 90.0 {
        "critical"
    } else if used_percent >= 75.0 {
        "warning"
    } else {
        "ok"
    }
    .to_string();

    VolumeInfo {
        path: display_path,
        exists: true,
        total_bytes,
        used_bytes,
        available_bytes,
        used_percent,
        device_id,
        alert_level,
    }
}

fn dir_size_and_count(root: &Path) -> (u64, u64) {
    if !root.exists() {
        return (0, 0);
    }
    let mut bytes = 0u64;
    let mut count = 0u64;
    for entry in WalkDir::new(root).into_iter().filter_map(|e| e.ok()) {
        if entry.file_type().is_file() {
            count += 1;
            if let Ok(m) = entry.metadata() {
                bytes = bytes.saturating_add(m.len());
            }
        }
    }
    (bytes, count)
}

fn compute_db_bytes(data_dir: &Path) -> u64 {
    ["romvault.db", "romvault.db-wal", "romvault.db-shm"]
        .iter()
        .map(|name| {
            fs::metadata(data_dir.join(name))
                .map(|m| m.len())
                .unwrap_or(0)
        })
        .sum()
}

fn scan_disk_cached(
    roms_dir: &Path,
    data_dir: &Path,
    indexed_paths: &HashSet<String>,
    force_refresh: bool,
) -> DiskScanSnapshot {
    if !force_refresh {
        if let Ok(guard) = disk_cache().lock() {
            if let Some(ref snap) = *guard {
                if snap.roms_dir == roms_dir
                    && snap.data_dir == data_dir
                    && snap.captured_at.elapsed() < DISK_CACHE_TTL
                {
                    return snap.clone();
                }
            }
        }
    }

    let (media_bytes, media_files_count) = dir_size_and_count(&data_dir.join("media"));
    let (staging_bytes, staging_files_count) = dir_size_and_count(&data_dir.join("staging"));
    let (temp_compress_bytes, _) = dir_size_and_count(&roms_dir.join(".romvault_tmp"));

    let mut unindexed_roms_bytes = 0u64;
    if roms_dir.exists() {
        for entry in WalkDir::new(roms_dir)
            .max_depth(4)
            .into_iter()
            .filter_entry(|e| e.file_name().to_string_lossy() != ".romvault_tmp")
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let p_str = entry.path().to_string_lossy();
            if !indexed_paths.contains(p_str.as_ref()) {
                if let Ok(m) = entry.metadata() {
                    unindexed_roms_bytes = unindexed_roms_bytes.saturating_add(m.len());
                }
            }
        }
    }

    let snap = DiskScanSnapshot {
        roms_dir: roms_dir.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        captured_at: Instant::now(),
        media_bytes,
        media_files_count,
        staging_bytes,
        staging_files_count,
        temp_compress_bytes,
        unindexed_roms_bytes,
    };

    if let Ok(mut guard) = disk_cache().lock() {
        *guard = Some(snap.clone());
    }
    snap
}

#[derive(Debug, Deserialize, Default)]
pub struct RefreshQuery {
    pub refresh: Option<String>,
}

fn is_refresh_requested(q: &RefreshQuery) -> bool {
    matches!(
        q.refresh.as_deref().map(|s| s.to_ascii_lowercase()).as_deref(),
        Some("1") | Some("true") | Some("yes")
    )
}

pub async fn get_storage_tools(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Query(q): Query<RefreshQuery>,
) -> impl IntoResponse {
    let data_dir = state.config.data_dir.clone();
    let refresh = is_refresh_requested(&q);
    match tokio::task::spawn_blocking(move || detect_available_tools(&data_dir, refresh)).await {
        Ok(tools) => Json(tools).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub async fn get_storage_overview(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Query(q): Query<RefreshQuery>,
) -> impl IntoResponse {
    let refresh = is_refresh_requested(&q);
    let roms_dir_str = get_settings(&state.db, &state.config.jwt_secret)
        .map(|s| s.roms_dir)
        .unwrap_or_else(|_| state.config.default_roms_dir.to_string_lossy().to_string());
    let data_dir = state.config.data_dir.clone();
    let pool = state.db.clone();

    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<StorageOverviewResponse> {
        let roms_path = PathBuf::from(&roms_dir_str);
        let roms_volume = get_volume_info(&roms_path);
        let data_volume = get_volume_info(&data_dir);
        let same_filesystem = roms_volume.exists
            && data_volume.exists
            && roms_volume.device_id != 0
            && roms_volume.device_id == data_volume.device_id;

        let tools = detect_available_tools(&data_dir, refresh);
        let conn = pool.get()?;

        // Gather indexed paths (games + extras) for unindexed disk computation
        let mut indexed_paths: HashSet<String> = HashSet::new();
        if let Ok(mut stmt) =
            conn.prepare("SELECT file_path FROM games WHERE file_path NOT LIKE 'pending://%'")
        {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for fp in rows.flatten() {
                    indexed_paths.insert(fp);
                }
            }
        }
        if let Ok(mut stmt) = conn.prepare("SELECT file_path FROM game_extras") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for fp in rows.flatten() {
                    indexed_paths.insert(fp);
                }
            }
        }

        // Fast candidate analysis across library (also resolves optical companion paths)
        let candidates =
            analyze_library_candidates(&conn, &tools, &AnalysisOptions::default());

        // Release SQLite pool connection BEFORE disk WalkDir traversal
        drop(conn);

        // Mark companion files as accounted-for indexed paths so .bin tracks aren't counted as "unindexed"
        for c in &candidates {
            if !c.companion_files.is_empty() {
                if let Some(parent) = Path::new(&c.file_path).parent() {
                    for comp in &c.companion_files {
                        indexed_paths.insert(parent.join(comp).to_string_lossy().to_string());
                    }
                }
            }
        }

        let db_bytes = compute_db_bytes(&data_dir);
        let disk_snap = scan_disk_cached(&roms_path, &data_dir, &indexed_paths, refresh);

        // Per-console SQLite aggregation
        struct ConsoleAcc {
            games_count: i64,
            extras_count: i64,
            base_bytes: i64,
            updates_bytes: i64,
            dlcs_bytes: i64,
            optimizable_count: i64,
            optimizable_bytes: i64,
            estimated_savings_bytes: i64,
            already_saved_bytes: i64,
        }
        let mut per_console: HashMap<String, ConsoleAcc> = HashMap::new();

        // Base games counts & sizes (from candidates so companion .bin tracks aren't double-counted and are included in base_bytes)
        let mut total_games_count = 0i64;
        let mut total_extras_count = 0i64;
        let mut total_base_bytes = 0i64;
        let mut total_updates_bytes = 0i64;
        let mut total_dlcs_bytes = 0i64;
        let mut total_optimizable_count = 0i64;
        let mut total_optimizable_bytes = 0i64;
        let mut total_estimated_savings = 0i64;
        let mut total_already_saved = 0i64;

        for c in &candidates {
            let acc = per_console.entry(c.system_id.clone()).or_insert(ConsoleAcc {
                games_count: 0,
                extras_count: 0,
                base_bytes: 0,
                updates_bytes: 0,
                dlcs_bytes: 0,
                optimizable_count: 0,
                optimizable_bytes: 0,
                estimated_savings_bytes: 0,
                already_saved_bytes: 0,
            });

            if c.target_kind == "game" {
                acc.games_count += 1;
                acc.base_bytes += c.source_size;
                total_games_count += 1;
                total_base_bytes += c.source_size;
            } else {
                acc.extras_count += 1;
                total_extras_count += 1;
                if c.extra_kind.as_deref() == Some("update") {
                    acc.updates_bytes += c.source_size;
                    total_updates_bytes += c.source_size;
                } else {
                    acc.dlcs_bytes += c.source_size;
                    total_dlcs_bytes += c.source_size;
                }
            }

            acc.already_saved_bytes += c.already_saved_bytes;
            total_already_saved += c.already_saved_bytes;

            if c.status == "optimizable" {
                acc.optimizable_count += 1;
                acc.optimizable_bytes += c.source_size;
                acc.estimated_savings_bytes += c.estimated_savings_bytes;
                total_optimizable_count += 1;
                total_optimizable_bytes += c.source_size;
                total_estimated_savings += c.estimated_savings_bytes;
            }
        }

        let mut consoles: Vec<StorageConsoleBreakdown> = ESDE_SYSTEMS
            .iter()
            .filter_map(|sys| {
                let acc = per_console.get(sys.id)?;
                if acc.games_count == 0 && acc.extras_count == 0 {
                    return None;
                }
                let policy = compression_policy_for_system(sys.id)?;
                let (tool_available, tool_name, target_format, playable_directly) =
                    tool_info_for_policy(&policy, &tools);
                Some(StorageConsoleBreakdown {
                    system_id: sys.id.to_string(),
                    name: sys.name.to_string(),
                    short_name: sys.short_name.to_string(),
                    accent_color: sys.accent_color.to_string(),
                    category: sys.category.to_string(),
                    games_count: acc.games_count,
                    extras_count: acc.extras_count,
                    base_bytes: acc.base_bytes,
                    updates_bytes: acc.updates_bytes,
                    dlcs_bytes: acc.dlcs_bytes,
                    total_bytes: acc.base_bytes + acc.updates_bytes + acc.dlcs_bytes,
                    strategy: policy.strategy,
                    target_format,
                    playable_directly,
                    tool_available,
                    tool_name,
                    optimizable_count: acc.optimizable_count,
                    optimizable_bytes: acc.optimizable_bytes,
                    estimated_savings_bytes: acc.estimated_savings_bytes,
                    already_saved_bytes: acc.already_saved_bytes,
                })
            })
            .collect();
        consoles.sort_by(|a, b| b.total_bytes.cmp(&a.total_bytes));

        // Top 25 largest files
        let mut sorted_candidates = candidates;
        sorted_candidates.sort_by(|a, b| b.source_size.cmp(&a.source_size));
        let largest_files: Vec<StorageLargestFile> = sorted_candidates
            .into_iter()
            .take(25)
            .map(|c| {
                let sys = find_system(&c.system_id);
                StorageLargestFile {
                    item_key: c.item_key,
                    kind: c.target_kind,
                    extra_kind: c.extra_kind,
                    id: c.id,
                    game_id: c.game_id,
                    system_id: c.system_id,
                    system_name: sys.map(|s| s.short_name.to_string()).unwrap_or(c.system_name),
                    accent_color: c.accent_color,
                    title: c.title,
                    filename: c.filename,
                    file_size: c.source_size,
                    current_format: c.current_format,
                    target_format: c.target_format,
                    compression_status: c.status,
                    reason: c.reason,
                    estimated_savings_bytes: c.estimated_savings_bytes,
                    playable_directly: c.playable_directly,
                    tool_available: c.tool_available,
                }
            })
            .collect();

        let total_roms_bytes = total_base_bytes + total_updates_bytes + total_dlcs_bytes;

        Ok(StorageOverviewResponse {
            roms_volume,
            data_volume,
            same_filesystem,
            data_breakdown: DataBreakdown {
                db_bytes,
                media_bytes: disk_snap.media_bytes,
                media_files_count: disk_snap.media_files_count,
                staging_bytes: disk_snap.staging_bytes,
                staging_files_count: disk_snap.staging_files_count,
                temp_compress_bytes: disk_snap.temp_compress_bytes,
            },
            totals: StorageTotals {
                games_count: total_games_count,
                extras_count: total_extras_count,
                base_bytes: total_base_bytes,
                updates_bytes: total_updates_bytes,
                dlcs_bytes: total_dlcs_bytes,
                total_roms_bytes,
                unindexed_roms_bytes: disk_snap.unindexed_roms_bytes,
                optimizable_count: total_optimizable_count,
                optimizable_bytes: total_optimizable_bytes,
                estimated_savings_bytes: total_estimated_savings,
                already_saved_bytes: total_already_saved,
            },
            consoles,
            largest_files,
            tools,
        })
    })
    .await;

    match res {
        Ok(Ok(payload)) => Json(payload).into_response(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_volume_info_temp_dir() {
        let dir = std::env::temp_dir().join(format!("romvault_vol_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        let info = get_volume_info(&dir);
        assert!(info.exists);
        assert!(info.total_bytes > 0, "total_bytes should be > 0");
        assert!(info.available_bytes <= info.total_bytes);
        assert!(info.used_percent >= 0.0 && info.used_percent <= 100.0);
        assert!(matches!(
            info.alert_level.as_str(),
            "ok" | "warning" | "critical"
        ));

        // Same directory on same filesystem shares device_id
        let sub = dir.join("nested");
        fs::create_dir_all(&sub).unwrap();
        let info2 = get_volume_info(&sub);
        assert_eq!(info.device_id, info2.device_id);

        // Non-existent path returns exists = false
        let missing = dir.join("does_not_exist");
        let missing_info = get_volume_info(&missing);
        assert!(!missing_info.exists);
        assert_eq!(missing_info.total_bytes, 0);

        let _ = fs::remove_dir_all(&dir);
    }
}
