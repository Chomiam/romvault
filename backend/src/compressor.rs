use anyhow::{anyhow, Result};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use md5::{Digest as Md5Digest, Md5};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;
use tokio::process::Command as TokioCommand;
use tokio::sync::Mutex;
use tracing::{info, warn};
use walkdir::WalkDir;
use zip::CompressionMethod;

use crate::audit::log_event;
use crate::auth::{AdminUser, AuthUser};
use crate::db::{get_settings, DbPool};
use crate::scanner::{
    compute_content_fingerprint, compute_file_hashes, compute_full_file_crc32, FULL_HASH_MAX_BYTES,
};
use crate::storage::{get_volume_info, invalidate_storage_cache};
use crate::systems::{
    compression_policy_for_system, find_system, inspect_archive_checked, sevenzip_bin,
    CompressionPolicy, CompressionStrategy,
};
use crate::AppState;

pub const DEFAULT_SAFETY_MARGIN_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB
const TOOLS_CACHE_TTL: Duration = Duration::from_secs(30);
const DEFAULT_WATCHDOG_SECS: u64 = 20 * 60; // 20 minutes without progress/disk activity
const INTER_FILE_COOPERATIVE_PAUSE_MS: u64 = 150;

// ============================================================================
// 0. CPU / I/O Priority Profiles & Error Classification
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CpuProfileConfig {
    /// "eco" | "balanced" | "performance"
    pub profile: String,
    pub max_threads: usize,
    pub nice_val: i32,
    /// true => ionice -c 3 (Idle), false => ionice -c 2 -n 7 (Best-Effort lowest)
    pub ionice_idle: bool,
    pub lzma2_dict: &'static str,
}

/// Computes bounded CPU thread count, nice value, I/O class, and LZMA2 dictionary size
/// so compression never starves the NAS UI, SMB, Jellyfin, or Docker host.
pub fn resolve_cpu_profile(
    profile: Option<&str>,
    available_cpus: usize,
    env_override: Option<usize>,
) -> CpuProfileConfig {
    let cpus = available_cpus.max(1);
    let normalized = match profile.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("eco") => "eco",
        Some("performance") => "performance",
        _ => "balanced",
    };

    let (default_threads, nice_val, ionice_idle, lzma2_dict) = match normalized {
        "eco" => ((cpus / 4).max(1).min(2), 19, true, "32m"),
        "performance" => (((cpus * 3) / 4).clamp(1, 6), 15, false, "64m"),
        _ => ((cpus / 2).clamp(1, 4), 19, true, "32m"),
    };

    let max_threads = env_override
        .filter(|&v| v > 0)
        .unwrap_or(default_threads)
        .max(1);

    CpuProfileConfig {
        profile: normalized.to_string(),
        max_threads,
        nice_val,
        ionice_idle,
        lzma2_dict,
    }
}

pub fn resolve_cpu_profile_from_env(profile: Option<&str>) -> CpuProfileConfig {
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    let env_override = std::env::var("COMPRESS_MAX_THREADS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&n| n > 0);
    resolve_cpu_profile(profile, cpus, env_override)
}

fn compression_watchdog_timeout() -> Duration {
    std::env::var("COMPRESS_WATCHDOG_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&s| s >= 30)
        .map(Duration::from_secs)
        .unwrap_or_else(|| Duration::from_secs(DEFAULT_WATCHDOG_SECS))
}

static IONICE_CACHE: OnceLock<Option<(String, bool)>> = OnceLock::new();

/// Detects `/usr/bin/ionice` (or `ionice` in PATH) and checks whether `-t` (`--ignore`) is supported
/// so restricted containers never fail on `ioprio_set`.
fn detect_ionice() -> Option<(String, bool)> {
    IONICE_CACHE
        .get_or_init(|| {
            let bin = find_binary_in_paths(&["/usr/bin/ionice", "ionice"])?;
            let ok_t = StdCommand::new(&bin)
                .args(["-t", "-c", "3", "true"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok_t {
                return Some((bin, true));
            }
            let ok_plain = StdCommand::new(&bin)
                .args(["-c", "3", "true"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok_plain {
                return Some((bin, false));
            }
            None
        })
        .clone()
}

/// Classifies a compression error message into a stable UI/journal error category.
pub fn classify_compression_error(msg: &str) -> &'static str {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("enospc")
        || lower.contains("no space left")
        || lower.contains("espace disque insuffisant")
        || lower.contains("disk full")
        || lower.contains("not enough space")
        || lower.contains("disque plein")
    {
        return "disk_full";
    }
    if lower.contains("timeout")
        || lower.contains("watchdog")
        || lower.contains("délai dépassé")
        || lower.contains("inactivité")
    {
        return "timeout";
    }
    if lower.contains("interrompu")
        || lower.contains("annulé")
        || lower.contains("arrêt brutal")
        || lower.contains("sigkill")
        || lower.contains("sigterm")
    {
        return "interrupted";
    }
    if lower.contains("vérification")
        || lower.contains("verify")
        || lower.contains("empreinte")
        || lower.contains("divergente")
        || lower.contains("intégrité")
        || lower.contains("vide (0 octet)")
    {
        return "verification_failed";
    }
    if lower.contains("introuvable")
        || lower.contains("no such file")
        || lower.contains("fichier source manquant")
        || lower.contains("n'existe pas")
    {
        return "missing_file";
    }
    if lower.contains("corromp")
        || lower.contains("wrong password")
        || lower.contains("chiffré")
        || lower.contains("encrypted")
        || lower.contains("headers error")
        || lower.contains("unexpected end of archive")
        || lower.contains("data error")
        || lower.contains("crc failed")
        || lower.contains("cannot open the file as archive")
        || lower.contains("is not archive")
        || lower.contains("aucun fichier extrait")
        || lower.contains("aucune image")
        || lower.contains("aucun fichier .nsp/.xci")
    {
        return "corrupted_source";
    }
    if lower.contains("permission denied")
        || lower.contains("accès refusé")
        || lower.contains("read-only file system")
        || lower.contains("input/output error")
        || lower.contains("i/o error")
        || lower.contains("échec rename")
        || lower.contains("échec déplacement")
        || lower.contains("échec sauvegarde")
        || lower.contains("erreur sqlite")
    {
        return "io_error";
    }
    "tool_error"
}

fn dir_total_bytes(dir: &Path) -> u64 {
    if !dir.exists() {
        return 0;
    }
    WalkDir::new(dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.metadata().map(|m| m.len()).unwrap_or(0))
        .sum()
}

fn is_enospc(err: &std::io::Error) -> bool {
    err.raw_os_error() == Some(libc::ENOSPC)
}

// ============================================================================
// 1. CLI Tool Detection
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolStatus {
    pub available: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChdmanToolStatus {
    pub available: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub supports_createdvd: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NszToolStatus {
    pub available: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub prod_keys_present: bool,
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionToolsStatus {
    pub sevenzip: ToolStatus,
    pub chdman: ChdmanToolStatus,
    pub dolphin_tool: ToolStatus,
    pub nsz: NszToolStatus,
}

static TOOLS_CACHE: OnceLock<StdMutex<Option<(Instant, PathBuf, CompressionToolsStatus)>>> =
    OnceLock::new();

fn find_binary_in_paths(candidates: &[&str]) -> Option<String> {
    let path_env = std::env::var_os("PATH").unwrap_or_default();
    let path_dirs: Vec<PathBuf> = std::env::split_paths(&path_env).collect();

    for cand in candidates {
        let p = Path::new(cand);
        if p.is_absolute() {
            if p.is_file() {
                return Some(p.to_string_lossy().to_string());
            }
            continue;
        }
        for dir in &path_dirs {
            let full = dir.join(cand);
            if full.is_file() {
                return Some(full.to_string_lossy().to_string());
            }
        }
    }
    None
}

fn first_non_empty_line(text: &str) -> Option<String> {
    text.lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .map(|s| s.to_string())
}

fn detect_sevenzip() -> ToolStatus {
    let bin = find_binary_in_paths(&["/usr/bin/7zz", "7zz", "/usr/bin/7z", "7z"]);
    let Some(bin_path) = bin else {
        return ToolStatus {
            available: false,
            binary_path: None,
            version: None,
        };
    };
    let version = StdCommand::new(&bin_path)
        .arg("i")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()
        .and_then(|o| {
            let out = String::from_utf8_lossy(&o.stdout);
            first_non_empty_line(&out)
        });
    ToolStatus {
        available: true,
        binary_path: Some(bin_path),
        version,
    }
}

fn detect_chdman() -> ChdmanToolStatus {
    let bin = find_binary_in_paths(&["chdman", "/usr/bin/chdman", "/usr/local/bin/chdman"]);
    let Some(bin_path) = bin else {
        return ChdmanToolStatus {
            available: false,
            binary_path: None,
            version: None,
            supports_createdvd: false,
        };
    };
    let output = StdCommand::new(&bin_path)
        .arg("help")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok();

    let (version, supports_createdvd) = if let Some(out) = output {
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let ver = first_non_empty_line(&combined);
        let has_dvd = combined.to_ascii_lowercase().contains("createdvd");
        (ver, has_dvd)
    } else {
        (None, false)
    };

    ChdmanToolStatus {
        available: true,
        binary_path: Some(bin_path),
        version,
        supports_createdvd,
    }
}

fn detect_dolphin_tool() -> ToolStatus {
    let bin = find_binary_in_paths(&[
        "dolphin-tool",
        "/usr/games/dolphin-tool",
        "/usr/local/bin/dolphin-tool",
        "/usr/bin/dolphin-tool",
    ]);
    let Some(bin_path) = bin else {
        return ToolStatus {
            available: false,
            binary_path: None,
            version: None,
        };
    };
    let version = StdCommand::new(&bin_path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()
        .and_then(|o| {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            first_non_empty_line(&combined)
        });
    ToolStatus {
        available: true,
        binary_path: Some(bin_path),
        version,
    }
}

fn detect_nsz(data_dir: &Path) -> NszToolStatus {
    let keys_path = data_dir.join("keys").join("prod.keys");
    let prod_keys_present = fs::metadata(&keys_path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false);

    let bin = find_binary_in_paths(&["nsz", "/usr/local/bin/nsz", "/usr/bin/nsz"]);
    let Some(bin_path) = bin else {
        return NszToolStatus {
            available: false,
            binary_path: None,
            version: None,
            prod_keys_present,
            ready: false,
        };
    };

    let version = StdCommand::new(&bin_path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()
        .and_then(|o| {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            first_non_empty_line(&combined)
        });

    NszToolStatus {
        available: true,
        binary_path: Some(bin_path),
        version,
        prod_keys_present,
        ready: prod_keys_present,
    }
}

pub fn detect_available_tools_fresh(data_dir: &Path) -> CompressionToolsStatus {
    CompressionToolsStatus {
        sevenzip: detect_sevenzip(),
        chdman: detect_chdman(),
        dolphin_tool: detect_dolphin_tool(),
        nsz: detect_nsz(data_dir),
    }
}

pub fn detect_available_tools(data_dir: &Path, refresh: bool) -> CompressionToolsStatus {
    let cache = TOOLS_CACHE.get_or_init(|| StdMutex::new(None));
    if !refresh {
        if let Ok(guard) = cache.lock() {
            if let Some((ts, ref cached_dir, ref tools)) = *guard {
                if cached_dir == data_dir && ts.elapsed() < TOOLS_CACHE_TTL {
                    return tools.clone();
                }
            }
        }
    }

    let fresh = detect_available_tools_fresh(data_dir);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), data_dir.to_path_buf(), fresh.clone()));
    }
    fresh
}

/// Returns `(tool_available, tool_name, target_format_display, playable_directly)` for a system policy.
pub fn tool_info_for_policy(
    policy: &CompressionPolicy,
    tools: &CompressionToolsStatus,
) -> (bool, String, String, bool) {
    let default_fmt = if policy.target_ext.is_empty() {
        "—".to_string()
    } else {
        format!(".{}", policy.target_ext)
    };
    match policy.strategy {
        CompressionStrategy::ChdCd | CompressionStrategy::ChdDvd => (
            tools.chdman.available,
            "chdman".to_string(),
            default_fmt,
            policy.playable_directly,
        ),
        CompressionStrategy::Rvz => (
            tools.dolphin_tool.available,
            "dolphin-tool".to_string(),
            default_fmt,
            policy.playable_directly,
        ),
        CompressionStrategy::ZipUltra => (
            tools.sevenzip.available,
            sevenzip_bin().to_string(),
            default_fmt,
            policy.playable_directly,
        ),
        CompressionStrategy::SevenZipMax => (
            tools.sevenzip.available,
            sevenzip_bin().to_string(),
            default_fmt,
            policy.playable_directly,
        ),
        CompressionStrategy::SwitchNszOr7z => {
            if tools.nsz.ready {
                (true, "nsz".to_string(), ".nsz / .xcz".to_string(), true)
            } else {
                (
                    tools.sevenzip.available,
                    sevenzip_bin().to_string(),
                    default_fmt,
                    policy.playable_directly,
                )
            }
        }
        CompressionStrategy::Skip => (true, "—".to_string(), default_fmt, policy.playable_directly),
    }
}

// ============================================================================
// 2. Pure-Rust ZIP Central Directory Inspection (zero decompression, < 1 ms)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZipInspectionKind {
    Stored,
    NonDeflate,
    DeflateSuboptimal,
    DeflateMax,
    Empty,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ZipInspection {
    pub kind: ZipInspectionKind,
    pub entry_count: usize,
    pub total_uncompressed_bytes: u64,
    pub total_compressed_bytes: u64,
    pub compression_ratio: f64,
    /// Bits 1–2 of general_purpose_bit_flag: 0=Normal, 1=Max, 2=Fast, 3=SuperFast
    pub deflate_level_bits: u16,
    pub primary_entry_name: Option<String>,
}

fn is_zip_junk_entry(name: &str) -> bool {
    let lower = name.replace('\\', "/").to_ascii_lowercase();
    let fname = lower.rsplit('/').next().unwrap_or(&lower);
    lower.contains("__macosx/")
        || lower.starts_with("__macosx/")
        || fname == ".ds_store"
        || fname == "thumbs.db"
        || fname == "desktop.ini"
        || fname.starts_with("._")
}

/// Reads the 2-byte `general_purpose_bit_flag` from a ZIP Local File Header at `header_start + 6`.
fn read_lfh_bit_flag(raw: &mut File, header_start: u64) -> Option<u16> {
    raw.seek(SeekFrom::Start(header_start)).ok()?;
    let mut hdr = [0u8; 8];
    raw.read_exact(&mut hdr).ok()?;
    if &hdr[0..4] != b"PK\x03\x04" {
        return None;
    }
    Some(u16::from_le_bytes([hdr[6], hdr[7]]))
}

/// Inspect a `.zip` file's Central Directory + Local File Header bit flags without decompressing any payload.
pub fn inspect_zip_fast(path: &Path) -> Result<ZipInspection> {
    let file = File::open(path)?;
    let mut raw = File::open(path)?;
    let mut archive = zip::ZipArchive::new(file)?;

    let mut entry_count = 0usize;
    let mut total_uncompressed = 0u64;
    let mut total_compressed = 0u64;
    let mut has_non_deflate = false;
    let mut has_stored_significant = false;
    let mut any_non_max_deflate = false;
    let mut primary_name: Option<String> = None;
    let mut primary_size = 0u64;
    let mut primary_deflate_bits = 0u16;

    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if is_zip_junk_entry(&name) {
            continue;
        }
        entry_count += 1;
        let sz = entry.size();
        let csz = entry.compressed_size();
        total_uncompressed = total_uncompressed.saturating_add(sz);
        total_compressed = total_compressed.saturating_add(csz);

        let flags = read_lfh_bit_flag(&mut raw, entry.header_start()).unwrap_or(0);
        let deflate_bits = (flags >> 1) & 0b11;

        if sz >= primary_size {
            primary_size = sz;
            primary_name = Some(name);
            primary_deflate_bits = deflate_bits;
        }

        match entry.compression() {
            CompressionMethod::Stored => {
                if sz > 4096 {
                    has_stored_significant = true;
                }
            }
            CompressionMethod::Deflated => {
                // In ZIP APPNOTE.TXT for Deflate: bits 1-2 == 0b01 means Maximum (-exx/-ex)
                if sz > 4096 && deflate_bits != 0b01 {
                    any_non_max_deflate = true;
                }
            }
            _ => {
                has_non_deflate = true;
            }
        }
    }

    if entry_count == 0 {
        return Ok(ZipInspection {
            kind: ZipInspectionKind::Empty,
            entry_count: 0,
            total_uncompressed_bytes: 0,
            total_compressed_bytes: 0,
            compression_ratio: 1.0,
            deflate_level_bits: 0,
            primary_entry_name: None,
        });
    }

    let compression_ratio = if total_uncompressed > 0 {
        total_compressed as f64 / total_uncompressed as f64
    } else {
        1.0
    };

    let kind = if has_non_deflate {
        ZipInspectionKind::NonDeflate
    } else if has_stored_significant {
        ZipInspectionKind::Stored
    } else if any_non_max_deflate
        || (total_uncompressed > 65_536 && compression_ratio > 0.99 && primary_deflate_bits != 0b01)
    {
        ZipInspectionKind::DeflateSuboptimal
    } else {
        ZipInspectionKind::DeflateMax
    };

    Ok(ZipInspection {
        kind,
        entry_count,
        total_uncompressed_bytes: total_uncompressed,
        total_compressed_bytes: total_compressed,
        compression_ratio,
        deflate_level_bits: primary_deflate_bits,
        primary_entry_name: primary_name,
    })
}

// ============================================================================
// 3. Multi-File Optical Parser (.cue / .gdi / .ccd) & Atomic .m3u Rewriter
// ============================================================================

fn resolve_companion_in_dir(dir: &Path, referenced_name: &str) -> Option<PathBuf> {
    let cleaned = referenced_name
        .trim()
        .trim_matches('"')
        .replace('\\', "/");
    if cleaned.is_empty() || cleaned.contains("..") {
        return None;
    }
    let fname = Path::new(&cleaned).file_name()?.to_str()?;
    let exact = dir.join(fname);
    if exact.is_file() {
        return Some(exact);
    }
    // Case-insensitive fallback for Windows-authored .cue/.gdi sheets on Linux
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if name.eq_ignore_ascii_case(fname) && entry.path().is_file() {
                    return Some(entry.path());
                }
            }
        }
    }
    None
}

fn parse_cue_companions(cue_path: &Path) -> Vec<PathBuf> {
    let Some(dir) = cue_path.parent() else {
        return Vec::new();
    };
    let Ok(bytes) = fs::read(cue_path) else {
        return Vec::new();
    };
    let content = String::from_utf8_lossy(&bytes);
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for line in content.lines() {
        let trimmed = line.trim();
        let upper = trimmed.to_ascii_uppercase();
        if !upper.starts_with("FILE ") && !upper.starts_with("FILE\t") {
            continue;
        }
        let rest = trimmed[4..].trim_start();
        let filename = if let Some(stripped) = rest.strip_prefix('"') {
            match stripped.find('"') {
                Some(end) => &stripped[..end],
                None => continue,
            }
        } else {
            match rest.split_whitespace().next() {
                Some(tok) => tok,
                None => continue,
            }
        };
        if let Some(p) = resolve_companion_in_dir(dir, filename) {
            if p != cue_path && seen.insert(p.clone()) {
                out.push(p);
            }
        }
    }
    out
}

fn parse_gdi_companions(gdi_path: &Path) -> Vec<PathBuf> {
    let Some(dir) = gdi_path.parent() else {
        return Vec::new();
    };
    let Ok(bytes) = fs::read(gdi_path) else {
        return Vec::new();
    };
    let content = String::from_utf8_lossy(&bytes);
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for (idx, line) in content.lines().enumerate() {
        if idx == 0 {
            continue; // track count header
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Format: <track> <lba> <type> <sector_size> <filename_or_"quoted filename"> <offset>
        let filename = if let Some(first_q) = trimmed.find('"') {
            let after = &trimmed[first_q + 1..];
            after.find('"').map(|end| &after[..end])
        } else {
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            parts.get(4).copied()
        };
        if let Some(fname) = filename {
            if let Some(p) = resolve_companion_in_dir(dir, fname) {
                if p != gdi_path && seen.insert(p.clone()) {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn parse_ccd_companions(ccd_path: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (ccd_path.parent(), ccd_path.file_stem().and_then(|s| s.to_str()))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for ext in ["img", "sub"] {
        if let Some(p) = resolve_companion_in_dir(dir, &format!("{}.{}", stem, ext)) {
            if p != ccd_path {
                out.push(p);
            }
        }
    }
    out
}

/// Returns all existing companion track files (`.bin`, `.img`, `.sub`, `.raw`, `.wav`, etc.)
/// referenced by a multi-file optical descriptor (`.cue`, `.gdi`, `.ccd`).
pub fn parse_optical_companions(master_path: &Path) -> Vec<PathBuf> {
    let ext = master_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "cue" => parse_cue_companions(master_path),
        "gdi" => parse_gdi_companions(master_path),
        "ccd" => parse_ccd_companions(master_path),
        _ => Vec::new(),
    }
}

fn resolve_m3u_entry_dir(scan_dir: &Path, rel_dir: &str) -> PathBuf {
    let mut resolved = scan_dir.to_path_buf();
    for part in rel_dir.split(&['/', '\\'][..]) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            resolved.pop();
        } else {
            resolved.push(part);
        }
    }
    resolved
}

/// Atomically updates all `.m3u` playlists in `dir` (and its parent if nested inside a disc folder)
/// that reference `old_filename` inside `dir`, replacing it with `new_filename`.
pub fn update_m3u_playlists(dir: &Path, old_filename: &str, new_filename: &str) -> Result<usize> {
    if old_filename == new_filename {
        return Ok(0);
    }
    let mut dirs_to_scan = vec![dir.to_path_buf()];
    if let Some(parent) = dir.parent() {
        if parent.is_dir() {
            dirs_to_scan.push(parent.to_path_buf());
        }
    }

    let mut updated_count = 0usize;
    for scan_dir in dirs_to_scan {
        let Ok(entries) = fs::read_dir(&scan_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_m3u = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("m3u"))
                .unwrap_or(false);
            if !is_m3u {
                continue;
            }
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let line_ending = if content.contains("\r\n") { "\r\n" } else { "\n" };
            let trailing_newline = content.ends_with('\n');
            let mut changed = false;
            let mut new_lines = Vec::new();

            for line in content.lines() {
                let trimmed = line.trim();
                if let Some(sep_pos) = trimmed.rfind(&['/', '\\'][..]) {
                    let base = &trimmed[sep_pos + 1..];
                    let rel_dir = &trimmed[..sep_pos];
                    if base == old_filename && resolve_m3u_entry_dir(&scan_dir, rel_dir) == dir {
                        let prefix = &trimmed[..=sep_pos];
                        new_lines.push(format!("{}{}", prefix, new_filename));
                        changed = true;
                    } else {
                        new_lines.push(line.to_string());
                    }
                } else if trimmed == old_filename && scan_dir == dir {
                    new_lines.push(new_filename.to_string());
                    changed = true;
                } else {
                    new_lines.push(line.to_string());
                }
            }

            if changed {
                let mut out = new_lines.join(line_ending);
                if trailing_newline {
                    out.push_str(line_ending);
                }
                let tmp_path = PathBuf::from(format!("{}.romvault_tmp", path.display()));
                fs::write(&tmp_path, out.as_bytes())?;
                fs::rename(&tmp_path, &path)?;
                updated_count += 1;
            }
        }
    }

    Ok(updated_count)
}

// ============================================================================
// 4. Candidate Analysis & REST Endpoints (/api/storage/candidates & /analyze)
// ============================================================================

#[derive(Debug, Clone)]
pub struct AnalysisOptions {
    pub system_filter: Option<String>,
    pub include_deflate_recompress: bool,
    pub include_arcade_recompress: bool,
    pub include_vita_vpk: bool,
    pub force_recheck: bool,
}

impl Default for AnalysisOptions {
    fn default() -> Self {
        Self {
            system_filter: None,
            include_deflate_recompress: true,
            include_arcade_recompress: false,
            include_vita_vpk: false,
            force_recheck: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionCandidate {
    pub item_key: String,
    /// "game" | "extra"
    pub target_kind: String,
    pub id: i64,
    pub game_id: i64,
    /// None for base game; Some("update" | "dlc") for extra
    pub extra_kind: Option<String>,
    pub system_id: String,
    pub system_name: String,
    pub accent_color: String,
    pub title: String,
    pub filename: String,
    pub file_path: String,
    pub source_size: i64,
    pub companion_files: Vec<String>,
    pub current_format: String,
    pub target_format: String,
    pub strategy: CompressionStrategy,
    pub profile_id: String,
    /// "optimizable" | "optimal" | "skipped_no_gain" | "skipped" | "tool_missing"
    pub status: String,
    pub reason: Option<String>,
    pub reason_label: String,
    pub estimated_savings_bytes: i64,
    pub estimated_savings_pct: f64,
    pub temp_space_required_bytes: i64,
    pub playable_directly: bool,
    pub tool_available: bool,
    pub tool_name: String,
    pub already_saved_bytes: i64,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct CandidatesQuery {
    pub system: Option<String>,
    /// "all" | "optimizable" | "optimal" | "skipped" | "tool_missing"
    pub status: Option<String>,
    /// "all" | "base" | "extra"
    pub kind: Option<String>,
    pub reason: Option<String>,
    pub include_deflate_recompress: Option<bool>,
    pub include_arcade_recompress: Option<bool>,
    pub include_vita_vpk: Option<bool>,
    pub search: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CandidatesResponse {
    pub candidates: Vec<CompressionCandidate>,
    pub total_count: usize,
    pub optimizable_count: usize,
    pub total_source_bytes: i64,
    pub estimated_savings_bytes: i64,
    pub tools: CompressionToolsStatus,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct AnalyzeRequest {
    pub system_id: Option<String>,
    #[serde(default)]
    pub force_recheck: bool,
    #[serde(default = "default_true")]
    pub include_deflate_recompress: bool,
    #[serde(default)]
    pub include_arcade_recompress: bool,
    #[serde(default)]
    pub include_vita_vpk: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnalyzeResponse {
    pub analyzed_count: usize,
    pub optimizable_count: usize,
    pub optimal_count: usize,
    pub skipped_count: usize,
    pub tool_missing_count: usize,
    pub estimated_savings_bytes: i64,
    pub tools: CompressionToolsStatus,
}

fn default_true() -> bool {
    true
}

fn default_min_savings_pct() -> f64 {
    1.0
}

fn default_min_savings_bytes() -> i64 {
    65_536
}

struct RawLibraryRow {
    target_kind: &'static str, // "game" | "extra"
    id: i64,
    game_id: i64,
    extra_kind: Option<String>,
    system_id: String,
    title: String,
    filename: String,
    file_path: String,
    file_size: i64,
    inner_size: Option<i64>,
    compression_status: Option<String>,
    compression_profile: Option<String>,
    compression_checked_size: Option<i64>,
    compression_saved_bytes: i64,
}

fn load_library_rows(conn: &Connection, system_filter: Option<&str>) -> Vec<RawLibraryRow> {
    let mut rows = Vec::new();

    let game_sql = if system_filter.is_some() {
        "SELECT id, system_id, title, filename, file_path, file_size, inner_size,
                compression_status, compression_profile, compression_checked_size, compression_saved_bytes
         FROM games
         WHERE file_path NOT LIKE 'pending://%' AND system_id = ?1"
    } else {
        "SELECT id, system_id, title, filename, file_path, file_size, inner_size,
                compression_status, compression_profile, compression_checked_size, compression_saved_bytes
         FROM games
         WHERE file_path NOT LIKE 'pending://%'"
    };

    if let Ok(mut stmt) = conn.prepare(game_sql) {
        let map_row = |r: &rusqlite::Row| -> rusqlite::Result<RawLibraryRow> {
            let id: i64 = r.get(0)?;
            Ok(RawLibraryRow {
                target_kind: "game",
                id,
                game_id: id,
                extra_kind: None,
                system_id: r.get(1)?,
                title: r.get(2)?,
                filename: r.get(3)?,
                file_path: r.get(4)?,
                file_size: r.get(5)?,
                inner_size: r.get(6)?,
                compression_status: r.get(7)?,
                compression_profile: r.get(8)?,
                compression_checked_size: r.get(9)?,
                compression_saved_bytes: r.get::<_, i64>(10).unwrap_or(0),
            })
        };

        let iter = if let Some(sys) = system_filter {
            stmt.query_map(params![sys], map_row)
        } else {
            stmt.query_map([], map_row)
        };
        if let Ok(it) = iter {
            for r in it.flatten() {
                rows.push(r);
            }
        }
    }

    let extra_sql = if system_filter.is_some() {
        "SELECT ge.id, ge.game_id, ge.kind, g.system_id, g.title || ' — ' || ge.title,
                ge.filename, ge.file_path, ge.file_size, ge.inner_size,
                ge.compression_status, ge.compression_profile, ge.compression_checked_size, ge.compression_saved_bytes
         FROM game_extras ge
         JOIN games g ON g.id = ge.game_id
         WHERE g.system_id = ?1"
    } else {
        "SELECT ge.id, ge.game_id, ge.kind, g.system_id, g.title || ' — ' || ge.title,
                ge.filename, ge.file_path, ge.file_size, ge.inner_size,
                ge.compression_status, ge.compression_profile, ge.compression_checked_size, ge.compression_saved_bytes
         FROM game_extras ge
         JOIN games g ON g.id = ge.game_id"
    };

    if let Ok(mut stmt) = conn.prepare(extra_sql) {
        let map_row = |r: &rusqlite::Row| -> rusqlite::Result<RawLibraryRow> {
            Ok(RawLibraryRow {
                target_kind: "extra",
                id: r.get(0)?,
                game_id: r.get(1)?,
                extra_kind: Some(r.get(2)?),
                system_id: r.get(3)?,
                title: r.get(4)?,
                filename: r.get(5)?,
                file_path: r.get(6)?,
                file_size: r.get(7)?,
                inner_size: r.get(8)?,
                compression_status: r.get(9)?,
                compression_profile: r.get(10)?,
                compression_checked_size: r.get(11)?,
                compression_saved_bytes: r.get::<_, i64>(12).unwrap_or(0),
            })
        };

        let iter = if let Some(sys) = system_filter {
            stmt.query_map(params![sys], map_row)
        } else {
            stmt.query_map([], map_row)
        };
        if let Ok(it) = iter {
            for r in it.flatten() {
                rows.push(r);
            }
        }
    }

    rows
}

fn evaluate_single_row(
    row: &RawLibraryRow,
    companions: &[PathBuf],
    tools: &CompressionToolsStatus,
    opts: &AnalysisOptions,
) -> CompressionCandidate {
    let sys_def = find_system(&row.system_id);
    let system_name = sys_def
        .map(|s| s.short_name.to_string())
        .unwrap_or_else(|| row.system_id.clone());
    let accent_color = sys_def
        .map(|s| s.accent_color.to_string())
        .unwrap_or_else(|| "#64748b".to_string());

    let policy = compression_policy_for_system(&row.system_id).unwrap_or(CompressionPolicy {
        system_id: "unknown",
        strategy: CompressionStrategy::Skip,
        target_ext: "",
        playable_directly: true,
        is_arcade_set: false,
        estimated_ratio: 0.0,
        optimal_extensions: &[],
        skip_extensions: &[],
        profile_id: "skip",
    });

    let path = Path::new(&row.file_path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    // Total source size includes companion tracks (.bin/.img/.sub) if multi-file optical
    let companion_bytes: i64 = companions
        .iter()
        .map(|p| fs::metadata(p).map(|m| m.len() as i64).unwrap_or(0))
        .sum();
    let companion_files: Vec<String> = companions
        .iter()
        .filter_map(|p| p.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()))
        .collect();
    let source_size = row.file_size.saturating_add(companion_bytes);

    let (mut tool_available, mut tool_name, mut target_format, mut playable_directly) =
        tool_info_for_policy(&policy, tools);
    let mut profile_id = policy.profile_id.to_string();

    // Refine Switch target format & profile when nsz + prod.keys is ready
    if policy.strategy == CompressionStrategy::SwitchNszOr7z {
        if tools.nsz.ready {
            profile_id = "nsz-19-v1".to_string();
            target_format = match ext.as_str() {
                "xci" => ".xcz".to_string(),
                "nsp" => ".nsz".to_string(),
                _ => ".nsz".to_string(),
            };
            playable_directly = true;
            tool_available = true;
            tool_name = "nsz".to_string();
        } else {
            profile_id = "7z-lzma2-ultra-v1".to_string();
            target_format = ".7z".to_string();
            playable_directly = false;
            tool_available = tools.sevenzip.available;
            tool_name = sevenzip_bin().to_string();
        }
    }

    let mut current_format = if !companion_files.is_empty() {
        format!(".{} (+{} pistes)", ext, companion_files.len())
    } else if ext.is_empty() {
        "Inconnu".to_string()
    } else {
        format!(".{}", ext)
    };

    let item_key = format!("{}:{}", row.target_kind, row.id);

    // Anti-loop check from SQLite (unless force_recheck is true)
    let same_checked_size = row.compression_checked_size == Some(source_size)
        || row.compression_checked_size == Some(row.file_size);
    if !opts.force_recheck && same_checked_size {
        if row.compression_status.as_deref() == Some("skipped_no_gain") {
            return CompressionCandidate {
                item_key,
                target_kind: row.target_kind.to_string(),
                id: row.id,
                game_id: row.game_id,
                extra_kind: row.extra_kind.clone(),
                system_id: row.system_id.clone(),
                system_name,
                accent_color,
                title: row.title.clone(),
                filename: row.filename.clone(),
                file_path: row.file_path.clone(),
                source_size,
                companion_files,
                current_format,
                target_format,
                strategy: policy.strategy,
                profile_id,
                status: "skipped_no_gain".to_string(),
                reason: Some("skipped_no_gain".to_string()),
                reason_label: "Déjà testé — gain insuffisant (conservé tel quel)".to_string(),
                estimated_savings_bytes: 0,
                estimated_savings_pct: 0.0,
                temp_space_required_bytes: 0,
                playable_directly,
                tool_available,
                tool_name,
                already_saved_bytes: row.compression_saved_bytes,
            };
        }
        if row.compression_status.as_deref() == Some("optimal")
            && row.compression_profile.as_deref() == Some(profile_id.as_str())
        {
            return CompressionCandidate {
                item_key,
                target_kind: row.target_kind.to_string(),
                id: row.id,
                game_id: row.game_id,
                extra_kind: row.extra_kind.clone(),
                system_id: row.system_id.clone(),
                system_name,
                accent_color,
                title: row.title.clone(),
                filename: row.filename.clone(),
                file_path: row.file_path.clone(),
                source_size,
                companion_files,
                current_format,
                target_format,
                strategy: policy.strategy,
                profile_id,
                status: "optimal".to_string(),
                reason: Some("already_optimal".to_string()),
                reason_label: "Déjà optimisé au profil maximal".to_string(),
                estimated_savings_bytes: 0,
                estimated_savings_pct: 0.0,
                temp_space_required_bytes: 0,
                playable_directly,
                tool_available,
                tool_name,
                already_saved_bytes: row.compression_saved_bytes,
            };
        }
    }

    // Strategy-based evaluation
    let mut status: String;
    let mut reason: Option<String>;
    let mut reason_label: String;
    let mut est_ratio = 0.0f64;
    let mut needs_extract = false;

    match policy.strategy {
        CompressionStrategy::Skip => {
            status = "skipped".to_string();
            reason = Some("system_skip".to_string());
            reason_label = "Système exclu de la compression (format natif léger)".to_string();
        }
        CompressionStrategy::ZipUltra => {
            if policy.skip_extensions.contains(&ext.as_str()) {
                status = "skipped".to_string();
                reason = Some("extension_skip".to_string());
                reason_label = format!("Extension .{} préservée telle quelle", ext);
            } else if policy.optimal_extensions.contains(&ext.as_str()) {
                status = "optimal".to_string();
                reason = Some("already_optimal".to_string());
                reason_label = format!("Archive .{} déjà optimale", ext);
            } else if ext == "zip" {
                match inspect_zip_fast(path) {
                    Ok(z) => match z.kind {
                        ZipInspectionKind::Stored => {
                            current_format = ".zip (Store)".to_string();
                            status = "optimizable".to_string();
                            reason = Some("zip_stored".to_string());
                            reason_label =
                                "ZIP non compressé (méthode Store) → recompression Deflate Ultra"
                                    .to_string();
                            est_ratio = policy.estimated_ratio;
                            needs_extract = true;
                        }
                        ZipInspectionKind::NonDeflate => {
                            current_format = ".zip (non-Deflate)".to_string();
                            status = "optimizable".to_string();
                            reason = Some("zip_non_deflate".to_string());
                            reason_label =
                                "ZIP utilisant une méthode non-Deflate → standardisation Deflate Ultra"
                                    .to_string();
                            est_ratio = 0.08;
                            needs_extract = true;
                        }
                        ZipInspectionKind::DeflateMax => {
                            current_format = ".zip (Deflate Max)".to_string();
                            status = "optimal".to_string();
                            reason = Some("already_optimal".to_string());
                            reason_label = "ZIP déjà compressé en Deflate maximal".to_string();
                        }
                        ZipInspectionKind::DeflateSuboptimal => {
                            current_format = ".zip (Deflate)".to_string();
                            if policy.is_arcade_set {
                                if opts.include_arcade_recompress {
                                    status = "optimizable".to_string();
                                    reason = Some("zip_suboptimal_deflate".to_string());
                                    reason_label =
                                        "Set Arcade — recompression Deflate Ultra (option activée)"
                                            .to_string();
                                    est_ratio = 0.04;
                                    needs_extract = true;
                                } else {
                                    status = "skipped".to_string();
                                    reason = Some("arcade_protected".to_string());
                                    reason_label =
                                        "Set Arcade protégé par défaut (activer l'option Arcade pour recompresser)"
                                            .to_string();
                                }
                            } else if opts.include_deflate_recompress {
                                status = "optimizable".to_string();
                                reason = Some("zip_suboptimal_deflate".to_string());
                                reason_label =
                                    "ZIP Deflate non maximal → recompression Deflate Ultra"
                                        .to_string();
                                est_ratio = 0.06;
                                needs_extract = true;
                            } else {
                                status = "optimal".to_string();
                                reason = Some("already_optimal".to_string());
                                reason_label = "ZIP Deflate déjà compressé".to_string();
                            }
                        }
                        ZipInspectionKind::Empty => {
                            status = "skipped".to_string();
                            reason = Some("extension_skip".to_string());
                            reason_label = "Archive ZIP vide ou illisible".to_string();
                        }
                    },
                    Err(_) => {
                        status = "skipped".to_string();
                        reason = Some("extension_skip".to_string());
                        reason_label = "Impossible d'inspecter l'en-tête ZIP".to_string();
                    }
                }
            } else {
                // Raw uncompressed ROM (.sfc, .nes, .gba, .md, ...)
                status = "optimizable".to_string();
                reason = Some("uncompressed_rom".to_string());
                reason_label = format!("ROM brute .{} → compression .zip Deflate Ultra", ext);
                est_ratio = policy.estimated_ratio;
            }
        }
        CompressionStrategy::ChdCd | CompressionStrategy::ChdDvd => {
            if policy.optimal_extensions.contains(&ext.as_str()) {
                status = "optimal".to_string();
                reason = Some("already_optimal".to_string());
                reason_label = format!("Format .{} déjà optimal", ext);
            } else if policy.skip_extensions.contains(&ext.as_str()) {
                status = "skipped".to_string();
                reason = Some("extension_skip".to_string());
                reason_label = format!("Playlist/fichier .{} conservé", ext);
            } else if ext == "zip" {
                status = "optimizable".to_string();
                reason = Some("zip_wrong_format".to_string());
                reason_label = "Archive .zip non jouable sur console optique → extraction et conversion .chd".to_string();
                est_ratio = 0.15;
                needs_extract = true;
            } else if ext == "7z" {
                status = "optimizable".to_string();
                reason = Some("archive_wrong_format".to_string());
                reason_label = "Archive .7z non jouable sur console optique → extraction et conversion .chd".to_string();
                est_ratio = 0.05;
                needs_extract = true;
            } else {
                status = "optimizable".to_string();
                reason = Some("optical_to_chd".to_string());
                reason_label = format!("Image optique .{} → conversion sans perte .chd", ext);
                est_ratio = policy.estimated_ratio;
            }
        }
        CompressionStrategy::Rvz => {
            if policy.optimal_extensions.contains(&ext.as_str()) {
                status = "optimal".to_string();
                reason = Some("already_optimal".to_string());
                reason_label = "Format Dolphin .rvz déjà optimal".to_string();
            } else if policy.skip_extensions.contains(&ext.as_str()) {
                status = "skipped".to_string();
                reason = Some("extension_skip".to_string());
                reason_label = format!("Fichier .{} conservé tel quel", ext);
            } else if ext == "zip" {
                status = "optimizable".to_string();
                reason = Some("zip_wrong_format".to_string());
                reason_label =
                    "Archive .zip non jouable dans Dolphin → extraction et conversion .rvz"
                        .to_string();
                est_ratio = 0.15;
                needs_extract = true;
            } else if ext == "7z" {
                status = "optimizable".to_string();
                reason = Some("archive_wrong_format".to_string());
                reason_label =
                    "Archive .7z non jouable dans Dolphin → extraction et conversion .rvz"
                        .to_string();
                est_ratio = 0.05;
                needs_extract = true;
            } else {
                status = "optimizable".to_string();
                reason = Some("gc_wii_to_rvz".to_string());
                reason_label = format!("Image GC/Wii .{} → conversion sans perte .rvz (Zstd)", ext);
                est_ratio = policy.estimated_ratio;
            }
        }
        CompressionStrategy::SevenZipMax => {
            if policy.optimal_extensions.contains(&ext.as_str()) {
                status = "optimal".to_string();
                reason = Some("already_optimal".to_string());
                reason_label = format!("Format .{} déjà optimal", ext);
            } else if row.system_id == "psvita" && ext == "vpk" {
                if opts.include_vita_vpk {
                    status = "optimizable".to_string();
                    reason = Some("vita_vpk_opt_in".to_string());
                    reason_label =
                        "PS Vita .vpk → archivage .7z LZMA2 max (option activée)".to_string();
                    est_ratio = 0.18;
                } else {
                    status = "skipped".to_string();
                    reason = Some("vita_vpk_default_skip".to_string());
                    reason_label =
                        "PS Vita .vpk laissé intact par défaut (installable directement sur Vita3K)"
                            .to_string();
                }
            } else if policy.skip_extensions.contains(&ext.as_str()) {
                status = "skipped".to_string();
                reason = Some("extension_skip".to_string());
                reason_label = format!("Fichier .{} conservé tel quel", ext);
            } else if ext == "zip" {
                status = "optimizable".to_string();
                reason = Some("zip_wrong_format".to_string());
                reason_label =
                    "Archive .zip sur console moderne → conversion .7z LZMA2 maximal".to_string();
                est_ratio = 0.22;
                needs_extract = true;
            } else {
                status = "optimizable".to_string();
                reason = Some("modern_to_7z".to_string());
                reason_label = format!(
                    "Fichier .{} → archivage .7z LZMA2 maximal (extraction requise pour jouer)",
                    ext
                );
                est_ratio = policy.estimated_ratio;
            }
        }
        CompressionStrategy::SwitchNszOr7z => {
            if policy.optimal_extensions.contains(&ext.as_str()) {
                status = "optimal".to_string();
                reason = Some("already_optimal".to_string());
                reason_label = format!("Format Switch .{} déjà optimal", ext);
            } else if policy.skip_extensions.contains(&ext.as_str()) {
                status = "skipped".to_string();
                reason = Some("extension_skip".to_string());
                reason_label = format!("Homebrew/fichier .{} conservé", ext);
            } else if tools.nsz.ready && matches!(ext.as_str(), "nsp" | "xci") {
                status = "optimizable".to_string();
                reason = Some("switch_to_nsz".to_string());
                reason_label = format!(
                    "Switch .{} → compression native {} (nsz + prod.keys)",
                    ext, target_format
                );
                est_ratio = 0.35;
            } else if ext == "zip" {
                status = "optimizable".to_string();
                reason = Some("zip_wrong_format".to_string());
                reason_label = if tools.nsz.ready {
                    "Archive .zip Switch → extraction et conversion native .nsz/.xcz".to_string()
                } else {
                    "Archive .zip Switch → conversion .7z LZMA2 maximal".to_string()
                };
                est_ratio = 0.22;
                needs_extract = true;
            } else {
                status = "optimizable".to_string();
                reason = Some("modern_to_7z".to_string());
                reason_label = format!(
                    "Switch .{} → archivage .7z LZMA2 maximal (extraction requise pour jouer)",
                    ext
                );
                est_ratio = policy.estimated_ratio;
            }
        }
    }

    // Check tool availability when optimizable
    if status == "optimizable" && !tool_available {
        status = "tool_missing".to_string();
        reason = Some("tool_missing".to_string());
        reason_label = format!("Outil {} non installé sur le serveur", tool_name);
    }

    let estimated_savings_bytes = if status == "optimizable" || status == "tool_missing" {
        ((source_size as f64) * est_ratio).round() as i64
    } else {
        0
    };
    let estimated_savings_pct = if source_size > 0 && estimated_savings_bytes > 0 {
        ((estimated_savings_bytes as f64 / source_size as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };

    let temp_space_required_bytes = if status == "optimizable" {
        let base_sz = if needs_extract {
            let inner = row.inner_size.unwrap_or(source_size.saturating_mul(2)).max(source_size);
            ((inner as f64) * 2.25).ceil() as i64
        } else {
            ((source_size as f64) * 1.15).ceil() as i64
        };
        base_sz.saturating_add(DEFAULT_SAFETY_MARGIN_BYTES as i64)
    } else {
        0
    };

    CompressionCandidate {
        item_key,
        target_kind: row.target_kind.to_string(),
        id: row.id,
        game_id: row.game_id,
        extra_kind: row.extra_kind.clone(),
        system_id: row.system_id.clone(),
        system_name,
        accent_color,
        title: row.title.clone(),
        filename: row.filename.clone(),
        file_path: row.file_path.clone(),
        source_size,
        companion_files,
        current_format,
        target_format,
        strategy: policy.strategy,
        profile_id,
        status,
        reason,
        reason_label,
        estimated_savings_bytes,
        estimated_savings_pct,
        temp_space_required_bytes,
        playable_directly,
        tool_available,
        tool_name,
        already_saved_bytes: row.compression_saved_bytes,
    }
}

/// Evaluates all games and extras in the library, collapsing optical multi-file tracks under their master sheet.
pub fn analyze_library_candidates(
    conn: &Connection,
    tools: &CompressionToolsStatus,
    opts: &AnalysisOptions,
) -> Vec<CompressionCandidate> {
    let rows = load_library_rows(conn, opts.system_filter.as_deref());

    // Build multi-file optical companion map (.cue/.gdi/.ccd -> companion tracks)
    let mut companion_map: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    let mut all_companions: HashSet<PathBuf> = HashSet::new();

    for row in &rows {
        let p = Path::new(&row.file_path);
        let comps = parse_optical_companions(p);
        if !comps.is_empty() {
            for c in &comps {
                all_companions.insert(c.clone());
            }
            companion_map.insert(p.to_path_buf(), comps);
        }
    }

    let mut candidates = Vec::with_capacity(rows.len());
    for row in &rows {
        let p = Path::new(&row.file_path);
        // Never propose companion .bin/.img/.sub tracks individually
        if all_companions.contains(p) {
            continue;
        }
        let comps = companion_map
            .get(p)
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        candidates.push(evaluate_single_row(row, comps, tools, opts));
    }

    candidates
}

pub async fn get_candidates(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Query(q): Query<CandidatesQuery>,
) -> impl IntoResponse {
    let pool = state.db.clone();
    let data_dir = state.config.data_dir.clone();

    let res = tokio::task::spawn_blocking(move || -> Result<CandidatesResponse> {
        let tools = detect_available_tools(&data_dir, false);
        let conn = pool.get()?;
        let system_filter = q
            .system
            .clone()
            .filter(|s| !s.is_empty() && s != "all");
        let opts = AnalysisOptions {
            system_filter,
            include_deflate_recompress: q.include_deflate_recompress.unwrap_or(true),
            include_arcade_recompress: q.include_arcade_recompress.unwrap_or(false),
            include_vita_vpk: q.include_vita_vpk.unwrap_or(false),
            force_recheck: false,
        };

        let mut all = analyze_library_candidates(&conn, &tools, &opts);

        // Apply kind filter
        if let Some(ref kind) = q.kind {
            match kind.as_str() {
                "base" | "game" => all.retain(|c| c.target_kind == "game"),
                "extra" => all.retain(|c| c.target_kind == "extra"),
                _ => {}
            }
        }

        // Apply status filter
        if let Some(ref st) = q.status {
            match st.as_str() {
                "optimizable" => all.retain(|c| c.status == "optimizable"),
                "optimal" => all.retain(|c| c.status == "optimal"),
                "skipped" => {
                    all.retain(|c| c.status == "skipped" || c.status == "skipped_no_gain")
                }
                "tool_missing" => all.retain(|c| c.status == "tool_missing"),
                _ => {}
            }
        }

        // Apply reason filter
        if let Some(ref r) = q.reason {
            if !r.is_empty() && r != "all" {
                all.retain(|c| c.reason.as_deref() == Some(r.as_str()));
            }
        }

        // Apply search filter
        if let Some(ref s) = q.search {
            let needle = s.trim().to_ascii_lowercase();
            if !needle.is_empty() {
                all.retain(|c| {
                    c.title.to_ascii_lowercase().contains(&needle)
                        || c.filename.to_ascii_lowercase().contains(&needle)
                        || c.system_id.to_ascii_lowercase().contains(&needle)
                        || c.system_name.to_ascii_lowercase().contains(&needle)
                });
            }
        }

        // Sort: optimizable first, then by estimated savings DESC, then source_size DESC
        all.sort_by(|a, b| {
            let rank = |s: &str| match s {
                "optimizable" => 0,
                "tool_missing" => 1,
                "skipped_no_gain" => 2,
                "skipped" => 3,
                _ => 4,
            };
            rank(&a.status)
                .cmp(&rank(&b.status))
                .then_with(|| b.estimated_savings_bytes.cmp(&a.estimated_savings_bytes))
                .then_with(|| b.source_size.cmp(&a.source_size))
        });

        let total_count = all.len();
        let optimizable_count = all.iter().filter(|c| c.status == "optimizable").count();
        let total_source_bytes: i64 = all.iter().map(|c| c.source_size).sum();
        let estimated_savings_bytes: i64 = all
            .iter()
            .filter(|c| c.status == "optimizable")
            .map(|c| c.estimated_savings_bytes)
            .sum();

        Ok(CandidatesResponse {
            candidates: all,
            total_count,
            optimizable_count,
            total_source_bytes,
            estimated_savings_bytes,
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

pub async fn analyze_storage(
    admin: AdminUser,
    State(state): State<Arc<AppState>>,
    req: Option<Json<AnalyzeRequest>>,
) -> impl IntoResponse {
    let body = req.map(|j| j.0).unwrap_or_default();
    let pool = state.db.clone();
    let data_dir = state.config.data_dir.clone();

    let res = tokio::task::spawn_blocking(move || -> Result<AnalyzeResponse> {
        let tools = detect_available_tools(&data_dir, true);
        let mut conn = pool.get()?;
        let system_filter = body
            .system_id
            .clone()
            .filter(|s| !s.is_empty() && s != "all");
        let opts = AnalysisOptions {
            system_filter: system_filter.clone(),
            include_deflate_recompress: body.include_deflate_recompress,
            include_arcade_recompress: body.include_arcade_recompress,
            include_vita_vpk: body.include_vita_vpk,
            force_recheck: body.force_recheck,
        };

        let candidates = analyze_library_candidates(&conn, &tools, &opts);
        let now = Utc::now().to_rfc3339();

        let tx = conn.transaction()?;
        for c in &candidates {
            // Do not overwrite an existing `skipped_no_gain` unless force_recheck was requested
            if !body.force_recheck && c.status == "skipped_no_gain" {
                continue;
            }
            let db_status = match c.status.as_str() {
                "optimizable" => "optimizable",
                "optimal" => "optimal",
                "skipped_no_gain" => "skipped_no_gain",
                _ => "unsupported",
            };
            if c.target_kind == "game" {
                let _ = tx.execute(
                    "UPDATE games
                     SET compression_status = ?1,
                         compression_checked_size = ?2,
                         compression_checked_at = ?3
                     WHERE id = ?4",
                    params![db_status, c.source_size, now, c.id],
                );
            } else {
                let _ = tx.execute(
                    "UPDATE game_extras
                     SET compression_status = ?1,
                         compression_checked_size = ?2,
                         compression_checked_at = ?3
                     WHERE id = ?4",
                    params![db_status, c.source_size, now, c.id],
                );
            }
        }
        tx.commit()?;
        invalidate_storage_cache();

        let analyzed_count = candidates.len();
        let optimizable_count = candidates.iter().filter(|c| c.status == "optimizable").count();
        let optimal_count = candidates.iter().filter(|c| c.status == "optimal").count();
        let skipped_count = candidates
            .iter()
            .filter(|c| c.status == "skipped" || c.status == "skipped_no_gain")
            .count();
        let tool_missing_count = candidates.iter().filter(|c| c.status == "tool_missing").count();
        let estimated_savings_bytes: i64 = candidates
            .iter()
            .filter(|c| c.status == "optimizable")
            .map(|c| c.estimated_savings_bytes)
            .sum();

        Ok(AnalyzeResponse {
            analyzed_count,
            optimizable_count,
            optimal_count,
            skipped_count,
            tool_missing_count,
            estimated_savings_bytes,
            tools,
        })
    })
    .await;

    match res {
        Ok(Ok(payload)) => {
            log_event(
                &state.db,
                Some(admin.0.id),
                &admin.0.username,
                "storage_analyze",
                "storage",
                Some("library"),
                None,
                Some("Analyse du stockage"),
                Some(&format!(
                    "analysés={}, optimisables={}, gain_estimé={} o",
                    payload.analyzed_count, payload.optimizable_count, payload.estimated_savings_bytes
                )),
            );
            Json(payload).into_response()
        }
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

// ============================================================================
// 5. Atomic 7-Step Compression Engine & Batch Manager
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct CompressionCurrentItem {
    pub item_key: String,
    pub target_kind: String,
    pub id: i64,
    pub game_id: i64,
    pub title: String,
    pub system_id: String,
    pub filename: String,
    pub source_size: i64,
    pub target_format: String,
    /// "checking" | "extracting" | "compressing" | "verifying" | "committing"
    pub stage: String,
    pub progress_pct: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompressionItemLog {
    pub item_key: String,
    pub target_kind: String,
    pub id: i64,
    pub game_id: i64,
    pub title: String,
    pub system_id: String,
    pub old_filename: String,
    pub new_filename: Option<String>,
    /// "ok" | "skipped_no_gain" | "error"
    pub status: String,
    pub error_category: Option<String>,
    pub source_size: i64,
    pub new_size: Option<i64>,
    pub saved_bytes: i64,
    pub message: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionRecoveryInfo {
    pub has_interrupted_batch: bool,
    pub run_id: String,
    pub interrupted_count: usize,
    pub restored_backups: usize,
    pub freed_temp_bytes: u64,
    pub interrupted_at: String,
    pub items_preview: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompressionBatchState {
    pub run_id: Option<String>,
    /// "idle" | "running" | "paused" | "completed" | "cancelled"
    pub status: String,
    pub system_filter: Option<String>,
    pub cpu_profile: String,
    pub max_threads: usize,
    pub total: usize,
    pub processed: usize,
    pub succeeded: usize,
    pub skipped: usize,
    pub failed: usize,
    pub total_source_bytes: i64,
    pub processed_source_bytes: i64,
    pub total_saved_bytes: i64,
    pub current_item: Option<CompressionCurrentItem>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub eta_seconds: Option<u64>,
    pub recent_items: Vec<CompressionItemLog>,
    pub errors: Vec<CompressionItemLog>,
    pub recovery: Option<CompressionRecoveryInfo>,
    #[serde(skip)]
    pub cancel_token: Arc<AtomicBool>,
}

impl Default for CompressionBatchState {
    fn default() -> Self {
        let cfg = resolve_cpu_profile_from_env(None);
        Self {
            run_id: None,
            status: "idle".to_string(),
            system_filter: None,
            cpu_profile: cfg.profile,
            max_threads: cfg.max_threads,
            total: 0,
            processed: 0,
            succeeded: 0,
            skipped: 0,
            failed: 0,
            total_source_bytes: 0,
            processed_source_bytes: 0,
            total_saved_bytes: 0,
            current_item: None,
            started_at: None,
            finished_at: None,
            eta_seconds: None,
            recent_items: Vec::new(),
            errors: Vec::new(),
            recovery: current_recovery_info(),
            cancel_token: Arc::new(AtomicBool::new(false)),
        }
    }
}

fn default_cpu_profile() -> String {
    "balanced".to_string()
}

fn default_safety_margin_bytes() -> u64 {
    DEFAULT_SAFETY_MARGIN_BYTES
}

#[derive(Debug, Clone, Deserialize)]
pub struct StartCompressionRequest {
    pub system_id: Option<String>,
    pub item_keys: Option<Vec<String>>,
    pub game_ids: Option<Vec<i64>>,
    pub extra_ids: Option<Vec<i64>>,
    pub cpu_profile: Option<String>,
    #[serde(default = "default_true")]
    pub include_deflate_recompress: bool,
    #[serde(default)]
    pub include_arcade_recompress: bool,
    #[serde(default)]
    pub include_vita_vpk: bool,
    #[serde(default)]
    pub rvz_max_compression: bool,
    #[serde(default = "default_min_savings_pct")]
    pub min_savings_pct: f64,
    #[serde(default = "default_min_savings_bytes")]
    pub min_savings_bytes: i64,
    #[serde(default = "default_true")]
    pub allow_format_conversion_even_if_small_gain: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionRunOptions {
    #[serde(default)]
    pub rvz_max_compression: bool,
    #[serde(default = "default_min_savings_pct")]
    pub min_savings_pct: f64,
    #[serde(default = "default_min_savings_bytes")]
    pub min_savings_bytes: i64,
    #[serde(default = "default_true")]
    pub allow_format_conversion_even_if_small_gain: bool,
    #[serde(default = "default_safety_margin_bytes")]
    pub safety_margin_bytes: u64,
    #[serde(default = "default_cpu_profile")]
    pub cpu_profile: String,
    #[serde(default = "default_true")]
    pub include_deflate_recompress: bool,
    #[serde(default)]
    pub include_arcade_recompress: bool,
    #[serde(default)]
    pub include_vita_vpk: bool,
}

impl Default for CompressionRunOptions {
    fn default() -> Self {
        Self {
            rvz_max_compression: false,
            min_savings_pct: 1.0,
            min_savings_bytes: 65_536,
            allow_format_conversion_even_if_small_gain: true,
            safety_margin_bytes: DEFAULT_SAFETY_MARGIN_BYTES,
            cpu_profile: default_cpu_profile(),
            include_deflate_recompress: true,
            include_arcade_recompress: false,
            include_vita_vpk: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum SingleItemOutcome {
    Compressed {
        old_filename: String,
        new_filename: String,
        source_size: i64,
        new_size: i64,
        saved_bytes: i64,
        m3u_updated: usize,
    },
    SkippedNoGain {
        old_filename: String,
        source_size: i64,
        candidate_size: i64,
        reason: String,
    },
}

static COMPRESS_BATCH_STATE: OnceLock<Mutex<CompressionBatchState>> = OnceLock::new();
static COMPRESS_PAUSE_FLAG: AtomicBool = AtomicBool::new(false);
static WORKER_ACTIVE: AtomicBool = AtomicBool::new(false);
static ACTIVE_CANCEL_TOKEN: OnceLock<StdMutex<Option<Arc<AtomicBool>>>> = OnceLock::new();
static ACTIVE_CHILD_PID: AtomicU32 = AtomicU32::new(0);
static LAST_RUN_OPTIONS: OnceLock<StdMutex<CompressionRunOptions>> = OnceLock::new();
static RECOVERY_INFO: OnceLock<StdMutex<Option<CompressionRecoveryInfo>>> = OnceLock::new();

struct WorkerActiveGuard;

impl Drop for WorkerActiveGuard {
    fn drop(&mut self) {
        WORKER_ACTIVE.store(false, Ordering::SeqCst);
    }
}

fn active_cancel_token_lock() -> &'static StdMutex<Option<Arc<AtomicBool>>> {
    ACTIVE_CANCEL_TOKEN.get_or_init(|| StdMutex::new(None))
}

fn set_active_cancel_token(token: Arc<AtomicBool>) {
    if let Ok(mut g) = active_cancel_token_lock().lock() {
        *g = Some(token);
    }
}

fn cancel_active_token() {
    if let Ok(g) = active_cancel_token_lock().lock() {
        if let Some(ref tok) = *g {
            tok.store(true, Ordering::SeqCst);
        }
    }
}

fn compress_batch_state() -> &'static Mutex<CompressionBatchState> {
    COMPRESS_BATCH_STATE.get_or_init(|| Mutex::new(CompressionBatchState::default()))
}

fn recovery_info_lock() -> &'static StdMutex<Option<CompressionRecoveryInfo>> {
    RECOVERY_INFO.get_or_init(|| StdMutex::new(None))
}

pub fn current_recovery_info() -> Option<CompressionRecoveryInfo> {
    recovery_info_lock().lock().ok().and_then(|g| g.clone())
}

fn set_recovery_info(info: Option<CompressionRecoveryInfo>) {
    if let Ok(mut g) = recovery_info_lock().lock() {
        *g = info;
    }
}

fn kill_active_child() {
    let pid = ACTIVE_CHILD_PID.swap(0, Ordering::SeqCst);
    if pid > 0 {
        unsafe {
            let pgid = -(pid as libc::pid_t);
            if libc::kill(pgid, libc::SIGKILL) != 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::ESRCH) {
                    libc::kill(pid as libc::pid_t, libc::SIGKILL);
                }
            }
        }
    }
}

/// Triggered on SIGTERM/SIGINT so `docker stop` never leaves zombie tools or partial writes.
pub fn request_graceful_cancel() {
    cancel_active_token();
    COMPRESS_PAUSE_FLAG.store(false, Ordering::SeqCst);
    kill_active_child();
}

// ---------------------------------------------------------------------------
// Persistent SQLite Compression Journal Helpers
// ---------------------------------------------------------------------------

fn journal_insert_batch(
    pool: &DbPool,
    run_id: &str,
    targets: &[CompressionCandidate],
    opts: &CompressionRunOptions,
) {
    let Ok(mut conn) = pool.get() else {
        return;
    };
    let options_json = serde_json::to_string(opts).unwrap_or_else(|_| "{}".to_string());
    let now = Utc::now().to_rfc3339();
    let Ok(tx) = conn.transaction() else {
        return;
    };
    for cand in targets {
        let _ = tx.execute(
            "INSERT INTO compression_journal (
                run_id, item_key, target_kind, target_id, system_id, title,
                source_path, stage, options_json, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8, ?9, ?9)",
            params![
                run_id,
                cand.item_key,
                cand.target_kind,
                cand.id,
                cand.system_id,
                cand.title,
                cand.file_path,
                options_json,
                now
            ],
        );
    }
    let _ = tx.commit();
}

fn journal_update_stage(
    pool: &DbPool,
    run_id: &str,
    item_key: &str,
    stage: &str,
    target_path: Option<&Path>,
    backup_path: Option<&Path>,
    temp_dir: Option<&Path>,
) {
    let Ok(conn) = pool.get() else {
        return;
    };
    let now = Utc::now().to_rfc3339();
    let _ = conn.execute(
        "UPDATE compression_journal
         SET stage = ?1,
             target_path = COALESCE(?2, target_path),
             backup_path = COALESCE(?3, backup_path),
             temp_dir = COALESCE(?4, temp_dir),
             updated_at = ?5
         WHERE run_id = ?6 AND item_key = ?7",
        params![
            stage,
            target_path.map(|p| p.to_string_lossy().to_string()),
            backup_path.map(|p| p.to_string_lossy().to_string()),
            temp_dir.map(|p| p.to_string_lossy().to_string()),
            now,
            run_id,
            item_key
        ],
    );
}

fn journal_finish_item(
    pool: &DbPool,
    run_id: &str,
    item_key: &str,
    stage: &str,
    error_category: Option<&str>,
    error_message: Option<&str>,
) {
    let Ok(conn) = pool.get() else {
        return;
    };
    let now = Utc::now().to_rfc3339();
    let _ = conn.execute(
        "UPDATE compression_journal
         SET stage = ?1,
             error_category = ?2,
             error_message = ?3,
             updated_at = ?4
         WHERE run_id = ?5 AND item_key = ?6",
        params![stage, error_category, error_message, now, run_id, item_key],
    );
}

fn journal_mark_cancelled(pool: &DbPool, run_id: &str) {
    let Ok(conn) = pool.get() else {
        return;
    };
    let now = Utc::now().to_rfc3339();
    let _ = conn.execute(
        "UPDATE compression_journal
         SET stage = 'skipped',
             error_category = 'interrupted',
             error_message = 'Lot annulé manuellement par l''administrateur',
             updated_at = ?1
         WHERE run_id = ?2
           AND stage IN ('pending', 'checking', 'extracting', 'compressing', 'verifying', 'committing')",
        params![now, run_id],
    );
}

/// Scans `<roms_dir>` for orphaned `.romvault_bak` / `.m3u.romvault_tmp` files and purges `<roms_dir>/.romvault_tmp/`.
/// Returns `(restored_backups, cleaned_stale_backups, freed_temp_bytes)`.
fn cleanup_roms_compression_artifacts(roms_dir: &Path) -> (usize, usize, u64) {
    if !roms_dir.exists() {
        return (0, 0, 0);
    }

    // 1. Restore any orphaned .romvault_bak files (interrupted atomic rename)
    let mut restored = 0usize;
    let mut cleaned_bak = 0usize;
    let mut freed_bytes = 0u64;
    for entry in WalkDir::new(roms_dir)
        .max_depth(4)
        .into_iter()
        .filter_entry(|e| e.file_name().to_string_lossy() != ".romvault_tmp")
        .filter_map(|e| e.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let name = path.to_string_lossy();
        if let Some(orig_str) = name.strip_suffix(".romvault_bak") {
            let orig = Path::new(orig_str);
            let bak_len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            let orig_non_empty = fs::metadata(orig).map(|m| m.len() > 0).unwrap_or(false);
            if !orig.exists() || (!orig_non_empty && bak_len > 0) {
                if fs::rename(path, orig).is_ok() {
                    restored += 1;
                }
            } else if orig_non_empty {
                if fs::remove_file(path).is_ok() {
                    cleaned_bak += 1;
                    freed_bytes = freed_bytes.saturating_add(bak_len);
                }
            }
        } else if name.ends_with(".m3u.romvault_tmp") {
            let sz = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            if fs::remove_file(path).is_ok() {
                freed_bytes = freed_bytes.saturating_add(sz);
            }
        }
    }

    // 2. Purge interrupted .romvault_tmp directory
    let tmp_root = roms_dir.join(".romvault_tmp");
    if tmp_root.exists() {
        let tmp_bytes = dir_total_bytes(&tmp_root);
        if fs::remove_dir_all(&tmp_root).is_ok() {
            freed_bytes = freed_bytes.saturating_add(tmp_bytes);
        }
    }

    (restored, cleaned_bak, freed_bytes)
}

/// Full crash-recovery executed on server startup:
/// 1. Restores any `.romvault_bak` backups atomically (zero data loss).
/// 2. Purges `<roms_dir>/.romvault_tmp/` and any journal-recorded `temp_dir`, measuring freed bytes.
/// 3. Preserves `target_path` and cleans up `source_path` when DB already committed; otherwise removes partial `target_path` orphans when `source_path` is still intact.
/// 4. Marks all in-flight and pending items of interrupted runs as `interrupted`.
/// 5. Populates `CompressionRecoveryInfo` exposed in `CompressionBatchState.recovery`.
pub fn recover_interrupted_compression_on_startup(
    pool: &DbPool,
    roms_dir: &Path,
) -> Option<CompressionRecoveryInfo> {
    let (mut restored_backups, cleaned_bak, mut freed_temp_bytes) =
        cleanup_roms_compression_artifacts(roms_dir);

    let Ok(conn) = pool.get() else {
        set_recovery_info(None);
        return None;
    };

    let now = Utc::now().to_rfc3339();
    let mut affected_runs: HashSet<String> = HashSet::new();

    // 3. Inspect any rows stuck in active stages (including 'committed' where post-commit cleanup didn't finish)
    let active_rows: Vec<(
        i64,
        String,
        String,
        i64,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
    )> = conn
        .prepare(
            "SELECT id, run_id, target_kind, target_id, source_path, target_path, backup_path, temp_dir, stage
             FROM compression_journal
             WHERE stage IN ('checking', 'extracting', 'compressing', 'verifying', 'committing', 'committed')",
        )
        .and_then(|mut stmt| {
            let iter = stmt.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            })?;
            Ok(iter.filter_map(|r| r.ok()).collect())
        })
        .unwrap_or_default();

    for (
        row_id,
        run_id,
        target_kind,
        target_id,
        source_path,
        target_path,
        backup_path,
        temp_dir,
        stage,
    ) in active_rows
    {
        // Clean any recorded temp_dir that wasn't inside roms_dir/.romvault_tmp
        if let Some(ref td) = temp_dir {
            let td_path = Path::new(td);
            if td_path.exists() {
                let sz = dir_total_bytes(td_path);
                if fs::remove_dir_all(td_path).is_ok() {
                    freed_temp_bytes = freed_temp_bytes.saturating_add(sz);
                }
            }
        }

        let src = Path::new(&source_path);
        let db_already_points_to_target = target_path.as_ref().map_or(false, |tp| {
            let sql = if target_kind == "game" {
                "SELECT file_path FROM games WHERE id = ?1"
            } else {
                "SELECT file_path FROM game_extras WHERE id = ?1"
            };
            conn.query_row(sql, params![target_id], |r| r.get::<_, String>(0))
                .map(|fp| fp == *tp)
                .unwrap_or(false)
        });
        let is_committed = stage == "committed" || db_already_points_to_target;

        if is_committed {
            // DB transaction already committed to `target_path`!
            // Preserve `target_path`, finish removing `source_path` (and optical companions / stale backup),
            // and mark the journal row `completed`.
            if let Some(ref bp) = backup_path {
                let bak = Path::new(bp);
                if bak.is_file() {
                    let bak_len = fs::metadata(bak).map(|m| m.len()).unwrap_or(0);
                    if fs::remove_file(bak).is_ok() {
                        freed_temp_bytes = freed_temp_bytes.saturating_add(bak_len);
                    }
                }
            }

            if let Some(ref tp) = target_path {
                if tp != &source_path && Path::new(tp).is_file() {
                    if src.is_file() {
                        let companions = parse_optical_companions(src);
                        for comp in companions {
                            if comp.is_file() {
                                let sz = fs::metadata(&comp).map(|m| m.len()).unwrap_or(0);
                                if fs::remove_file(&comp).is_ok() {
                                    freed_temp_bytes = freed_temp_bytes.saturating_add(sz);
                                }
                            }
                        }
                        let src_len = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
                        if fs::remove_file(src).is_ok() {
                            freed_temp_bytes = freed_temp_bytes.saturating_add(src_len);
                        }
                    }
                    if let (Some(parent), Some(old_name), Some(new_name)) = (
                        src.parent(),
                        src.file_name().and_then(|s| s.to_str()),
                        Path::new(tp).file_name().and_then(|s| s.to_str()),
                    ) {
                        let _ = update_m3u_playlists(parent, old_name, new_name);
                    }
                }
            }

            let _ = conn.execute(
                "UPDATE compression_journal
                 SET stage = 'completed',
                     updated_at = ?1
                 WHERE id = ?2",
                params![now, row_id],
            );
            continue;
        }

        affected_runs.insert(run_id);

        // Restore recorded backup_path if it still exists and source is missing/empty
        if let Some(ref bp) = backup_path {
            let bak = Path::new(bp);
            if bak.is_file() {
                let bak_len = fs::metadata(bak).map(|m| m.len()).unwrap_or(0);
                let src_ok = fs::metadata(src).map(|m| m.len() > 0).unwrap_or(false);
                if !src.exists() || (!src_ok && bak_len > 0) {
                    if fs::rename(bak, src).is_ok() {
                        restored_backups += 1;
                    }
                } else if src_ok && fs::remove_file(bak).is_ok() {
                    freed_temp_bytes = freed_temp_bytes.saturating_add(bak_len);
                }
            }
        }

        // Remove partial target_path if different from source_path and source_path is still intact
        if let Some(ref tp) = target_path {
            if tp != &source_path {
                let tgt = Path::new(tp);
                if tgt.is_file() && src.is_file() {
                    let tgt_len = fs::metadata(tgt).map(|m| m.len()).unwrap_or(0);
                    if fs::remove_file(tgt).is_ok() {
                        freed_temp_bytes = freed_temp_bytes.saturating_add(tgt_len);
                    }
                }
            }
        }

        let _ = conn.execute(
            "UPDATE compression_journal
             SET stage = 'interrupted',
                 error_category = 'interrupted',
                 error_message = 'Interrompu par un arrêt brutal du serveur — fichier original vérifié intact et espace temporaire nettoyé',
                 updated_at = ?1
             WHERE id = ?2",
            params![now, row_id],
        );
    }

    // Also catch any orphaned `pending` rows (e.g. crash right after inserting batch or between files)
    let pending_runs: Vec<String> = conn
        .prepare("SELECT DISTINCT run_id FROM compression_journal WHERE stage = 'pending'")
        .and_then(|mut stmt| {
            let iter = stmt.query_map([], |r| r.get::<_, String>(0))?;
            Ok(iter.filter_map(|r| r.ok()).collect())
        })
        .unwrap_or_default();
    for rid in pending_runs {
        affected_runs.insert(rid);
    }

    for rid in &affected_runs {
        let _ = conn.execute(
            "UPDATE compression_journal
             SET stage = 'interrupted',
                 error_category = 'interrupted',
                 error_message = 'En attente lors d''un arrêt brutal du serveur — prêt à être repris',
                 updated_at = ?1
             WHERE run_id = ?2 AND stage = 'pending'",
            params![now, rid],
        );
    }

    // 5. Build CompressionRecoveryInfo from the most recent run that still has unacknowledged interrupted items
    let latest_interrupted_run: Option<(String, String)> = conn
        .query_row(
            "SELECT run_id, MAX(updated_at)
             FROM compression_journal
             WHERE stage = 'interrupted'
             GROUP BY run_id
             ORDER BY MAX(updated_at) DESC
             LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();

    let recovery = if let Some((run_id, interrupted_at)) = latest_interrupted_run {
        let interrupted_count: usize = conn
            .query_row(
                "SELECT COUNT(*) FROM compression_journal WHERE run_id = ?1 AND stage = 'interrupted'",
                params![run_id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize;

        let items_preview: Vec<String> = conn
            .prepare(
                "SELECT title FROM compression_journal
                 WHERE run_id = ?1 AND stage = 'interrupted'
                 ORDER BY id ASC
                 LIMIT 5",
            )
            .and_then(|mut stmt| {
                let iter = stmt.query_map(params![run_id], |r| r.get::<_, String>(0))?;
                Ok(iter.filter_map(|r| r.ok()).collect())
            })
            .unwrap_or_default();

        if interrupted_count > 0 {
            let info = CompressionRecoveryInfo {
                has_interrupted_batch: true,
                run_id,
                interrupted_count,
                restored_backups,
                freed_temp_bytes,
                interrupted_at,
                items_preview,
            };
            warn!(
                "Compression crash recovery: run_id={}, interrupted_items={}, restored_backups={}, freed_temp_bytes={}",
                info.run_id, info.interrupted_count, info.restored_backups, info.freed_temp_bytes
            );
            Some(info)
        } else {
            None
        }
    } else {
        if restored_backups > 0 || cleaned_bak > 0 || freed_temp_bytes > 0 {
            info!(
                "Compression startup cleanup: restored {} backup(s), removed {} stale backup(s), freed {} bytes",
                restored_backups, cleaned_bak, freed_temp_bytes
            );
        }
        None
    };

    set_recovery_info(recovery.clone());
    if let Ok(mut guard) = compress_batch_state().try_lock() {
        guard.recovery = recovery.clone();
    }
    recovery
}

fn parse_progress_percentage(line: &str) -> Option<f32> {
    let mut latest: Option<f32> = None;
    for (idx, _) in line.match_indices('%') {
        let prefix = &line[..idx];
        let suffix = &line[idx + 1..];

        // Ignore compression ratio percentages like `(ratio=64.2%)` emitted by chdman
        if suffix.starts_with(')') {
            continue;
        }

        let num_str: String = prefix
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if num_str.is_empty() {
            continue;
        }

        let before_num = prefix[..prefix.len() - num_str.len()].trim_end();
        let before_lower = before_num.to_ascii_lowercase();
        if before_lower.ends_with('=')
            || before_lower.ends_with("ratio")
            || before_lower.ends_with("ratio:")
        {
            continue;
        }

        if let Ok(val) = num_str.parse::<f32>() {
            if (0.0..=100.0).contains(&val) {
                latest = Some(val);
            }
        }
    }
    latest
}

async fn run_command_with_progress(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    cpu_cfg: &CpuProfileConfig,
    watch_dir: Option<&Path>,
    progress_cb: Option<&(dyn Fn(f32) + Send + Sync)>,
    cancel_token: &Arc<AtomicBool>,
) -> Result<String> {
    if cancel_token.load(Ordering::SeqCst) {
        return Err(anyhow!("Compression annulée par l'utilisateur"));
    }

    let mut cmd = if let Some((ionice_bin, supports_ignore)) = detect_ionice() {
        let mut c = TokioCommand::new(&ionice_bin);
        if supports_ignore {
            c.arg("-t");
        }
        if cpu_cfg.ionice_idle {
            c.args(["-c", "3"]);
        } else {
            c.args(["-c", "2", "-n", "7"]);
        }
        c.arg(program);
        c.args(args);
        c
    } else {
        let mut c = TokioCommand::new(program);
        c.args(args);
        c
    };

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }

    // Always lower OS CPU scheduling priority so NAS web UI, SMB, Jellyfin, etc. stay responsive,
    // and place the child in its own process group so cancellation kills wrapped tools too.
    let nice_val = cpu_cfg.nice_val;
    unsafe {
        cmd.pre_exec(move || {
            libc::setpgid(0, 0);
            libc::setpriority(libc::PRIO_PROCESS, 0, nice_val);
            Ok(())
        });
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow!("Impossible de lancer '{}': {}", program, e))?;

    if let Some(pid) = child.id() {
        ACTIVE_CHILD_PID.store(pid, Ordering::SeqCst);
    }

    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();

    let (tx, mut rx) = tokio::sync::mpsc::channel::<(bool, Vec<u8>)>(64);

    let tx_out = tx.clone();
    let out_task = tokio::spawn(async move {
        if let Some(ref mut s) = stdout {
            let mut buf = [0u8; 2048];
            loop {
                match s.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let _ = tx_out.send((false, buf[..n].to_vec())).await;
                    }
                }
            }
        }
    });

    let tx_err = tx.clone();
    let err_task = tokio::spawn(async move {
        if let Some(ref mut s) = stderr {
            let mut buf = [0u8; 2048];
            loop {
                match s.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let _ = tx_err.send((true, buf[..n].to_vec())).await;
                    }
                }
            }
        }
    });
    drop(tx);

    let watchdog_timeout = compression_watchdog_timeout();
    let mut last_activity = Instant::now();
    let mut last_dir_size = watch_dir.map(dir_total_bytes).unwrap_or(0);
    let mut watchdog_tick = tokio::time::interval(Duration::from_secs(15));
    watchdog_tick.tick().await; // skip immediate first tick
    let mut timed_out = false;

    let mut combined_tail = String::new();
    let mut out_line_buf = String::new();
    let mut err_line_buf = String::new();
    let mut max_reported_pct: f32 = -1.0;

    let mut feed_progress = |is_err: bool, text: &str| {
        let Some(cb) = progress_cb else {
            return;
        };
        let buf = if is_err {
            &mut err_line_buf
        } else {
            &mut out_line_buf
        };
        for ch in text.chars() {
            if ch == '\r' || ch == '\n' {
                if !buf.is_empty() {
                    if let Some(pct) = parse_progress_percentage(buf) {
                        if pct > max_reported_pct {
                            max_reported_pct = pct;
                            cb(pct);
                        }
                    }
                    buf.clear();
                }
            } else {
                buf.push(ch);
                if buf.len() > 512 {
                    if let Some(pct) = parse_progress_percentage(buf) {
                        if pct > max_reported_pct {
                            max_reported_pct = pct;
                            cb(pct);
                        }
                    }
                    buf.clear();
                }
            }
        }
        // Also inspect current partial line if it already ends with `complete` or `% ` (e.g. 7z / chdman without trailing \r yet)
        if !buf.is_empty() && (buf.ends_with("complete...") || buf.ends_with("% ")) {
            if let Some(pct) = parse_progress_percentage(buf) {
                if pct > max_reported_pct {
                    max_reported_pct = pct;
                    cb(pct);
                }
            }
        }
    };

    loop {
        tokio::select! {
            maybe_chunk = rx.recv() => {
                match maybe_chunk {
                    Some((is_err, bytes)) => {
                        if !bytes.is_empty() {
                            last_activity = Instant::now();
                        }
                        let text = String::from_utf8_lossy(&bytes);
                        feed_progress(is_err, &text);
                        combined_tail.push_str(&text);
                        if combined_tail.len() > 8192 {
                            let mut safe_idx = combined_tail.len() - 4096;
                            while safe_idx < combined_tail.len() && !combined_tail.is_char_boundary(safe_idx) {
                                safe_idx += 1;
                            }
                            combined_tail.drain(..safe_idx);
                        }
                    }
                    None => break,
                }
            }
            _ = watchdog_tick.tick() => {
                if cancel_token.load(Ordering::SeqCst) {
                    kill_active_child();
                    let _ = child.kill().await;
                    break;
                }
                if let Some(dir) = watch_dir {
                    let cur_sz = dir_total_bytes(dir);
                    if cur_sz != last_dir_size {
                        last_dir_size = cur_sz;
                        last_activity = Instant::now();
                    }
                }
                if last_activity.elapsed() >= watchdog_timeout {
                    timed_out = true;
                    warn!(
                        "Compression watchdog timeout: '{}' produced no progress or disk activity for {}s",
                        program,
                        watchdog_timeout.as_secs()
                    );
                    kill_active_child();
                    let _ = child.kill().await;
                    break;
                }
            }
        }
    }

    let _ = out_task.await;
    let _ = err_task.await;
    let status = child.wait().await?;
    ACTIVE_CHILD_PID.store(0, Ordering::SeqCst);

    if timed_out {
        return Err(anyhow!(
            "Timeout watchdog : aucune progression ni activité disque pendant {} min ({})",
            (watchdog_timeout.as_secs() / 60).max(1),
            program
        ));
    }

    if cancel_token.load(Ordering::SeqCst) {
        return Err(anyhow!("Compression annulée par l'utilisateur"));
    }

    if !status.success() {
        let code = status.code().unwrap_or(-1);
        let summary = combined_tail
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("erreur inconnue");
        return Err(anyhow!(
            "{} a échoué (code {}) : {}",
            program,
            code,
            summary.trim()
        ));
    }

    Ok(combined_tail)
}

fn compute_file_md5(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Md5::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn collect_extracted_top_level_entries(extract_dir: &Path) -> Result<Vec<String>> {
    let mut entries = Vec::new();
    for e in fs::read_dir(extract_dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().to_string();
        if !name.is_empty() {
            entries.push(name);
        }
    }
    entries.sort();
    if entries.is_empty() {
        return Err(anyhow!("Aucun fichier extrait de l'archive source"));
    }
    Ok(entries)
}

fn find_primary_file_in_dir(dir: &Path, preferred_exts: &[&str]) -> Option<PathBuf> {
    let mut all_files: Vec<(PathBuf, String, u64)> = Vec::new();
    for entry in WalkDir::new(dir).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path().to_path_buf();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
        all_files.push((p, ext, sz));
    }

    for pref in preferred_exts {
        if let Some((p, _, _)) = all_files.iter().find(|(_, e, _)| e == pref) {
            return Some(p.clone());
        }
    }
    all_files
        .into_iter()
        .max_by_key(|(_, _, sz)| *sz)
        .map(|(p, _, _)| p)
}

async fn update_stage(stage: &str, pct: f32) {
    let mut guard = compress_batch_state().lock().await;
    if let Some(ref mut cur) = guard.current_item {
        cur.stage = stage.to_string();
        cur.progress_pct = pct;
    }
}

/// Executes the full 7-step atomic compression pipeline on a single candidate.
#[allow(clippy::too_many_arguments)]
pub async fn compress_single_candidate(
    pool: &DbPool,
    roms_dir: &Path,
    data_dir: &Path,
    candidate: &CompressionCandidate,
    tools: &CompressionToolsStatus,
    opts: &CompressionRunOptions,
    run_id: &str,
    track_batch_ui: bool,
    cancel_token: &Arc<AtomicBool>,
) -> Result<SingleItemOutcome> {
    let cpu_cfg = resolve_cpu_profile_from_env(Some(&opts.cpu_profile));

    if track_batch_ui {
        update_stage("checking", 0.0).await;
    }
    journal_update_stage(pool, run_id, &candidate.item_key, "checking", None, None, None);

    let source_path = PathBuf::from(&candidate.file_path);
    if !source_path.is_file() {
        return Err(anyhow!("Fichier source introuvable : {}", source_path.display()));
    }

    let parent_dir = source_path
        .parent()
        .ok_or_else(|| anyhow!("Impossible de déterminer le dossier parent"))?;
    let old_filename = source_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| anyhow!("Nom de fichier invalide"))?
        .to_string();
    let source_stem = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| anyhow!("Nom de fichier sans base"))?
        .to_string();
    let source_ext = source_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let companions = parse_optical_companions(&source_path);
    let main_size = fs::metadata(&source_path)?.len() as i64;
    let companion_size: i64 = companions
        .iter()
        .map(|p| fs::metadata(p).map(|m| m.len() as i64).unwrap_or(0))
        .sum();
    let source_size = main_size.saturating_add(companion_size);

    let source_is_archive = matches!(source_ext.as_str(), "zip" | "7z" | "rar");
    let inner_uncompressed_est: u64 = if source_is_archive {
        inspect_archive_checked(&source_path)
            .ok()
            .map(|entries| entries.iter().map(|e| e.size).sum::<u64>())
            .filter(|s| *s > 0)
            .unwrap_or((source_size as u64).saturating_mul(2))
    } else {
        source_size as u64
    };

    // -------------------------------------------------------------------------
    // STEP 1: Pre-check free disk space on ROMs volume (statvfs + safety margin)
    // -------------------------------------------------------------------------
    let required_bytes: u64 = if source_is_archive {
        ((inner_uncompressed_est as f64) * 2.25).ceil() as u64
    } else {
        ((source_size as f64) * 1.15).ceil() as u64
    }
    .saturating_add(opts.safety_margin_bytes);

    let vol = get_volume_info(roms_dir);
    if vol.exists && vol.available_bytes < required_bytes {
        return Err(anyhow!(
            "Espace disque insuffisant sur {} (requis : {} Mo, disponible : {} Mo)",
            vol.path,
            required_bytes / (1024 * 1024),
            vol.available_bytes / (1024 * 1024)
        ));
    }

    // Capture source fingerprint & inner_md5 before touching anything
    let source_path_clone = source_path.clone();
    let source_fp = tokio::task::spawn_blocking(move || {
        compute_content_fingerprint(&source_path_clone, None)
    })
    .await
    .ok()
    .flatten();

    let mut preserved_inner_md5: Option<String> = None;
    if candidate.target_kind == "game" {
        if let Ok(conn) = pool.get() {
            preserved_inner_md5 = conn
                .query_row(
                    "SELECT COALESCE(inner_md5, CASE WHEN ?2 = 0 THEN md5 ELSE NULL END) FROM games WHERE id = ?1",
                    params![candidate.id, if source_is_archive { 1 } else { 0 }],
                    |r| r.get::<_, Option<String>>(0),
                )
                .ok()
                .flatten()
                .filter(|s| !s.trim().is_empty());
        }
        // If raw single ROM <= 512 MiB and inner_md5 wasn't stored yet, compute it now for RA
        if preserved_inner_md5.is_none()
            && !source_is_archive
            && companions.is_empty()
            && (source_size as u64) <= FULL_HASH_MAX_BYTES
        {
            let sp = source_path.clone();
            preserved_inner_md5 = tokio::task::spawn_blocking(move || compute_file_md5(&sp).ok())
                .await
                .ok()
                .flatten();
        }
    }

    // -------------------------------------------------------------------------
    // STEP 2: Create isolated temporary workspace on the same filesystem
    // -------------------------------------------------------------------------
    let safe_item_id = candidate.item_key.replace(':', "_");
    let tmp_dir = roms_dir
        .join(".romvault_tmp")
        .join(run_id)
        .join(&safe_item_id);
    if tmp_dir.exists() {
        let _ = fs::remove_dir_all(&tmp_dir);
    }
    fs::create_dir_all(&tmp_dir).map_err(|e| {
        if is_enospc(&e) {
            anyhow!("ENOSPC — Espace disque insuffisant lors de la création du dossier temporaire : {}", e)
        } else {
            anyhow!("Impossible de créer le dossier temporaire : {}", e)
        }
    })?;
    journal_update_stage(
        pool,
        run_id,
        &candidate.item_key,
        "checking",
        None,
        None,
        Some(&tmp_dir),
    );

    // Ensure tmp_dir is cleaned up on any early error return
    let cleanup_tmp = |dir: &Path| {
        let _ = fs::remove_dir_all(dir);
    };

    let sz_bin = tools
        .sevenzip
        .binary_path
        .as_deref()
        .unwrap_or_else(|| sevenzip_bin())
        .to_string();

    // Progress callback updating batch UI state without blocking
    let progress_cb_holder: Option<Arc<dyn Fn(f32) + Send + Sync>> = if track_batch_ui {
        Some(Arc::new(|pct: f32| {
            if let Ok(mut guard) = compress_batch_state().try_lock() {
                if let Some(ref mut cur) = guard.current_item {
                    cur.progress_pct = pct;
                }
            }
        }))
    } else {
        None
    };

    // Determine effective strategy (Switch falls back cleanly to SevenZipMax if nsz not ready)
    let effective_strategy = match candidate.strategy {
        CompressionStrategy::SwitchNszOr7z if !tools.nsz.ready => CompressionStrategy::SevenZipMax,
        other => other,
    };

    let mut extracted_dir: Option<PathBuf> = None;
    if source_is_archive {
        if track_batch_ui {
            update_stage("extracting", 0.0).await;
        }
        journal_update_stage(
            pool,
            run_id,
            &candidate.item_key,
            "extracting",
            None,
            None,
            Some(&tmp_dir),
        );
        let ex_dir = tmp_dir.join("extracted");
        fs::create_dir_all(&ex_dir)?;
        let args = vec![
            "x".to_string(),
            "-p".to_string(),
            "-y".to_string(),
            format!("-mmt={}", cpu_cfg.max_threads),
            "-bsp1".to_string(),
            format!("-o{}", ex_dir.display()),
            "--".to_string(),
            source_path.to_string_lossy().to_string(),
        ];
        if let Err(e) = run_command_with_progress(
            &sz_bin,
            &args,
            None,
            &cpu_cfg,
            Some(&tmp_dir),
            progress_cb_holder.as_deref(),
            cancel_token,
        )
        .await
        {
            cleanup_tmp(&tmp_dir);
            return Err(e);
        }

        // Capture inner_md5 from extracted single ROM if still missing (for RetroAchievements)
        if candidate.target_kind == "game" && preserved_inner_md5.is_none() {
            let ex_clone = ex_dir.clone();
            preserved_inner_md5 = tokio::task::spawn_blocking(move || {
                let files: Vec<PathBuf> = WalkDir::new(&ex_clone)
                    .into_iter()
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_type().is_file())
                    .map(|e| e.path().to_path_buf())
                    .collect();
                if files.len() == 1 {
                    let sz = fs::metadata(&files[0]).map(|m| m.len()).unwrap_or(u64::MAX);
                    if sz <= FULL_HASH_MAX_BYTES {
                        return compute_file_md5(&files[0]).ok();
                    }
                }
                None
            })
            .await
            .ok()
            .flatten();
        }
        extracted_dir = Some(ex_dir);
    }

    // -------------------------------------------------------------------------
    // STEP 3: Execute compression tool with real-time progress
    // -------------------------------------------------------------------------
    if track_batch_ui {
        update_stage("compressing", 0.0).await;
    }
    journal_update_stage(
        pool,
        run_id,
        &candidate.item_key,
        "compressing",
        None,
        None,
        Some(&tmp_dir),
    );

    let target_ext: String;
    let effective_profile: String;
    let out_path: PathBuf;
    let is_playability_upgrade: bool;

    match effective_strategy {
        CompressionStrategy::ZipUltra => {
            target_ext = "zip".to_string();
            effective_profile = "zip-ultra-v1".to_string();
            out_path = tmp_dir.join(format!("{}.zip", source_stem));
            is_playability_upgrade = false;

            if let Some(ref ex_dir) = extracted_dir {
                let entries = match collect_extracted_top_level_entries(ex_dir) {
                    Ok(v) => v,
                    Err(e) => {
                        cleanup_tmp(&tmp_dir);
                        return Err(e);
                    }
                };
                let mut args = vec![
                    "a".to_string(),
                    "-tzip".to_string(),
                    "-mm=Deflate".to_string(),
                    "-mx=9".to_string(),
                    "-mfb=258".to_string(),
                    "-mpass=15".to_string(),
                    format!("-mmt={}", cpu_cfg.max_threads),
                    "-bsp1".to_string(),
                    "-y".to_string(),
                    "--".to_string(),
                    out_path.to_string_lossy().to_string(),
                ];
                args.extend(entries);
                if let Err(e) = run_command_with_progress(
                    &sz_bin,
                    &args,
                    Some(ex_dir),
                    &cpu_cfg,
                    Some(&tmp_dir),
                    progress_cb_holder.as_deref(),
                    cancel_token,
                )
                .await
                {
                    cleanup_tmp(&tmp_dir);
                    return Err(e);
                }
            } else {
                let args = vec![
                    "a".to_string(),
                    "-tzip".to_string(),
                    "-mm=Deflate".to_string(),
                    "-mx=9".to_string(),
                    "-mfb=258".to_string(),
                    "-mpass=15".to_string(),
                    format!("-mmt={}", cpu_cfg.max_threads),
                    "-bsp1".to_string(),
                    "-y".to_string(),
                    "--".to_string(),
                    out_path.to_string_lossy().to_string(),
                    source_path.to_string_lossy().to_string(),
                ];
                if let Err(e) = run_command_with_progress(
                    &sz_bin,
                    &args,
                    None,
                    &cpu_cfg,
                    Some(&tmp_dir),
                    progress_cb_holder.as_deref(),
                    cancel_token,
                )
                .await
                {
                    cleanup_tmp(&tmp_dir);
                    return Err(e);
                }
            }
        }
        CompressionStrategy::SevenZipMax => {
            target_ext = "7z".to_string();
            effective_profile = "7z-lzma2-ultra-v1".to_string();
            out_path = tmp_dir.join(format!("{}.7z", source_stem));
            is_playability_upgrade = false;

            if let Some(ref ex_dir) = extracted_dir {
                let entries = match collect_extracted_top_level_entries(ex_dir) {
                    Ok(v) => v,
                    Err(e) => {
                        cleanup_tmp(&tmp_dir);
                        return Err(e);
                    }
                };
                let mut args = vec![
                    "a".to_string(),
                    "-t7z".to_string(),
                    "-m0=lzma2".to_string(),
                    "-mx=9".to_string(),
                    "-mfb=64".to_string(),
                    format!("-md={}", cpu_cfg.lzma2_dict),
                    "-ms=on".to_string(),
                    format!("-mmt={}", cpu_cfg.max_threads),
                    "-bsp1".to_string(),
                    "-y".to_string(),
                    "--".to_string(),
                    out_path.to_string_lossy().to_string(),
                ];
                args.extend(entries);
                if let Err(e) = run_command_with_progress(
                    &sz_bin,
                    &args,
                    Some(ex_dir),
                    &cpu_cfg,
                    Some(&tmp_dir),
                    progress_cb_holder.as_deref(),
                    cancel_token,
                )
                .await
                {
                    cleanup_tmp(&tmp_dir);
                    return Err(e);
                }
            } else {
                let args = vec![
                    "a".to_string(),
                    "-t7z".to_string(),
                    "-m0=lzma2".to_string(),
                    "-mx=9".to_string(),
                    "-mfb=64".to_string(),
                    format!("-md={}", cpu_cfg.lzma2_dict),
                    "-ms=on".to_string(),
                    format!("-mmt={}", cpu_cfg.max_threads),
                    "-bsp1".to_string(),
                    "-y".to_string(),
                    "--".to_string(),
                    out_path.to_string_lossy().to_string(),
                    source_path.to_string_lossy().to_string(),
                ];
                if let Err(e) = run_command_with_progress(
                    &sz_bin,
                    &args,
                    None,
                    &cpu_cfg,
                    Some(&tmp_dir),
                    progress_cb_holder.as_deref(),
                    cancel_token,
                )
                .await
                {
                    cleanup_tmp(&tmp_dir);
                    return Err(e);
                }
            }
        }
        CompressionStrategy::ChdCd | CompressionStrategy::ChdDvd => {
            let chdman_bin = tools
                .chdman
                .binary_path
                .clone()
                .ok_or_else(|| anyhow!("Outil chdman non disponible"))?;
            target_ext = "chd".to_string();
            out_path = tmp_dir.join(format!("{}.chd", source_stem));
            is_playability_upgrade = source_is_archive;

            let input_disc = if let Some(ref ex_dir) = extracted_dir {
                match find_primary_file_in_dir(
                    ex_dir,
                    &["cue", "gdi", "ccd", "iso", "cdi", "mdf", "img", "cso"],
                ) {
                    Some(p) => p,
                    None => {
                        cleanup_tmp(&tmp_dir);
                        return Err(anyhow!("Aucune image disque trouvée dans l'archive extraite"));
                    }
                }
            } else if source_ext == "gz" {
                // Decompress .iso.gz via 7zz before feeding to chdman
                let ex_dir = tmp_dir.join("extracted_gz");
                fs::create_dir_all(&ex_dir)?;
                let args = vec![
                    "x".to_string(),
                    "-y".to_string(),
                    format!("-mmt={}", cpu_cfg.max_threads),
                    format!("-o{}", ex_dir.display()),
                    "--".to_string(),
                    source_path.to_string_lossy().to_string(),
                ];
                if let Err(e) = run_command_with_progress(
                    &sz_bin,
                    &args,
                    None,
                    &cpu_cfg,
                    Some(&tmp_dir),
                    None,
                    cancel_token,
                )
                .await
                {
                    cleanup_tmp(&tmp_dir);
                    return Err(e);
                }
                match find_primary_file_in_dir(&ex_dir, &["iso", "bin", "img"]) {
                    Some(p) => p,
                    None => {
                        cleanup_tmp(&tmp_dir);
                        return Err(anyhow!("Échec de la décompression .gz"));
                    }
                }
            } else {
                source_path.clone()
            };

            let disc_total_bytes: u64 = {
                let comps = parse_optical_companions(&input_disc);
                let base = fs::metadata(&input_disc).map(|m| m.len()).unwrap_or(0);
                let extra: u64 = comps
                    .iter()
                    .map(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0))
                    .sum();
                base + extra
            };

            let use_dvd = match effective_strategy {
                CompressionStrategy::ChdDvd => {
                    if !tools.chdman.supports_createdvd {
                        false
                    } else if candidate.system_id == "psp" {
                        true
                    } else {
                        // PS2: DVD if > 750 MiB, CD otherwise
                        disc_total_bytes > 750 * 1024 * 1024
                    }
                }
                _ => false,
            };

            effective_profile = if use_dvd {
                "chd-dvd-v5".to_string()
            } else {
                "chd-cd-v5".to_string()
            };

            let mut args = vec![
                if use_dvd { "createdvd" } else { "createcd" }.to_string(),
                "-i".to_string(),
                input_disc.to_string_lossy().to_string(),
                "-o".to_string(),
                out_path.to_string_lossy().to_string(),
                "-f".to_string(),
            ];
            if tools.chdman.supports_createdvd {
                // MAME chdman uses `-np` (`--numprocessors`) to cap CPU threads
                args.push("-np".to_string());
                args.push(cpu_cfg.max_threads.to_string());
            }
            if use_dvd && candidate.system_id == "psp" {
                args.push("-hs".to_string());
                args.push("2048".to_string());
            }

            if let Err(e) = run_command_with_progress(
                &chdman_bin,
                &args,
                None,
                &cpu_cfg,
                Some(&tmp_dir),
                progress_cb_holder.as_deref(),
                cancel_token,
            )
            .await
            {
                cleanup_tmp(&tmp_dir);
                return Err(e);
            }
        }
        CompressionStrategy::Rvz => {
            let dolphin_bin = tools
                .dolphin_tool
                .binary_path
                .clone()
                .ok_or_else(|| anyhow!("Outil dolphin-tool non disponible"))?;
            target_ext = "rvz".to_string();
            let level = if opts.rvz_max_compression { "19" } else { "5" };
            effective_profile = if opts.rvz_max_compression {
                "rvz-zstd19-v1".to_string()
            } else {
                "rvz-zstd5-v1".to_string()
            };
            out_path = tmp_dir.join(format!("{}.rvz", source_stem));
            is_playability_upgrade = source_is_archive;

            let input_disc = if let Some(ref ex_dir) = extracted_dir {
                match find_primary_file_in_dir(
                    ex_dir,
                    &["iso", "gcm", "gcz", "wbfs", "ciso", "wia"],
                ) {
                    Some(p) => p,
                    None => {
                        cleanup_tmp(&tmp_dir);
                        return Err(anyhow!(
                            "Aucune image GameCube/Wii trouvée dans l'archive extraite"
                        ));
                    }
                }
            } else {
                source_path.clone()
            };

            let args = vec![
                "convert".to_string(),
                "-i".to_string(),
                input_disc.to_string_lossy().to_string(),
                "-o".to_string(),
                out_path.to_string_lossy().to_string(),
                "-f".to_string(),
                "rvz".to_string(),
                "-c".to_string(),
                "zstd".to_string(),
                "-l".to_string(),
                level.to_string(),
                "-b".to_string(),
                "131072".to_string(),
            ];

            if let Err(e) = run_command_with_progress(
                &dolphin_bin,
                &args,
                None,
                &cpu_cfg,
                Some(&tmp_dir),
                progress_cb_holder.as_deref(),
                cancel_token,
            )
            .await
            {
                cleanup_tmp(&tmp_dir);
                return Err(e);
            }
        }
        CompressionStrategy::SwitchNszOr7z => {
            let nsz_bin = tools
                .nsz
                .binary_path
                .clone()
                .ok_or_else(|| anyhow!("Outil nsz non disponible"))?;
            effective_profile = "nsz-19-v1".to_string();
            is_playability_upgrade = source_is_archive;

            let input_file = if let Some(ref ex_dir) = extracted_dir {
                match find_primary_file_in_dir(ex_dir, &["nsp", "xci"]) {
                    Some(p) => p,
                    None => {
                        cleanup_tmp(&tmp_dir);
                        return Err(anyhow!(
                            "Aucun fichier .nsp/.xci trouvé dans l'archive Switch extraite"
                        ));
                    }
                }
            } else {
                source_path.clone()
            };

            let in_ext = input_file
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            target_ext = if in_ext == "xci" {
                "xcz".to_string()
            } else {
                "nsz".to_string()
            };

            // Link prod.keys into tmp_dir so nsz locates it reliably
            let keys_src = data_dir.join("keys").join("prod.keys");
            let keys_dst = tmp_dir.join("prod.keys");
            let _ = fs::copy(&keys_src, &keys_dst);

            let out_dir = tmp_dir.join("nsz_out");
            fs::create_dir_all(&out_dir)?;

            let args = vec![
                "-C".to_string(),
                "-l".to_string(),
                "19".to_string(),
                "-o".to_string(),
                out_dir.to_string_lossy().to_string(),
                input_file.to_string_lossy().to_string(),
            ];
            if let Err(e) = run_command_with_progress(
                &nsz_bin,
                &args,
                Some(&tmp_dir),
                &cpu_cfg,
                Some(&tmp_dir),
                progress_cb_holder.as_deref(),
                cancel_token,
            )
            .await
            {
                cleanup_tmp(&tmp_dir);
                return Err(e);
            }

            out_path = match find_primary_file_in_dir(&out_dir, &["nsz", "xcz"]) {
                Some(p) => p,
                None => {
                    cleanup_tmp(&tmp_dir);
                    return Err(anyhow!("nsz n'a produit aucun fichier .nsz/.xcz"));
                }
            };
        }
        CompressionStrategy::Skip => {
            cleanup_tmp(&tmp_dir);
            return Err(anyhow!("Ce système est exclu de la compression"));
        }
    }

    // -------------------------------------------------------------------------
    // STEP 4: Blocking Integrity Verification
    // -------------------------------------------------------------------------
    if track_batch_ui {
        update_stage("verifying", 100.0).await;
    }
    journal_update_stage(
        pool,
        run_id,
        &candidate.item_key,
        "verifying",
        None,
        None,
        Some(&tmp_dir),
    );

    let new_size = fs::metadata(&out_path)
        .map(|m| m.len() as i64)
        .unwrap_or(0);
    if new_size <= 0 {
        cleanup_tmp(&tmp_dir);
        return Err(anyhow!("Le fichier compressé produit est vide (0 octet)"));
    }

    match target_ext.as_str() {
        "zip" | "7z" => {
            // 4a. Structural & CRC test via 7zz t
            let test_args = vec![
                "t".to_string(),
                "-p".to_string(),
                format!("-mmt={}", cpu_cfg.max_threads),
                "--".to_string(),
                out_path.to_string_lossy().to_string(),
            ];
            if let Err(e) = run_command_with_progress(
                &sz_bin,
                &test_args,
                None,
                &cpu_cfg,
                Some(&tmp_dir),
                None,
                cancel_token,
            )
            .await
            {
                cleanup_tmp(&tmp_dir);
                return Err(anyhow!("Échec vérification intégrité archive : {}", e));
            }
            // 4b. Strict canonical content fingerprint match source vs output
            if let Some(ref src_fp) = source_fp {
                let op = out_path.clone();
                let out_fp = tokio::task::spawn_blocking(move || {
                    compute_content_fingerprint(&op, None)
                })
                .await
                .ok()
                .flatten();

                let Some(ref ofp) = out_fp else {
                    cleanup_tmp(&tmp_dir);
                    return Err(anyhow!(
                        "Impossible de calculer l'empreinte canonique de l'archive produite"
                    ));
                };

                let fp_matches = if src_fp.fingerprint == ofp.fingerprint {
                    true
                } else if src_fp.fingerprint.starts_with("large:")
                    && ofp.fingerprint.starts_with("rom:")
                    && src_fp.inner_size == ofp.inner_size
                {
                    // For >512 MiB raw files compressed into 7z/zip, verify full CRC32 against inner CRC32
                    let sp = source_path.clone();
                    let full_crc = tokio::task::spawn_blocking(move || {
                        compute_full_file_crc32(&sp).ok()
                    })
                    .await
                    .ok()
                    .flatten();
                    full_crc.is_some() && full_crc == ofp.inner_crc32
                } else {
                    false
                };

                if !fp_matches {
                    cleanup_tmp(&tmp_dir);
                    return Err(anyhow!(
                        "Empreinte de contenu divergente après compression (source={} != sortie={})",
                        src_fp.fingerprint,
                        ofp.fingerprint
                    ));
                }
            }
        }
        "chd" => {
            let chdman_bin = tools
                .chdman
                .binary_path
                .clone()
                .ok_or_else(|| anyhow!("Outil chdman introuvable pour la vérification"))?;
            let verify_args = vec![
                "verify".to_string(),
                "-i".to_string(),
                out_path.to_string_lossy().to_string(),
            ];
            if let Err(e) = run_command_with_progress(
                &chdman_bin,
                &verify_args,
                None,
                &cpu_cfg,
                Some(&tmp_dir),
                None,
                cancel_token,
            )
            .await
            {
                cleanup_tmp(&tmp_dir);
                return Err(anyhow!("Échec chdman verify : {}", e));
            }
        }
        "rvz" => {
            let dolphin_bin = tools
                .dolphin_tool
                .binary_path
                .clone()
                .ok_or_else(|| anyhow!("Outil dolphin-tool introuvable pour la vérification"))?;
            let verify_args = vec![
                "verify".to_string(),
                "-i".to_string(),
                out_path.to_string_lossy().to_string(),
            ];
            if let Err(e) = run_command_with_progress(
                &dolphin_bin,
                &verify_args,
                None,
                &cpu_cfg,
                Some(&tmp_dir),
                None,
                cancel_token,
            )
            .await
            {
                cleanup_tmp(&tmp_dir);
                return Err(anyhow!("Échec dolphin-tool verify : {}", e));
            }
        }
        "nsz" | "xcz" => {
            let nsz_bin = tools
                .nsz
                .binary_path
                .clone()
                .ok_or_else(|| anyhow!("Outil nsz introuvable pour la vérification"))?;
            let verify_args = vec![
                "-V".to_string(),
                out_path.to_string_lossy().to_string(),
            ];
            if let Err(e) = run_command_with_progress(
                &nsz_bin,
                &verify_args,
                Some(&tmp_dir),
                &cpu_cfg,
                Some(&tmp_dir),
                None,
                cancel_token,
            )
            .await
            {
                cleanup_tmp(&tmp_dir);
                return Err(anyhow!("Échec nsz verify : {}", e));
            }
        }
        _ => {}
    }

    // -------------------------------------------------------------------------
    // STEP 5: Savings Threshold & Anti-Bloat Check
    // -------------------------------------------------------------------------
    let saved_bytes = source_size - new_size;
    let savings_pct = if source_size > 0 {
        (saved_bytes as f64 / source_size as f64) * 100.0
    } else {
        0.0
    };
    let is_same_format = source_ext == target_ext;

    let accept = if is_same_format {
        saved_bytes > 0
            && (savings_pct >= opts.min_savings_pct || saved_bytes >= opts.min_savings_bytes)
    } else if is_playability_upgrade {
        // Converting an unplayable .zip/.7z into playable .chd/.rvz/.nsz: reject only if >5% larger
        (new_size as f64) <= (source_size as f64) * 1.05
    } else if opts.allow_format_conversion_even_if_small_gain {
        // Format conversion (e.g. raw -> zip/7z, iso -> chd/rvz, zip -> 7z): must still save space (never bloat)
        saved_bytes > 0
    } else {
        saved_bytes > 0
            && (savings_pct >= opts.min_savings_pct || saved_bytes >= opts.min_savings_bytes)
    };

    if !accept {
        cleanup_tmp(&tmp_dir);
        let now = Utc::now().to_rfc3339();
        if let Ok(conn) = pool.get() {
            if candidate.target_kind == "game" {
                let _ = conn.execute(
                    "UPDATE games
                     SET compression_status = 'skipped_no_gain',
                         compression_profile = ?1,
                         compression_checked_size = ?2,
                         compression_checked_at = ?3
                     WHERE id = ?4",
                    params![effective_profile, source_size, now, candidate.id],
                );
            } else {
                let _ = conn.execute(
                    "UPDATE game_extras
                     SET compression_status = 'skipped_no_gain',
                         compression_profile = ?1,
                         compression_checked_size = ?2,
                         compression_checked_at = ?3
                     WHERE id = ?4",
                    params![effective_profile, source_size, now, candidate.id],
                );
            }
        }
        invalidate_storage_cache();

        let reason_msg = if saved_bytes <= 0 {
            format!(
                "Fichier incompressible ({} o → {} o) — original conservé",
                source_size, new_size
            )
        } else {
            format!(
                "Gain insuffisant ({:.2} %, {} o < seuil {:.1} % / {} Ko) — original conservé",
                savings_pct,
                saved_bytes,
                opts.min_savings_pct,
                opts.min_savings_bytes / 1024
            )
        };
        return Ok(SingleItemOutcome::SkippedNoGain {
            old_filename,
            source_size,
            candidate_size: new_size,
            reason: reason_msg,
        });
    }

    // -------------------------------------------------------------------------
    // STEP 6: Atomic POSIX Replacement + SQLite Transaction (with Rollback)
    // -------------------------------------------------------------------------
    if track_batch_ui {
        update_stage("committing", 100.0).await;
    }

    let new_filename = format!("{}.{}", source_stem, target_ext);
    let mut dest_path = parent_dir.join(&new_filename);
    let same_path = dest_path == source_path;

    if !same_path && dest_path.exists() {
        // Avoid silently overwriting an unrelated existing file
        let mut suffix = 1u32;
        while dest_path.exists() {
            dest_path = parent_dir.join(format!("{}_opt{}.{}", source_stem, suffix, target_ext));
            suffix += 1;
        }
    }
    let final_filename = dest_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&new_filename)
        .to_string();

    let bak_path = PathBuf::from(format!("{}.romvault_bak", source_path.display()));
    journal_update_stage(
        pool,
        run_id,
        &candidate.item_key,
        "committing",
        Some(&dest_path),
        if same_path { Some(&bak_path) } else { None },
        Some(&tmp_dir),
    );

    if same_path {
        fs::rename(&source_path, &bak_path).map_err(|e| {
            cleanup_tmp(&tmp_dir);
            if is_enospc(&e) {
                anyhow!("ENOSPC — Espace disque insuffisant avant remplacement : {}", e)
            } else {
                anyhow!("Échec sauvegarde temporaire avant remplacement : {}", e)
            }
        })?;
        if let Err(e) = fs::rename(&out_path, &dest_path) {
            let _ = fs::rename(&bak_path, &source_path);
            cleanup_tmp(&tmp_dir);
            if is_enospc(&e) {
                return Err(anyhow!("ENOSPC — Espace disque insuffisant lors du rename atomique : {}", e));
            }
            return Err(anyhow!("Échec rename atomique : {}", e));
        }
    } else if let Err(e) = fs::rename(&out_path, &dest_path) {
        cleanup_tmp(&tmp_dir);
        if is_enospc(&e) {
            return Err(anyhow!("ENOSPC — Espace disque insuffisant lors du déplacement final : {}", e));
        }
        return Err(anyhow!("Échec déplacement vers destination finale : {}", e));
    }

    // Recompute hashes & fingerprint on the new file
    let dp_clone = dest_path.clone();
    let (new_hashes, new_fp) = tokio::task::spawn_blocking(move || {
        let hashes = compute_file_hashes(&dp_clone).ok();
        let fp = compute_content_fingerprint(&dp_clone, hashes.as_ref());
        (hashes, fp)
    })
    .await
    .unwrap_or((None, None));

    let now = Utc::now().to_rfc3339();
    let dest_path_str = dest_path.to_string_lossy().to_string();
    let saved_non_neg = saved_bytes.max(0);

    let db_res: Result<()> = (|| {
        let mut conn = pool.get()?;
        let tx = conn.transaction()?;

        if candidate.target_kind == "game" {
            // Merge any scraped metadata & extras from companion .bin rows before deleting them
            for comp in &companions {
                let comp_str = comp.to_string_lossy().to_string();
                if let Ok(comp_id) = tx.query_row(
                    "SELECT id FROM games WHERE file_path = ?1 AND id != ?2",
                    params![comp_str, candidate.id],
                    |r| r.get::<_, i64>(0),
                ) {
                    let _ = tx.execute(
                        "UPDATE games
                         SET description = COALESCE(description, (SELECT description FROM games WHERE id = ?1)),
                             release_date = COALESCE(release_date, (SELECT release_date FROM games WHERE id = ?1)),
                             developer = COALESCE(developer, (SELECT developer FROM games WHERE id = ?1)),
                             publisher = COALESCE(publisher, (SELECT publisher FROM games WHERE id = ?1)),
                             genre = COALESCE(genre, (SELECT genre FROM games WHERE id = ?1)),
                             box_art_url = COALESCE(box_art_url, (SELECT box_art_url FROM games WHERE id = ?1)),
                             screenshot_url = COALESCE(screenshot_url, (SELECT screenshot_url FROM games WHERE id = ?1)),
                             fanart_url = COALESCE(fanart_url, (SELECT fanart_url FROM games WHERE id = ?1)),
                             wheel_url = COALESCE(wheel_url, (SELECT wheel_url FROM games WHERE id = ?1)),
                             screenscraper_id = COALESCE(screenscraper_id, (SELECT screenscraper_id FROM games WHERE id = ?1)),
                             ra_game_id = COALESCE(ra_game_id, (SELECT ra_game_id FROM games WHERE id = ?1))
                         WHERE id = ?2",
                        params![comp_id, candidate.id],
                    );
                    let _ = tx.execute(
                        "UPDATE game_extras SET game_id = ?1 WHERE game_id = ?2",
                        params![candidate.id, comp_id],
                    );
                    let _ = tx.execute("DELETE FROM games WHERE id = ?1", params![comp_id]);
                }
            }

            tx.execute(
                "UPDATE games
                 SET filename = ?1,
                     file_path = ?2,
                     file_size = ?3,
                     crc32 = COALESCE(?4, crc32),
                     md5 = COALESCE(?5, md5),
                     sha1 = COALESCE(?6, sha1),
                     content_fingerprint = COALESCE(?7, content_fingerprint),
                     inner_size = COALESCE(?8, inner_size),
                     inner_md5 = COALESCE(inner_md5, ?9),
                     compression_status = 'optimal',
                     compression_profile = ?10,
                     compression_checked_size = ?11,
                     compression_saved_bytes = compression_saved_bytes + ?12,
                     compression_checked_at = ?13,
                     updated_at = ?13
                 WHERE id = ?14",
                params![
                    final_filename,
                    dest_path_str,
                    new_size,
                    new_hashes.as_ref().map(|h| h.crc32.clone()),
                    new_hashes.as_ref().and_then(|h| if h.md5.is_empty() { None } else { Some(h.md5.clone()) }),
                    new_hashes.as_ref().and_then(|h| if h.sha1.is_empty() { None } else { Some(h.sha1.clone()) }),
                    new_fp.as_ref().map(|f| f.fingerprint.clone()),
                    new_fp.as_ref().map(|f| f.inner_size),
                    preserved_inner_md5,
                    effective_profile,
                    new_size,
                    saved_non_neg,
                    now,
                    candidate.id,
                ],
            )?;
        } else {
            tx.execute(
                "UPDATE game_extras
                 SET filename = ?1,
                     file_path = ?2,
                     file_size = ?3,
                     crc32 = COALESCE(?4, crc32),
                     content_fingerprint = COALESCE(?5, content_fingerprint),
                     inner_size = COALESCE(?6, inner_size),
                     compression_status = 'optimal',
                     compression_profile = ?7,
                     compression_checked_size = ?8,
                     compression_saved_bytes = compression_saved_bytes + ?9,
                     compression_checked_at = ?10
                 WHERE id = ?11",
                params![
                    final_filename,
                    dest_path_str,
                    new_size,
                    new_hashes.as_ref().map(|h| h.crc32.clone()),
                    new_fp.as_ref().map(|f| f.fingerprint.clone()),
                    new_fp.as_ref().map(|f| f.inner_size),
                    effective_profile,
                    new_size,
                    saved_non_neg,
                    now,
                    candidate.id,
                ],
            )?;
        }

        let _ = tx.execute(
            "UPDATE compression_journal
             SET stage = 'committed', target_path = ?1, updated_at = ?2
             WHERE run_id = ?3 AND item_key = ?4",
            params![dest_path_str, now, run_id, candidate.item_key],
        );

        tx.commit()?;
        Ok(())
    })();

    if let Err(e) = db_res {
        // Automatic filesystem rollback on SQLite error!
        if same_path {
            let _ = fs::remove_file(&dest_path);
            let _ = fs::rename(&bak_path, &source_path);
        } else {
            let _ = fs::remove_file(&dest_path);
        }
        cleanup_tmp(&tmp_dir);
        return Err(anyhow!("Erreur SQLite (rollback effectué) : {}", e));
    }

    // -------------------------------------------------------------------------
    // STEP 7: Delete Original / Backup + Update .m3u + Clean Temp + Invalidate Cache
    // -------------------------------------------------------------------------
    if same_path {
        let _ = fs::remove_file(&bak_path);
    } else {
        let _ = fs::remove_file(&source_path);
        for comp in &companions {
            let _ = fs::remove_file(comp);
        }
    }

    let m3u_updated = if !same_path {
        update_m3u_playlists(parent_dir, &old_filename, &final_filename).unwrap_or(0)
    } else {
        0
    };

    cleanup_tmp(&tmp_dir);
    invalidate_storage_cache();

    Ok(SingleItemOutcome::Compressed {
        old_filename,
        new_filename: final_filename,
        source_size,
        new_size,
        saved_bytes,
        m3u_updated,
    })
}

// ============================================================================
// 6. Compression Batch REST Handlers
// ============================================================================

pub async fn get_compression_status(_auth: AuthUser) -> impl IntoResponse {
    let mut guard = compress_batch_state().lock().await;
    guard.recovery = current_recovery_info();
    Json(guard.clone())
}

pub async fn start_compression_batch(
    admin: AdminUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<StartCompressionRequest>,
) -> impl IntoResponse {
    // Reject if a batch is already active or previous worker is still winding down
    {
        let guard = compress_batch_state().lock().await;
        if guard.status == "running"
            || guard.status == "paused"
            || WORKER_ACTIVE.load(Ordering::SeqCst)
        {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Une compression groupée est déjà en cours. Mettez-la en pause ou annulez-la d'abord."
                })),
            )
                .into_response();
        }
    }

    let pool = state.db.clone();
    let data_dir = state.config.data_dir.clone();
    let roms_dir = get_settings(&state.db, &state.config.jwt_secret)
        .map(|s| PathBuf::from(s.roms_dir))
        .unwrap_or_else(|_| state.config.default_roms_dir.clone());

    let system_filter = req
        .system_id
        .clone()
        .filter(|s| !s.is_empty() && s != "all");
    let analysis_opts = AnalysisOptions {
        system_filter: system_filter.clone(),
        include_deflate_recompress: req.include_deflate_recompress,
        include_arcade_recompress: req.include_arcade_recompress,
        include_vita_vpk: req.include_vita_vpk,
        force_recheck: false,
    };

    let item_keys_set: Option<HashSet<String>> = {
        let mut set = HashSet::new();
        let mut has_explicit = false;
        if let Some(ref keys) = req.item_keys {
            if !keys.is_empty() {
                has_explicit = true;
                for k in keys {
                    set.insert(k.clone());
                }
            }
        }
        if let Some(ref gids) = req.game_ids {
            if !gids.is_empty() {
                has_explicit = true;
                for id in gids {
                    set.insert(format!("game:{}", id));
                }
            }
        }
        if let Some(ref eids) = req.extra_ids {
            if !eids.is_empty() {
                has_explicit = true;
                for id in eids {
                    set.insert(format!("extra:{}", id));
                }
            }
        }
        if has_explicit {
            Some(set)
        } else {
            None
        }
    };

    let (targets, tools) = match tokio::task::spawn_blocking(move || -> Result<_> {
        let tools = detect_available_tools(&data_dir, false);
        let conn = pool.get()?;
        let all = analyze_library_candidates(&conn, &tools, &analysis_opts);
        let mut selected: Vec<CompressionCandidate> = all
            .into_iter()
            .filter(|c| c.status == "optimizable")
            .filter(|c| {
                item_keys_set
                    .as_ref()
                    .map(|set| set.contains(&c.item_key))
                    .unwrap_or(true)
            })
            .collect();
        // Process largest savings first to maximize freed disk space early
        selected.sort_by(|a, b| b.estimated_savings_bytes.cmp(&a.estimated_savings_bytes));
        Ok((selected, tools))
    })
    .await
    {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    if targets.is_empty() {
        return Json(serde_json::json!({
            "ok": true,
            "queued": 0,
            "message": "Aucun fichier optimisable correspondant à lancer."
        }))
        .into_response();
    }

    let run_id = uuid::Uuid::new_v4().to_string();
    let total = targets.len();
    let total_source_bytes: i64 = targets.iter().map(|c| c.source_size).sum();
    let cpu_cfg = resolve_cpu_profile_from_env(req.cpu_profile.as_deref());

    let run_opts = CompressionRunOptions {
        rvz_max_compression: req.rvz_max_compression,
        min_savings_pct: req.min_savings_pct,
        min_savings_bytes: req.min_savings_bytes,
        allow_format_conversion_even_if_small_gain: req.allow_format_conversion_even_if_small_gain,
        safety_margin_bytes: DEFAULT_SAFETY_MARGIN_BYTES,
        cpu_profile: cpu_cfg.profile.clone(),
        include_deflate_recompress: req.include_deflate_recompress,
        include_arcade_recompress: req.include_arcade_recompress,
        include_vita_vpk: req.include_vita_vpk,
    };

    if let Ok(mut guard) = LAST_RUN_OPTIONS
        .get_or_init(|| StdMutex::new(CompressionRunOptions::default()))
        .lock()
    {
        *guard = run_opts.clone();
    }

    let cancel_token = Arc::new(AtomicBool::new(false));
    let worker_guard = {
        let mut guard = compress_batch_state().lock().await;
        if guard.status == "running"
            || guard.status == "paused"
            || WORKER_ACTIVE
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Une compression groupée est déjà en cours ou en cours d'arrêt."
                })),
            )
                .into_response();
        }
        let wg = WorkerActiveGuard;

        // Persist batch journal in SQLite before spawning so a hard crash is 100% recoverable
        journal_insert_batch(&state.db, &run_id, &targets, &run_opts);

        set_active_cancel_token(cancel_token.clone());
        COMPRESS_PAUSE_FLAG.store(false, Ordering::SeqCst);
        ACTIVE_CHILD_PID.store(0, Ordering::SeqCst);

        *guard = CompressionBatchState {
            run_id: Some(run_id.clone()),
            status: "running".to_string(),
            system_filter: system_filter.clone(),
            cpu_profile: cpu_cfg.profile.clone(),
            max_threads: cpu_cfg.max_threads,
            total,
            processed: 0,
            succeeded: 0,
            skipped: 0,
            failed: 0,
            total_source_bytes,
            processed_source_bytes: 0,
            total_saved_bytes: 0,
            current_item: None,
            started_at: Some(Utc::now().to_rfc3339()),
            finished_at: None,
            eta_seconds: None,
            recent_items: Vec::new(),
            errors: Vec::new(),
            recovery: current_recovery_info(),
            cancel_token: cancel_token.clone(),
        };
        wg
    };

    log_event(
        &state.db,
        Some(admin.0.id),
        &admin.0.username,
        "compression_batch_start",
        "storage",
        Some("library"),
        system_filter.as_deref(),
        system_filter.as_deref().or(Some("Toutes les consoles")),
        Some(&format!(
            "{} fichier(s), {} octets source, profil={} ({} threads)",
            total, total_source_bytes, cpu_cfg.profile, cpu_cfg.max_threads
        )),
    );

    spawn_compression_worker(
        state,
        roms_dir,
        targets,
        tools,
        run_opts,
        run_id,
        admin.0.id,
        admin.0.username,
        cancel_token,
        worker_guard,
    );

    let snapshot = compress_batch_state().lock().await.clone();
    Json(serde_json::json!({
        "ok": true,
        "queued": total,
        "state": snapshot
    }))
    .into_response()
}

pub async fn toggle_pause_compression(_admin: AdminUser) -> impl IntoResponse {
    let mut guard = compress_batch_state().lock().await;
    if guard.status == "running" {
        COMPRESS_PAUSE_FLAG.store(true, Ordering::SeqCst);
        guard.status = "paused".to_string();
    } else if guard.status == "paused" {
        COMPRESS_PAUSE_FLAG.store(false, Ordering::SeqCst);
        guard.status = "running".to_string();
    }
    guard.recovery = current_recovery_info();
    Json(guard.clone()).into_response()
}

pub async fn cancel_compression_batch(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    cancel_active_token();
    COMPRESS_PAUSE_FLAG.store(false, Ordering::SeqCst);
    kill_active_child();

    let mut guard = compress_batch_state().lock().await;
    guard.cancel_token.store(true, Ordering::SeqCst);
    if let Some(ref rid) = guard.run_id {
        journal_mark_cancelled(&state.db, rid);
    }
    if guard.status == "running" || guard.status == "paused" {
        guard.status = "cancelled".to_string();
        guard.finished_at = Some(Utc::now().to_rfc3339());
        guard.current_item = None;
        guard.eta_seconds = None;
    }
    guard.recovery = current_recovery_info();
    Json(guard.clone()).into_response()
}

pub async fn retry_compression_errors(
    admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let error_keys: Vec<String> = {
        let guard = compress_batch_state().lock().await;
        if guard.status == "running" || guard.status == "paused" {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "error": "Une compression est déjà en cours." })),
            )
                .into_response();
        }
        guard.errors.iter().map(|e| e.item_key.clone()).collect()
    };

    if error_keys.is_empty() {
        return Json(serde_json::json!({
            "ok": true,
            "queued": 0,
            "message": "Aucune erreur à relancer."
        }))
        .into_response();
    }

    let prev = LAST_RUN_OPTIONS
        .get_or_init(|| StdMutex::new(CompressionRunOptions::default()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();

    start_compression_batch(
        admin,
        State(state),
        Json(StartCompressionRequest {
            system_id: None,
            item_keys: Some(error_keys),
            game_ids: None,
            extra_ids: None,
            cpu_profile: Some(prev.cpu_profile),
            include_deflate_recompress: true,
            include_arcade_recompress: true,
            include_vita_vpk: true,
            rvz_max_compression: prev.rvz_max_compression,
            min_savings_pct: prev.min_savings_pct,
            min_savings_bytes: prev.min_savings_bytes,
            allow_format_conversion_even_if_small_gain: prev
                .allow_format_conversion_even_if_small_gain,
        }),
    )
    .await
    .into_response()
}

pub async fn resume_interrupted_compression(
    admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    {
        let guard = compress_batch_state().lock().await;
        if guard.status == "running" || guard.status == "paused" {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Une compression groupée est déjà en cours."
                })),
            )
                .into_response();
        }
    }

    let pool = state.db.clone();
    let loaded = tokio::task::spawn_blocking(move || -> Result<Option<(String, Vec<String>, CompressionRunOptions)>> {
        let conn = pool.get()?;
        let latest_run: Option<String> = conn
            .query_row(
                "SELECT run_id FROM compression_journal
                 WHERE stage = 'interrupted'
                 GROUP BY run_id
                 ORDER BY MAX(updated_at) DESC
                 LIMIT 1",
                [],
                |r| r.get(0),
            )
            .ok();
        let Some(run_id) = latest_run else {
            return Ok(None);
        };

        let mut stmt = conn.prepare(
            "SELECT item_key, options_json
             FROM compression_journal
             WHERE run_id = ?1 AND stage = 'interrupted'
             ORDER BY id ASC",
        )?;
        let rows: Vec<(String, String)> = stmt
            .query_map(params![run_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();

        if rows.is_empty() {
            return Ok(None);
        }

        let saved_opts: CompressionRunOptions = rows
            .first()
            .and_then(|(_, j)| serde_json::from_str::<CompressionRunOptions>(j).ok())
            .unwrap_or_default();
        let keys: Vec<String> = rows.into_iter().map(|(k, _)| k).collect();

        let now = Utc::now().to_rfc3339();
        let _ = conn.execute(
            "UPDATE compression_journal
             SET stage = 'resumed', updated_at = ?1
             WHERE run_id = ?2 AND stage = 'interrupted'",
            params![now, run_id],
        );

        Ok(Some((run_id, keys, saved_opts)))
    })
    .await;

    let Some((_prev_run_id, keys, saved_opts)) = (match loaded {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    }) else {
        set_recovery_info(None);
        {
            let mut guard = compress_batch_state().lock().await;
            guard.recovery = None;
        }
        return Json(serde_json::json!({
            "ok": true,
            "queued": 0,
            "message": "Aucun lot interrompu à reprendre."
        }))
        .into_response();
    };

    // Clear recovery banner now that the user resumed the batch
    set_recovery_info(None);
    {
        let mut guard = compress_batch_state().lock().await;
        guard.recovery = None;
    }

    start_compression_batch(
        admin,
        State(state),
        Json(StartCompressionRequest {
            system_id: None,
            item_keys: Some(keys),
            game_ids: None,
            extra_ids: None,
            cpu_profile: Some(saved_opts.cpu_profile),
            include_deflate_recompress: saved_opts.include_deflate_recompress,
            include_arcade_recompress: saved_opts.include_arcade_recompress,
            include_vita_vpk: saved_opts.include_vita_vpk,
            rvz_max_compression: saved_opts.rvz_max_compression,
            min_savings_pct: saved_opts.min_savings_pct,
            min_savings_bytes: saved_opts.min_savings_bytes,
            allow_format_conversion_even_if_small_gain: saved_opts
                .allow_format_conversion_even_if_small_gain,
        }),
    )
    .await
    .into_response()
}

pub async fn dismiss_compression_recovery(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    if let Ok(conn) = state.db.get() {
        let now = Utc::now().to_rfc3339();
        let _ = conn.execute(
            "UPDATE compression_journal
             SET stage = 'dismissed', updated_at = ?1
             WHERE stage = 'interrupted'",
            params![now],
        );
    }
    set_recovery_info(None);
    let mut guard = compress_batch_state().lock().await;
    guard.recovery = None;
    Json(guard.clone())
}

pub async fn dismiss_compression_batch(_admin: AdminUser) -> impl IntoResponse {
    let mut guard = compress_batch_state().lock().await;
    if guard.status != "running" && guard.status != "paused" {
        *guard = CompressionBatchState::default();
    }
    guard.recovery = current_recovery_info();
    Json(guard.clone())
}

#[allow(clippy::too_many_arguments)]
fn spawn_compression_worker(
    state: Arc<AppState>,
    roms_dir: PathBuf,
    targets: Vec<CompressionCandidate>,
    tools: CompressionToolsStatus,
    run_opts: CompressionRunOptions,
    run_id: String,
    user_id: i64,
    username: String,
    cancel_token: Arc<AtomicBool>,
    worker_guard: WorkerActiveGuard,
) {
    tokio::spawn(async move {
        let _worker_guard = worker_guard;
        let data_dir = state.config.data_dir.clone();
        let total_source_bytes: i64 = targets.iter().map(|t| t.source_size).sum();
        let start_instant = Instant::now();

        for (idx, cand) in targets.into_iter().enumerate() {
            // Short cooperative pause between files so NAS I/O and web UI always breathe
            if idx > 0 && !cancel_token.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(INTER_FILE_COOPERATIVE_PAUSE_MS)).await;
            }

            while COMPRESS_PAUSE_FLAG.load(Ordering::SeqCst)
                && !cancel_token.load(Ordering::SeqCst)
            {
                tokio::time::sleep(Duration::from_millis(350)).await;
            }
            if cancel_token.load(Ordering::SeqCst) {
                break;
            }

            {
                let mut guard = compress_batch_state().lock().await;
                guard.current_item = Some(CompressionCurrentItem {
                    item_key: cand.item_key.clone(),
                    target_kind: cand.target_kind.clone(),
                    id: cand.id,
                    game_id: cand.game_id,
                    title: cand.title.clone(),
                    system_id: cand.system_id.clone(),
                    filename: cand.filename.clone(),
                    source_size: cand.source_size,
                    target_format: cand.target_format.clone(),
                    stage: "checking".to_string(),
                    progress_pct: 0.0,
                });
            }

            let res = compress_single_candidate(
                &state.db,
                &roms_dir,
                &data_dir,
                &cand,
                &tools,
                &run_opts,
                &run_id,
                true,
                &cancel_token,
            )
            .await;

            if cancel_token.load(Ordering::SeqCst) {
                break;
            }

            let now_str = Utc::now().to_rfc3339();
            let mut auto_paused_disk_full = false;
            let item_log = match res {
                Ok(SingleItemOutcome::Compressed {
                    old_filename,
                    new_filename,
                    source_size,
                    new_size,
                    saved_bytes,
                    m3u_updated,
                }) => {
                    journal_finish_item(&state.db, &run_id, &cand.item_key, "completed", None, None);
                    let msg = if m3u_updated > 0 {
                        format!(
                            "Converti en {} ({} playlist(s) .m3u mise(s) à jour)",
                            new_filename, m3u_updated
                        )
                    } else if old_filename == new_filename {
                        "Recompressé avec succès".to_string()
                    } else {
                        format!("Converti en {}", new_filename)
                    };
                    CompressionItemLog {
                        item_key: cand.item_key.clone(),
                        target_kind: cand.target_kind.clone(),
                        id: cand.id,
                        game_id: cand.game_id,
                        title: cand.title.clone(),
                        system_id: cand.system_id.clone(),
                        old_filename,
                        new_filename: Some(new_filename),
                        status: "ok".to_string(),
                        error_category: None,
                        source_size,
                        new_size: Some(new_size),
                        saved_bytes: saved_bytes.max(0),
                        message: msg,
                        timestamp: now_str,
                    }
                }
                Ok(SingleItemOutcome::SkippedNoGain {
                    old_filename,
                    source_size,
                    candidate_size,
                    reason,
                }) => {
                    journal_finish_item(
                        &state.db,
                        &run_id,
                        &cand.item_key,
                        "skipped",
                        None,
                        Some(&reason),
                    );
                    CompressionItemLog {
                        item_key: cand.item_key.clone(),
                        target_kind: cand.target_kind.clone(),
                        id: cand.id,
                        game_id: cand.game_id,
                        title: cand.title.clone(),
                        system_id: cand.system_id.clone(),
                        old_filename,
                        new_filename: None,
                        status: "skipped_no_gain".to_string(),
                        error_category: None,
                        source_size,
                        new_size: Some(candidate_size),
                        saved_bytes: 0,
                        message: reason,
                        timestamp: now_str,
                    }
                }
                Err(e) => {
                    let raw_msg = e.to_string();
                    let category = classify_compression_error(&raw_msg);
                    let display_msg = if category == "disk_full" {
                        auto_paused_disk_full = true;
                        format!(
                            "Espace disque insuffisant — lot mis en pause automatiquement pour protéger le NAS ({})",
                            raw_msg
                        )
                    } else {
                        raw_msg
                    };
                    journal_finish_item(
                        &state.db,
                        &run_id,
                        &cand.item_key,
                        "failed",
                        Some(category),
                        Some(&display_msg),
                    );
                    warn!(
                        "Compression error [{}] for {} ({}): {}",
                        category, cand.item_key, cand.title, display_msg
                    );
                    CompressionItemLog {
                        item_key: cand.item_key.clone(),
                        target_kind: cand.target_kind.clone(),
                        id: cand.id,
                        game_id: cand.game_id,
                        title: cand.title.clone(),
                        system_id: cand.system_id.clone(),
                        old_filename: cand.filename.clone(),
                        new_filename: None,
                        status: "error".to_string(),
                        error_category: Some(category.to_string()),
                        source_size: cand.source_size,
                        new_size: None,
                        saved_bytes: 0,
                        message: display_msg,
                        timestamp: now_str,
                    }
                }
            };

            let mut guard = compress_batch_state().lock().await;
            guard.processed += 1;
            guard.processed_source_bytes += cand.source_size;
            match item_log.status.as_str() {
                "ok" => {
                    guard.succeeded += 1;
                    guard.total_saved_bytes += item_log.saved_bytes;
                }
                "skipped_no_gain" => {
                    guard.skipped += 1;
                }
                _ => {
                    guard.failed += 1;
                    guard.errors.push(item_log.clone());
                }
            }

            if auto_paused_disk_full {
                COMPRESS_PAUSE_FLAG.store(true, Ordering::SeqCst);
                guard.status = "paused".to_string();
                guard.current_item = None;
            }

            guard.recent_items.insert(0, item_log);
            if guard.recent_items.len() > 100 {
                guard.recent_items.truncate(100);
            }

            // Byte-weighted ETA calculation
            let remaining_bytes = total_source_bytes.saturating_sub(guard.processed_source_bytes);
            if guard.processed_source_bytes > 0 && remaining_bytes > 0 {
                let elapsed = start_instant.elapsed().as_secs_f64();
                let bytes_per_sec = (guard.processed_source_bytes as f64 / elapsed.max(0.1)).max(1.0);
                guard.eta_seconds = Some((remaining_bytes as f64 / bytes_per_sec).ceil() as u64);
            } else {
                guard.eta_seconds = Some(0);
            }
        }

        // Remove empty run tmp folder
        let run_tmp = roms_dir.join(".romvault_tmp").join(&run_id);
        let _ = fs::remove_dir_all(&run_tmp);
        invalidate_storage_cache();

        let cancelled = cancel_token.load(Ordering::SeqCst);
        if cancelled {
            journal_mark_cancelled(&state.db, &run_id);
        }
        let (succeeded, skipped, failed, total_saved) = {
            let mut guard = compress_batch_state().lock().await;
            guard.status = if cancelled {
                "cancelled".to_string()
            } else {
                "completed".to_string()
            };
            guard.finished_at = Some(Utc::now().to_rfc3339());
            guard.current_item = None;
            guard.eta_seconds = None;
            guard.recovery = current_recovery_info();
            (
                guard.succeeded,
                guard.skipped,
                guard.failed,
                guard.total_saved_bytes,
            )
        };

        log_event(
            &state.db,
            Some(user_id),
            &username,
            if cancelled {
                "compression_batch_cancelled"
            } else {
                "compression_batch_complete"
            },
            "storage",
            Some("library"),
            None,
            Some("Compression groupée"),
            Some(&format!(
                "réussis={}, ignorés={}, erreurs={}, économisés={} octets",
                succeeded, skipped, failed, total_saved
            )),
        );
        info!(
            "Compression batch finished (cancelled={}): ok={}, skipped={}, err={}, saved={} bytes",
            cancelled, succeeded, skipped, failed, total_saved
        );
    });
}

// ============================================================================
// 7. Comprehensive Unit & Integration Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_pool;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("romvault_comp_{}_{}", tag, uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn create_zip_with_opts(zip_path: &Path, entry_name: &str, payload: &[u8], opts: SimpleFileOptions) {
        let f = File::create(zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file(entry_name, opts).unwrap();
        zw.write_all(payload).unwrap();
        zw.finish().unwrap();
    }

    #[test]
    fn test_zip_central_directory_inspection_store_normal_max() {
        let dir = make_temp_test_dir("zip_cd");
        let payload = b"SUPER MARIO WORLD SNES ROM DATA ".repeat(1000); // 32 KiB highly compressible

        // 1. Store (uncompressed)
        let store_zip = dir.join("store.zip");
        create_zip_with_opts(
            &store_zip,
            "smw.sfc",
            &payload,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        );
        let z_store = inspect_zip_fast(&store_zip).unwrap();
        assert_eq!(z_store.kind, ZipInspectionKind::Stored);
        assert_eq!(z_store.entry_count, 1);
        assert_eq!(z_store.total_uncompressed_bytes, payload.len() as u64);

        // 2. Deflate Normal (level 6 -> flags bits 1-2 = 0b00)
        let normal_zip = dir.join("normal.zip");
        create_zip_with_opts(
            &normal_zip,
            "smw.sfc",
            &payload,
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(6)),
        );
        let z_normal = inspect_zip_fast(&normal_zip).unwrap();
        assert_eq!(z_normal.kind, ZipInspectionKind::DeflateSuboptimal);
        assert_eq!(z_normal.deflate_level_bits, 0);

        // 3. Deflate Max (explicitly patch LFH general_purpose_bit_flag to 0x0002 Maximum as info-zip -9 does)
        let max_zip = dir.join("max.zip");
        fs::copy(&normal_zip, &max_zip).unwrap();
        {
            let mut raw = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&max_zip)
                .unwrap();
            raw.seek(SeekFrom::Start(6)).unwrap();
            raw.write_all(&0x0002u16.to_le_bytes()).unwrap();
        }
        let z_max = inspect_zip_fast(&max_zip).unwrap();
        assert_eq!(z_max.kind, ZipInspectionKind::DeflateMax);
        assert_eq!(z_max.deflate_level_bits, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_optical_cue_parser_and_atomic_m3u_rewrite() {
        let dir = make_temp_test_dir("cue_m3u");
        let bin1 = dir.join("FF7 (Disc 1) (Track 1).bin");
        let bin2 = dir.join("FF7 (Disc 1) (Track 2).bin");
        let cue1 = dir.join("FF7 (Disc 1).cue");
        let cue2 = dir.join("FF7 (Disc 2).cue");
        let m3u = dir.join("FF7.m3u");

        fs::write(&bin1, vec![0xAA; 1024]).unwrap();
        fs::write(&bin2, vec![0xBB; 2048]).unwrap();
        fs::write(
            &cue1,
            "FILE \"FF7 (Disc 1) (Track 1).bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\nFILE \"FF7 (Disc 1) (Track 2).bin\" BINARY\n  TRACK 02 AUDIO\n    INDEX 01 00:00:00\n",
        )
        .unwrap();
        fs::write(&cue2, "").unwrap();
        fs::write(&m3u, "FF7 (Disc 1).cue\nFF7 (Disc 2).cue\n").unwrap();

        let comps = parse_optical_companions(&cue1);
        assert_eq!(comps.len(), 2);
        assert!(comps.contains(&bin1));
        assert!(comps.contains(&bin2));

        let updated = update_m3u_playlists(&dir, "FF7 (Disc 1).cue", "FF7 (Disc 1).chd").unwrap();
        assert_eq!(updated, 1);
        let new_m3u = fs::read_to_string(&m3u).unwrap();
        assert_eq!(new_m3u, "FF7 (Disc 1).chd\nFF7 (Disc 2).cue\n");

        // Ensure no leftover .romvault_tmp file
        assert!(!dir.join("FF7.m3u.romvault_tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_graceful_degradation_when_tool_missing() {
        let dir = make_temp_test_dir("missing_tool");
        let db_path = dir.join("test.db");
        let roms_dir = dir.join("roms");
        fs::create_dir_all(roms_dir.join("psx")).unwrap();
        let iso_path = roms_dir.join("psx").join("Crash.iso");
        fs::write(&iso_path, vec![0x42; 65_536]).unwrap();

        let pool = init_pool(&db_path, &roms_dir.to_string_lossy()).unwrap();
        {
            let conn = pool.get().unwrap();
            let now = Utc::now().to_rfc3339();
            conn.execute(
                "INSERT INTO games (system_id, filename, file_path, file_size, title, created_at, updated_at)
                 VALUES ('psx', 'Crash.iso', ?1, 65536, 'Crash Bandicoot', ?2, ?2)",
                params![iso_path.to_string_lossy().to_string(), now],
            )
            .unwrap();
        }

        let no_chdman_tools = CompressionToolsStatus {
            sevenzip: ToolStatus {
                available: true,
                binary_path: Some("7z".to_string()),
                version: Some("7-Zip".to_string()),
            },
            chdman: ChdmanToolStatus {
                available: false,
                binary_path: None,
                version: None,
                supports_createdvd: false,
            },
            dolphin_tool: ToolStatus {
                available: false,
                binary_path: None,
                version: None,
            },
            nsz: NszToolStatus {
                available: false,
                binary_path: None,
                version: None,
                prod_keys_present: false,
                ready: false,
            },
        };

        let conn = pool.get().unwrap();
        let candidates =
            analyze_library_candidates(&conn, &no_chdman_tools, &AnalysisOptions::default());
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].status, "tool_missing");
        assert!(!candidates[0].tool_available);
        assert_eq!(candidates[0].tool_name, "chdman");

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_end_to_end_compression_pipeline_with_7z() {
        let dir = make_temp_test_dir("e2e_7z");
        let data_dir = dir.join("data");
        let roms_dir = dir.join("roms");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(roms_dir.join("snes")).unwrap();
        fs::create_dir_all(roms_dir.join("ps3")).unwrap();

        let tools = detect_available_tools_fresh(&data_dir);
        assert!(
            tools.sevenzip.available,
            "7z/7zz must be installed to run end-to-end compression test"
        );

        let db_path = data_dir.join("romvault.db");
        let pool = init_pool(&db_path, &roms_dir.to_string_lossy()).unwrap();
        let now = Utc::now().to_rfc3339();
        let run_opts = CompressionRunOptions {
            safety_margin_bytes: 1024 * 1024, // 1 MiB for tempfs test
            ..CompressionRunOptions::default()
        };

        // ---------------------------------------------------------------------
        // Case 1: Raw SNES ROM (.sfc) -> .zip Deflate Ultra
        // Verify fingerprint identity, inner_md5 & ra_game_id preservation, original deleted, status optimal
        // ---------------------------------------------------------------------
        let sfc_path = roms_dir.join("snes").join("Chrono Trigger.sfc");
        let sfc_payload = b"CHRONO TRIGGER SNES ROM PATTERN ".repeat(4000); // 128 KiB
        fs::write(&sfc_path, &sfc_payload).unwrap();
        let orig_hashes = compute_file_hashes(&sfc_path).unwrap();
        let orig_fp = compute_content_fingerprint(&sfc_path, Some(&orig_hashes)).unwrap();

        let game1_id: i64 = {
            let conn = pool.get().unwrap();
            conn.execute(
                "INSERT INTO games (
                    system_id, filename, file_path, file_size, crc32, md5, sha1,
                    content_fingerprint, inner_size, title, ra_game_id, ra_achievements_count, ra_points, ra_checked,
                    created_at, updated_at
                 ) VALUES (
                    'snes', 'Chrono Trigger.sfc', ?1, ?2, ?3, ?4, ?5,
                    ?6, ?7, 'Chrono Trigger', 146, 55, 400, 1, ?8, ?8
                 )",
                params![
                    sfc_path.to_string_lossy().to_string(),
                    sfc_payload.len() as i64,
                    orig_hashes.crc32,
                    orig_hashes.md5,
                    orig_hashes.sha1,
                    orig_fp.fingerprint,
                    orig_fp.inner_size,
                    now
                ],
            )
            .unwrap();
            conn.last_insert_rowid()
        };

        let cand1 = {
            let conn = pool.get().unwrap();
            analyze_library_candidates(&conn, &tools, &AnalysisOptions::default())
                .into_iter()
                .find(|c| c.id == game1_id)
                .expect("SNES raw ROM should be listed")
        };
        assert_eq!(cand1.status, "optimizable");
        assert_eq!(cand1.reason.as_deref(), Some("uncompressed_rom"));

        let res1 = compress_single_candidate(
            &pool,
            &roms_dir,
            &data_dir,
            &cand1,
            &tools,
            &run_opts,
            "test-run-1",
            false,
            &Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();

        match res1 {
            SingleItemOutcome::Compressed {
                new_filename,
                saved_bytes,
                ..
            } => {
                assert_eq!(new_filename, "Chrono Trigger.zip");
                assert!(saved_bytes > 100_000, "Expected huge savings on repetitive SNES ROM");
            }
            other => panic!("Expected Compressed, got {:?}", other),
        }

        assert!(!sfc_path.exists(), "Original .sfc should be removed after commit");
        let zip1_path = roms_dir.join("snes").join("Chrono Trigger.zip");
        assert!(zip1_path.is_file(), "Compressed .zip should exist");

        let new_fp1 = compute_content_fingerprint(&zip1_path, None).unwrap();
        assert_eq!(
            new_fp1.fingerprint, orig_fp.fingerprint,
            "Content fingerprint must match bit-for-bit"
        );

        {
            let conn = pool.get().unwrap();
            let row: (String, Option<String>, Option<i64>, Option<String>, Option<String>, i64) = conn
                .query_row(
                    "SELECT filename, inner_md5, ra_game_id, compression_status, compression_profile, compression_saved_bytes FROM games WHERE id = ?1",
                    params![game1_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .unwrap();
            assert_eq!(row.0, "Chrono Trigger.zip");
            assert_eq!(row.1.as_deref(), Some(orig_hashes.md5.as_str()));
            assert_eq!(row.2, Some(146), "ra_game_id must be preserved");
            assert_eq!(row.3.as_deref(), Some("optimal"));
            assert_eq!(row.4.as_deref(), Some("zip-ultra-v1"));
            assert!(row.5 > 0);
        }

        // Anti-loop check: game1 must now be reported optimal, never optimizable
        {
            let conn = pool.get().unwrap();
            let recheck = analyze_library_candidates(&conn, &tools, &AnalysisOptions::default())
                .into_iter()
                .find(|c| c.id == game1_id)
                .unwrap();
            assert_eq!(recheck.status, "optimal");
        }

        // ---------------------------------------------------------------------
        // Case 2: SNES .zip in Store mode -> atomically recompressed to .zip Ultra
        // ---------------------------------------------------------------------
        let store_zip_path = roms_dir.join("snes").join("Zelda ALTTP.zip");
        let zelda_payload = b"LINK TO THE PAST HYRULE ".repeat(4000);
        create_zip_with_opts(
            &store_zip_path,
            "Zelda ALTTP.sfc",
            &zelda_payload,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        );
        let store_size = fs::metadata(&store_zip_path).unwrap().len() as i64;
        let game2_id: i64 = {
            let conn = pool.get().unwrap();
            conn.execute(
                "INSERT INTO games (system_id, filename, file_path, file_size, title, created_at, updated_at)
                 VALUES ('snes', 'Zelda ALTTP.zip', ?1, ?2, 'Zelda ALTTP', ?3, ?3)",
                params![store_zip_path.to_string_lossy().to_string(), store_size, now],
            )
            .unwrap();
            conn.last_insert_rowid()
        };

        let cand2 = {
            let conn = pool.get().unwrap();
            analyze_library_candidates(&conn, &tools, &AnalysisOptions::default())
                .into_iter()
                .find(|c| c.id == game2_id)
                .unwrap()
        };
        assert_eq!(cand2.status, "optimizable");
        assert_eq!(cand2.reason.as_deref(), Some("zip_stored"));

        let res2 = compress_single_candidate(
            &pool,
            &roms_dir,
            &data_dir,
            &cand2,
            &tools,
            &run_opts,
            "test-run-2",
            false,
            &Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        match res2 {
            SingleItemOutcome::Compressed {
                old_filename,
                new_filename,
                saved_bytes,
                ..
            } => {
                assert_eq!(old_filename, "Zelda ALTTP.zip");
                assert_eq!(new_filename, "Zelda ALTTP.zip");
                assert!(saved_bytes > 50_000);
            }
            other => panic!("Expected Compressed for Store zip, got {:?}", other),
        }
        assert!(store_zip_path.is_file());
        assert!(
            !PathBuf::from(format!("{}.romvault_bak", store_zip_path.display())).exists(),
            "Backup file must be removed after commit"
        );

        // ---------------------------------------------------------------------
        // Case 3: Modern console (ps3) .zip -> converted to .7z LZMA2 Ultra, .zip deleted
        // ---------------------------------------------------------------------
        let ps3_zip_path = roms_dir.join("ps3").join("DemonSouls.zip");
        let ps3_payload = b"PS3_DISC.SFB DEMONS SOULS DATA ".repeat(8000); // ~248 KiB
        create_zip_with_opts(
            &ps3_zip_path,
            "DemonSouls.iso",
            &ps3_payload,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        );
        let ps3_size = fs::metadata(&ps3_zip_path).unwrap().len() as i64;
        let game3_id: i64 = {
            let conn = pool.get().unwrap();
            conn.execute(
                "INSERT INTO games (system_id, filename, file_path, file_size, title, created_at, updated_at)
                 VALUES ('ps3', 'DemonSouls.zip', ?1, ?2, 'Demon Souls', ?3, ?3)",
                params![ps3_zip_path.to_string_lossy().to_string(), ps3_size, now],
            )
            .unwrap();
            conn.last_insert_rowid()
        };

        let cand3 = {
            let conn = pool.get().unwrap();
            analyze_library_candidates(&conn, &tools, &AnalysisOptions::default())
                .into_iter()
                .find(|c| c.id == game3_id)
                .unwrap()
        };
        assert_eq!(cand3.status, "optimizable");
        assert_eq!(cand3.reason.as_deref(), Some("zip_wrong_format"));
        assert_eq!(cand3.target_format, ".7z");

        let res3 = compress_single_candidate(
            &pool,
            &roms_dir,
            &data_dir,
            &cand3,
            &tools,
            &run_opts,
            "test-run-3",
            false,
            &Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        match res3 {
            SingleItemOutcome::Compressed {
                new_filename,
                saved_bytes,
                ..
            } => {
                assert_eq!(new_filename, "DemonSouls.7z");
                assert!(saved_bytes > 100_000);
            }
            other => panic!("Expected Compressed to .7z, got {:?}", other),
        }
        assert!(!ps3_zip_path.exists(), "Original PS3 .zip must be deleted");
        assert!(roms_dir.join("ps3").join("DemonSouls.7z").is_file());

        // ---------------------------------------------------------------------
        // Case 4: Incompressible pseudo-random .zip -> rejected by gain threshold,
        // marked skipped_no_gain, original intact, anti-loop verified!
        // ---------------------------------------------------------------------
        let rand_zip_path = roms_dir.join("snes").join("RandomNoise.zip");
        let mut prng: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut random_bytes = vec![0u8; 65_536];
        for b in &mut random_bytes {
            prng ^= prng << 13;
            prng ^= prng >> 7;
            prng ^= prng << 17;
            *b = (prng & 0xFF) as u8;
        }
        create_zip_with_opts(
            &rand_zip_path,
            "noise.sfc",
            &random_bytes,
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(6)),
        );
        let rand_size = fs::metadata(&rand_zip_path).unwrap().len() as i64;
        let orig_rand_bytes = fs::read(&rand_zip_path).unwrap();

        let game4_id: i64 = {
            let conn = pool.get().unwrap();
            conn.execute(
                "INSERT INTO games (system_id, filename, file_path, file_size, title, created_at, updated_at)
                 VALUES ('snes', 'RandomNoise.zip', ?1, ?2, 'Random Noise', ?3, ?3)",
                params![rand_zip_path.to_string_lossy().to_string(), rand_size, now],
            )
            .unwrap();
            conn.last_insert_rowid()
        };

        let cand4 = {
            let conn = pool.get().unwrap();
            analyze_library_candidates(&conn, &tools, &AnalysisOptions::default())
                .into_iter()
                .find(|c| c.id == game4_id)
                .unwrap()
        };
        assert_eq!(cand4.status, "optimizable");

        let res4 = compress_single_candidate(
            &pool,
            &roms_dir,
            &data_dir,
            &cand4,
            &tools,
            &run_opts,
            "test-run-4",
            false,
            &Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        match res4 {
            SingleItemOutcome::SkippedNoGain { .. } => {}
            other => panic!("Expected SkippedNoGain on incompressible zip, got {:?}", other),
        }

        // Original file must remain byte-for-byte intact
        assert_eq!(fs::read(&rand_zip_path).unwrap(), orig_rand_bytes);

        // Anti-loop: re-analyzing must report skipped_no_gain, NOT optimizable
        {
            let conn = pool.get().unwrap();
            let recheck = analyze_library_candidates(&conn, &tools, &AnalysisOptions::default())
                .into_iter()
                .find(|c| c.id == game4_id)
                .unwrap();
            assert_eq!(recheck.status, "skipped_no_gain");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_arcade_vita_optical_companions_and_startup_recovery() {
        let dir = make_temp_test_dir("policies_recovery");
        let data_dir = dir.join("data");
        let roms_dir = dir.join("roms");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(roms_dir.join("mame")).unwrap();
        fs::create_dir_all(roms_dir.join("psvita")).unwrap();
        fs::create_dir_all(roms_dir.join("psx")).unwrap();

        let tools = CompressionToolsStatus {
            sevenzip: ToolStatus {
                available: true,
                binary_path: Some("7z".to_string()),
                version: Some("7-Zip".to_string()),
            },
            chdman: ChdmanToolStatus {
                available: true,
                binary_path: Some("chdman".to_string()),
                version: Some("0.276".to_string()),
                supports_createdvd: true,
            },
            dolphin_tool: ToolStatus {
                available: false,
                binary_path: None,
                version: None,
            },
            nsz: NszToolStatus {
                available: false,
                binary_path: None,
                version: None,
                prod_keys_present: false,
                ready: false,
            },
        };

        let payload = b"ARCADE AND VITA TEST PAYLOAD ".repeat(1000);

        // 1. MAME Deflate zip vs Store zip
        let mame_deflate = roms_dir.join("mame").join("mslug.zip");
        create_zip_with_opts(
            &mame_deflate,
            "mslug.rom",
            &payload,
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(6)),
        );
        let mame_store = roms_dir.join("mame").join("kof98.zip");
        create_zip_with_opts(
            &mame_store,
            "kof98.rom",
            &payload,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        );

        // 2. PS Vita .vpk vs .zip
        let vita_vpk = roms_dir.join("psvita").join("Persona4.vpk");
        fs::write(&vita_vpk, &payload).unwrap();
        let vita_zip = roms_dir.join("psvita").join("GravityRush.zip");
        create_zip_with_opts(
            &vita_zip,
            "GravityRush.vpk",
            &payload,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        );

        // 3. PSX .cue + .bin companion
        let psx_bin = roms_dir.join("psx").join("MGS.bin");
        let psx_cue = roms_dir.join("psx").join("MGS.cue");
        fs::write(&psx_bin, vec![0x11; 20_000]).unwrap();
        fs::write(&psx_cue, "FILE \"MGS.bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n").unwrap();

        let db_path = data_dir.join("romvault.db");
        let pool = init_pool(&db_path, &roms_dir.to_string_lossy()).unwrap();
        let now = Utc::now().to_rfc3339();
        {
            let conn = pool.get().unwrap();
            for (sys, fname, p) in [
                ("mame", "mslug.zip", &mame_deflate),
                ("mame", "kof98.zip", &mame_store),
                ("psvita", "Persona4.vpk", &vita_vpk),
                ("psvita", "GravityRush.zip", &vita_zip),
                ("psx", "MGS.cue", &psx_cue),
                ("psx", "MGS.bin", &psx_bin),
            ] {
                let sz = fs::metadata(p).unwrap().len() as i64;
                conn.execute(
                    "INSERT INTO games (system_id, filename, file_path, file_size, title, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?2, ?5, ?5)",
                    params![sys, fname, p.to_string_lossy().to_string(), sz, now],
                )
                .unwrap();
            }
        }

        let conn = pool.get().unwrap();
        // Default options: Arcade deflate skipped, Arcade store optimizable, Vita .vpk skipped, Vita .zip optimizable, MGS.bin collapsed into MGS.cue
        let defaults = analyze_library_candidates(&conn, &tools, &AnalysisOptions::default());
        assert_eq!(defaults.len(), 5, "MGS.bin must be collapsed under MGS.cue");
        assert!(defaults.iter().all(|c| c.filename != "MGS.bin"));

        let c_mslug = defaults.iter().find(|c| c.filename == "mslug.zip").unwrap();
        assert_eq!(c_mslug.status, "skipped");
        assert_eq!(c_mslug.reason.as_deref(), Some("arcade_protected"));

        let c_kof = defaults.iter().find(|c| c.filename == "kof98.zip").unwrap();
        assert_eq!(c_kof.status, "optimizable");
        assert_eq!(c_kof.reason.as_deref(), Some("zip_stored"));

        let c_vpk = defaults.iter().find(|c| c.filename == "Persona4.vpk").unwrap();
        assert_eq!(c_vpk.status, "skipped");
        assert_eq!(c_vpk.reason.as_deref(), Some("vita_vpk_default_skip"));

        let c_vzip = defaults.iter().find(|c| c.filename == "GravityRush.zip").unwrap();
        assert_eq!(c_vzip.status, "optimizable");
        assert_eq!(c_vzip.target_format, ".7z");

        let c_mgs = defaults.iter().find(|c| c.filename == "MGS.cue").unwrap();
        assert_eq!(c_mgs.status, "optimizable");
        assert_eq!(c_mgs.companion_files, vec!["MGS.bin".to_string()]);
        assert!(c_mgs.source_size >= 20_000);

        // Opt-in options: Arcade deflate and Vita .vpk become optimizable
        let opt_in = analyze_library_candidates(
            &conn,
            &tools,
            &AnalysisOptions {
                include_arcade_recompress: true,
                include_vita_vpk: true,
                ..AnalysisOptions::default()
            },
        );
        assert_eq!(
            opt_in.iter().find(|c| c.filename == "mslug.zip").unwrap().status,
            "optimizable"
        );
        assert_eq!(
            opt_in.iter().find(|c| c.filename == "Persona4.vpk").unwrap().status,
            "optimizable"
        );

        // Startup recovery: orphaned .romvault_bak restored & .romvault_tmp purged
        let tmp_leftover = roms_dir.join(".romvault_tmp").join("run-crash");
        fs::create_dir_all(&tmp_leftover).unwrap();
        fs::write(tmp_leftover.join("partial.zip"), b"partial").unwrap();
        let orphan_orig = roms_dir.join("mame").join("orphaned.zip");
        let orphan_bak = PathBuf::from(format!("{}.romvault_bak", orphan_orig.display()));
        fs::write(&orphan_bak, b"original-bytes").unwrap();

        let _ = cleanup_roms_compression_artifacts(&roms_dir);
        assert!(!roms_dir.join(".romvault_tmp").exists());
        assert!(!orphan_bak.exists());
        assert_eq!(fs::read(&orphan_orig).unwrap(), b"original-bytes");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cpu_profile_thread_calculation_and_caps() {
        // Eco: min(2, max(1, cpus / 4)), nice +19, idle I/O, 32m dict
        let eco_2 = resolve_cpu_profile(Some("eco"), 2, None);
        assert_eq!(eco_2.profile, "eco");
        assert_eq!(eco_2.max_threads, 1);
        assert_eq!(eco_2.nice_val, 19);
        assert!(eco_2.ionice_idle);
        assert_eq!(eco_2.lzma2_dict, "32m");

        let eco_16 = resolve_cpu_profile(Some("eco"), 16, None);
        assert_eq!(eco_16.max_threads, 2);

        // Balanced (default): (cpus / 2).clamp(1, 4), nice +19, idle I/O, 32m dict
        let bal_1 = resolve_cpu_profile(None, 1, None);
        assert_eq!(bal_1.profile, "balanced");
        assert_eq!(bal_1.max_threads, 1);
        assert_eq!(bal_1.nice_val, 19);
        assert!(bal_1.ionice_idle);
        assert_eq!(bal_1.lzma2_dict, "32m");

        let bal_6 = resolve_cpu_profile(Some("balanced"), 6, None);
        assert_eq!(bal_6.max_threads, 3);

        let bal_32 = resolve_cpu_profile(Some("unknown_profile"), 32, None);
        assert_eq!(bal_32.profile, "balanced");
        assert_eq!(bal_32.max_threads, 4);

        // Performance: ((cpus * 3) / 4).clamp(1, 6), nice +15, best-effort lowest I/O, 64m dict
        let perf_4 = resolve_cpu_profile(Some("performance"), 4, None);
        assert_eq!(perf_4.profile, "performance");
        assert_eq!(perf_4.max_threads, 3);
        assert_eq!(perf_4.nice_val, 15);
        assert!(!perf_4.ionice_idle);
        assert_eq!(perf_4.lzma2_dict, "64m");

        let perf_24 = resolve_cpu_profile(Some("PERFORMANCE"), 24, None);
        assert_eq!(perf_24.max_threads, 6);

        // Environment variable override COMPRESS_MAX_THREADS
        let overridden = resolve_cpu_profile(Some("eco"), 16, Some(3));
        assert_eq!(overridden.max_threads, 3);
    }

    #[test]
    fn test_crash_recovery_journal_backup_temp_and_partial_target() {
        let dir = make_temp_test_dir("crash_recovery");
        let data_dir = dir.join("data");
        let roms_dir = dir.join("roms");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(roms_dir.join("snes")).unwrap();
        fs::create_dir_all(roms_dir.join("ps3")).unwrap();

        let db_path = data_dir.join("romvault.db");
        let pool = init_pool(&db_path, &roms_dir.to_string_lossy()).unwrap();
        let now = Utc::now().to_rfc3339();
        let run_id = "run-crash-sim-001";

        // 1. Item stuck in `committing` with same-path .romvault_bak (original temporarily renamed)
        let snes_orig = roms_dir.join("snes").join("SuperMetroid.zip");
        let snes_bak = PathBuf::from(format!("{}.romvault_bak", snes_orig.display()));
        fs::write(&snes_bak, b"ORIGINAL_SUPER_METROID_DATA").unwrap();

        // 2. Item stuck in `compressing` with intact source (.zip) + partial target (.7z) + residual temp dir
        let ps3_src = roms_dir.join("ps3").join("DemonSouls.zip");
        let ps3_partial_tgt = roms_dir.join("ps3").join("DemonSouls.7z");
        fs::write(&ps3_src, b"INTACT_PS3_SOURCE_ARCHIVE").unwrap();
        fs::write(&ps3_partial_tgt, b"CORRUPTED_PARTIAL_7Z").unwrap();

        let tmp_item_dir = roms_dir
            .join(".romvault_tmp")
            .join(run_id)
            .join("game_2");
        fs::create_dir_all(&tmp_item_dir).unwrap();
        fs::write(tmp_item_dir.join("work.tmp"), vec![0xAB; 4096]).unwrap();

        let pending_src = roms_dir.join("snes").join("EarthBound.sfc");
        fs::write(&pending_src, b"EARTHBOUND_ROM").unwrap();

        {
            let conn = pool.get().unwrap();
            let opts_json = serde_json::to_string(&CompressionRunOptions {
                cpu_profile: "eco".to_string(),
                ..CompressionRunOptions::default()
            })
            .unwrap();

            // Completed item (must remain completed)
            conn.execute(
                "INSERT INTO compression_journal (
                    run_id, item_key, target_kind, target_id, system_id, title,
                    source_path, stage, options_json, created_at, updated_at
                 ) VALUES (?1, 'game:0', 'game', 0, 'snes', 'Done Game', '/roms/snes/done.zip', 'completed', ?2, ?3, ?3)",
                params![run_id, opts_json, now],
            )
            .unwrap();

            // Committing item (same-path backup)
            conn.execute(
                "INSERT INTO compression_journal (
                    run_id, item_key, target_kind, target_id, system_id, title,
                    source_path, target_path, backup_path, temp_dir, stage, options_json, created_at, updated_at
                 ) VALUES (?1, 'game:1', 'game', 1, 'snes', 'Super Metroid', ?2, ?2, ?3, ?4, 'committing', ?5, ?6, ?6)",
                params![
                    run_id,
                    snes_orig.to_string_lossy().to_string(),
                    snes_bak.to_string_lossy().to_string(),
                    tmp_item_dir.to_string_lossy().to_string(),
                    opts_json,
                    now
                ],
            )
            .unwrap();

            // Compressing item (different target_path partially written)
            conn.execute(
                "INSERT INTO compression_journal (
                    run_id, item_key, target_kind, target_id, system_id, title,
                    source_path, target_path, temp_dir, stage, options_json, created_at, updated_at
                 ) VALUES (?1, 'game:2', 'game', 2, 'ps3', 'Demon Souls', ?2, ?3, ?4, 'compressing', ?5, ?6, ?6)",
                params![
                    run_id,
                    ps3_src.to_string_lossy().to_string(),
                    ps3_partial_tgt.to_string_lossy().to_string(),
                    tmp_item_dir.to_string_lossy().to_string(),
                    opts_json,
                    now
                ],
            )
            .unwrap();

            // Pending item in the same run
            conn.execute(
                "INSERT INTO compression_journal (
                    run_id, item_key, target_kind, target_id, system_id, title,
                    source_path, stage, options_json, created_at, updated_at
                 ) VALUES (?1, 'game:3', 'game', 3, 'snes', 'EarthBound', ?2, 'pending', ?3, ?4, ?4)",
                params![
                    run_id,
                    pending_src.to_string_lossy().to_string(),
                    opts_json,
                    now
                ],
            )
            .unwrap();
        }

        let recovery = recover_interrupted_compression_on_startup(&pool, &roms_dir)
            .expect("Expected CompressionRecoveryInfo after simulated crash");

        assert!(recovery.has_interrupted_batch);
        assert_eq!(recovery.run_id, run_id);
        assert_eq!(recovery.interrupted_count, 3);
        assert_eq!(recovery.restored_backups, 1);
        assert!(recovery.freed_temp_bytes >= 4096);
        assert_eq!(recovery.items_preview.len(), 3);

        // Filesystem assertions
        assert!(!snes_bak.exists(), ".romvault_bak must be atomically restored");
        assert_eq!(fs::read(&snes_orig).unwrap(), b"ORIGINAL_SUPER_METROID_DATA");
        assert!(!roms_dir.join(".romvault_tmp").exists(), ".romvault_tmp must be purged");
        assert!(!ps3_partial_tgt.exists(), "Partial target_path must be deleted");
        assert_eq!(
            fs::read(&ps3_src).unwrap(),
            b"INTACT_PS3_SOURCE_ARCHIVE",
            "Original source file must remain 100% intact"
        );

        // SQLite journal assertions
        {
            let conn = pool.get().unwrap();
            let done_stage: String = conn
                .query_row(
                    "SELECT stage FROM compression_journal WHERE run_id = ?1 AND item_key = 'game:0'",
                    params![run_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(done_stage, "completed");

            let interrupted_count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM compression_journal WHERE run_id = ?1 AND stage = 'interrupted' AND error_category = 'interrupted'",
                    params![run_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(interrupted_count, 3);
        }

        // Clear global RECOVERY_INFO so it doesn't leak into other tests
        set_recovery_info(None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_classify_compression_error_categories() {
        assert_eq!(
            classify_compression_error("Espace disque insuffisant sur /roms (requis : 500 Mo, disponible : 100 Mo)"),
            "disk_full"
        );
        assert_eq!(
            classify_compression_error("ENOSPC: No space left on device"),
            "disk_full"
        );
        assert_eq!(
            classify_compression_error("Fichier source introuvable : /roms/snes/mario.sfc"),
            "missing_file"
        );
        assert_eq!(
            classify_compression_error("7zz a échoué (code 2) : Headers Error / Wrong password"),
            "corrupted_source"
        );
        assert_eq!(
            classify_compression_error("Empreinte de contenu divergente après compression (source=a != sortie=b)"),
            "verification_failed"
        );
        assert_eq!(
            classify_compression_error("Échec chdman verify : SHA1 mismatch"),
            "verification_failed"
        );
        assert_eq!(
            classify_compression_error("Timeout watchdog : aucune progression ni activité disque pendant 20 min (7zz)"),
            "timeout"
        );
        assert_eq!(
            classify_compression_error("Compression annulée par l'utilisateur"),
            "interrupted"
        );
        assert_eq!(
            classify_compression_error("Erreur SQLite (rollback effectué) : database is locked"),
            "io_error"
        );
        assert_eq!(
            classify_compression_error("chdman a échoué (code 1) : invalid cue sheet"),
            "tool_error"
        );
    }

    #[test]
    fn test_crash_recovery_preserves_committed_target_when_db_already_updated() {
        let dir = make_temp_test_dir("crash_recovery_committed");
        let data_dir = dir.join("data");
        let roms_dir = dir.join("roms");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(roms_dir.join("psx")).unwrap();

        let db_path = data_dir.join("romvault.db");
        let pool = init_pool(&db_path, &roms_dir.to_string_lossy()).unwrap();
        let now = Utc::now().to_rfc3339();
        let run_id = "run-crash-committed-001";

        let src_cue = roms_dir.join("psx").join("FF7.cue");
        let src_bin = roms_dir.join("psx").join("FF7.bin");
        let tgt_chd = roms_dir.join("psx").join("FF7.chd");
        fs::write(&src_cue, b"FILE \"FF7.bin\" BINARY\n  TRACK 01 MODE2/2352\n").unwrap();
        fs::write(&src_bin, b"ORIGINAL_BIN_DATA").unwrap();
        fs::write(&tgt_chd, b"COMMITTED_CHD_DATA").unwrap();

        {
            let conn = pool.get().unwrap();
            let opts_json = serde_json::to_string(&CompressionRunOptions::default()).unwrap();

            conn.execute(
                "INSERT INTO games (id, system_id, filename, file_path, title, file_size, created_at, updated_at)
                 VALUES (42, 'psx', 'FF7.chd', ?1, 'Final Fantasy VII', 18, ?2, ?2)",
                params![tgt_chd.to_string_lossy().to_string(), now],
            )
            .unwrap();

            conn.execute(
                "INSERT INTO compression_journal (
                    run_id, item_key, target_kind, target_id, system_id, title,
                    source_path, target_path, stage, options_json, created_at, updated_at
                 ) VALUES (?1, 'game:42', 'game', 42, 'psx', 'Final Fantasy VII', ?2, ?3, 'committed', ?4, ?5, ?5)",
                params![
                    run_id,
                    src_cue.to_string_lossy().to_string(),
                    tgt_chd.to_string_lossy().to_string(),
                    opts_json,
                    now
                ],
            )
            .unwrap();
        }

        let _ = recover_interrupted_compression_on_startup(&pool, &roms_dir);

        // Committed target MUST be preserved, source + companion MUST be removed, journal marked completed
        assert!(tgt_chd.is_file(), "Committed target_path must be preserved");
        assert_eq!(fs::read(&tgt_chd).unwrap(), b"COMMITTED_CHD_DATA");
        assert!(!src_cue.exists(), "Old source_path should be cleaned up");
        assert!(!src_bin.exists(), "Old optical companion should be cleaned up");

        let conn = pool.get().unwrap();
        let stage: String = conn
            .query_row(
                "SELECT stage FROM compression_journal WHERE run_id = ?1 AND item_key = 'game:42'",
                params![run_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stage, "completed");

        set_recovery_info(None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cancel_token_is_scoped_per_run() {
        let token_run_a = Arc::new(AtomicBool::new(false));
        set_active_cancel_token(token_run_a.clone());

        // Cancel run A
        cancel_active_token();
        assert!(
            token_run_a.load(Ordering::SeqCst),
            "Run A token must be cancelled"
        );

        // Starting run B installs a brand-new token and must NOT reset run A's token
        let token_run_b = Arc::new(AtomicBool::new(false));
        set_active_cancel_token(token_run_b.clone());

        assert!(
            token_run_a.load(Ordering::SeqCst),
            "Run A token must stay cancelled even after run B starts"
        );
        assert!(
            !token_run_b.load(Ordering::SeqCst),
            "Run B token must start un-cancelled"
        );
    }

    #[test]
    fn test_parse_cue_companions_handles_non_utf8_bytes() {
        let dir = make_temp_test_dir("cue_non_utf8");
        let cue_path = dir.join("game.cue");
        let bin_path = dir.join("track01.bin");
        fs::write(&bin_path, b"BIN_DATA").unwrap();

        // Latin-1 / Shift-JIS comment bytes (0xE9 = é in ISO-8859-1, invalid UTF-8)
        let mut cue_bytes = Vec::new();
        cue_bytes.extend_from_slice(b"REM Caf\xE9 Edition\r\n");
        cue_bytes.extend_from_slice(b"FILE \"track01.bin\" BINARY\r\n");
        cue_bytes.extend_from_slice(b"  TRACK 01 MODE2/2352\r\n");
        fs::write(&cue_path, &cue_bytes).unwrap();

        let companions = parse_cue_companions(&cue_path);
        assert_eq!(companions, vec![bin_path]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_update_m3u_does_not_rewrite_other_game_subfolder_and_handles_mixed_slashes() {
        let dir = make_temp_test_dir("m3u_subfolders");
        let ff7_dir = dir.join("FF7");
        let mgs_dir = dir.join("MGS");
        fs::create_dir_all(&ff7_dir).unwrap();
        fs::create_dir_all(&mgs_dir).unwrap();

        // M3U in parent referencing MGS/Disc 1.cue must NOT be touched when converting FF7/Disc 1.cue
        let mgs_m3u = dir.join("MGS.m3u");
        fs::write(&mgs_m3u, "MGS/Disc 1.cue\nMGS/Disc 2.cue\n").unwrap();

        // M3U in parent referencing FF7 with mixed slashes (./FF7\Disc 1.cue and .\FF7/Disc 1.cue)
        let ff7_m3u = dir.join("FF7.m3u");
        fs::write(
            &ff7_m3u,
            "./FF7\\Disc 1.cue\n.\\FF7/Disc 1.cue\nFF7/Disc 2.cue\n",
        )
        .unwrap();

        let updated = update_m3u_playlists(&ff7_dir, "Disc 1.cue", "Disc 1.chd").unwrap();
        assert_eq!(updated, 1);

        assert_eq!(
            fs::read_to_string(&mgs_m3u).unwrap(),
            "MGS/Disc 1.cue\nMGS/Disc 2.cue\n",
            "Other game's M3U in parent dir must not be rewritten"
        );
        assert_eq!(
            fs::read_to_string(&ff7_m3u).unwrap(),
            "./FF7\\Disc 1.chd\n.\\FF7/Disc 1.chd\nFF7/Disc 2.cue\n",
            "Target game's M3U with mixed slashes must preserve prefixes and update filename"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_parse_progress_percentage_ignores_chdman_ratio() {
        assert_eq!(
            parse_progress_percentage("Compressing, 12.3% complete... (ratio=64.2%)"),
            Some(12.3)
        );
        assert_eq!(
            parse_progress_percentage("Compressing, 99.8% complete... (ratio=51.0%)"),
            Some(99.8)
        );
        assert_eq!(parse_progress_percentage("(ratio=64.2%)"), None);
        assert_eq!(parse_progress_percentage("ratio: 58.1%"), None);
        assert_eq!(parse_progress_percentage(" 42% 3 + Tekken 5.iso"), Some(42.0));
        assert_eq!(parse_progress_percentage("100%"), Some(100.0));
    }
}
