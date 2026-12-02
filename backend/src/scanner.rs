use anyhow::Result;
use chrono::Utc;
use crc32fast::Hasher as Crc32Hasher;
use md5::{Digest as Md5Digest, Md5};
use rusqlite::params;
use sha1::Sha1;
use sha2::Sha256;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use walkdir::WalkDir;

use crate::content_kind::{
    apply_forced_kind, classify_rom_content_with_path, consolidate_all_pending_shells,
    find_matching_base_game, ContentKind,
};
use crate::db::DbPool;
use crate::models::{FsStatus, ScanResult};
use crate::systems::{inspect_archive_checked, is_valid_rom_for_system, ESDE_SYSTEMS};

pub const FULL_HASH_MAX_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct FileHashes {
    pub crc32: String,
    pub md5: String,
    pub sha1: String,
    #[allow(dead_code)]
    pub size: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentFingerprint {
    /// Canonical format:
    /// - Single ROM (uncompressed <= 512 MiB OR single-ROM .zip/.7z/.rar): `rom:<size>:<CRC32>`
    /// - Multi-file archive (.zip/.7z/.rar): `set:<count>:<total_uncompressed_size>:<sha256>`
    /// - Large uncompressed file (> 512 MiB): `large:<size>:<head_16mb_crc32>:<tail_4mb_crc32>`
    pub fingerprint: String,
    pub inner_size: i64,
    pub inner_crc32: Option<String>,
    pub from_archive: bool,
}

pub fn is_archive_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "zip" | "7z" | "rar"))
        .unwrap_or(false)
}

fn is_os_junk_entry(entry_path: &str) -> bool {
    let normalized = entry_path.replace('\\', "/");
    let lower = normalized.to_ascii_lowercase();
    let fname = lower.rsplit('/').next().unwrap_or(&lower);
    lower.contains("__macosx/")
        || lower.starts_with("__macosx/")
        || fname == ".ds_store"
        || fname == "thumbs.db"
        || fname == "desktop.ini"
        || fname.starts_with("._")
}

fn is_sidecar_info_entry(entry_path: &str, size: u64) -> bool {
    if size > 65_536 {
        return false;
    }
    let ext = Path::new(entry_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "txt" | "nfo" | "diz" | "url" | "md" | "sfv" | "md5" | "sha1" | "jpg" | "jpeg" | "png"
    )
}

/// Stream-computes full IEEE CRC32 of an entire file on disk (used for exact >512 MiB cross-format checks).
pub fn compute_full_file_crc32(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut crc = Crc32Hasher::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        crc.update(&buf[..n]);
    }
    Ok(format!("{:08X}", crc.finalize()))
}

fn compute_head_tail_crc32(path: &Path, file_size: u64, head_crc_hint: Option<&str>) -> Result<(String, String)> {
    let mut file = File::open(path)?;
    let head_crc = if let Some(h) = head_crc_hint {
        h.to_uppercase()
    } else {
        let mut crc = Crc32Hasher::new();
        let mut buf = vec![0u8; 1024 * 1024];
        let mut read_total = 0u64;
        while read_total < 16 * 1024 * 1024 {
            let to_read = ((16 * 1024 * 1024 - read_total) as usize).min(buf.len());
            let n = file.read(&mut buf[..to_read])?;
            if n == 0 {
                break;
            }
            crc.update(&buf[..n]);
            read_total += n as u64;
        }
        format!("{:08X}", crc.finalize())
    };

    let tail_len = (4 * 1024 * 1024u64).min(file_size);
    file.seek(SeekFrom::Start(file_size - tail_len))?;
    let mut tail_crc = Crc32Hasher::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        tail_crc.update(&buf[..n]);
    }
    Ok((head_crc, format!("{:08X}", tail_crc.finalize())))
}

/// Computes a format-agnostic canonical content fingerprint so identical ROMs/Updates/DLCs
/// match across renames, `.zip` <-> `.7z` <-> `.rar`, and compressed <-> uncompressed formats.
pub fn compute_content_fingerprint(
    path: &Path,
    existing_hashes: Option<&FileHashes>,
) -> Option<ContentFingerprint> {
    let meta = fs::metadata(path).ok()?;
    let file_size = meta.len();
    if file_size == 0 {
        return None;
    }

    if is_archive_path(path) {
        if let Ok(entries) = inspect_archive_checked(path) {
            let non_junk: Vec<_> = entries
                .into_iter()
                .filter(|e| !is_os_junk_entry(&e.path))
                .collect();

            if !non_junk.is_empty() {
                // If an archive has 1 ROM + tiny readme/nfo/url sidecars, ignore sidecars so it matches a clean archive or raw ROM
                let effective: Vec<_> = if non_junk.len() > 1 {
                    let without_sidecars: Vec<_> = non_junk
                        .iter()
                        .filter(|e| !is_sidecar_info_entry(&e.path, e.size))
                        .cloned()
                        .collect();
                    if without_sidecars.len() == 1 {
                        without_sidecars
                    } else {
                        non_junk
                    }
                } else {
                    non_junk
                };

                if effective.len() == 1 {
                    let e = &effective[0];
                    if let Some(ref crc) = e.crc32 {
                        let crc_up = crc.to_uppercase();
                        return Some(ContentFingerprint {
                            fingerprint: format!("rom:{}:{}", e.size, crc_up),
                            inner_size: e.size as i64,
                            inner_crc32: Some(crc_up),
                            from_archive: true,
                        });
                    }
                } else if effective.len() > 1 {
                    let mut items: Vec<(u64, String)> = effective
                        .iter()
                        .map(|e| {
                            (
                                e.size,
                                e.crc32
                                    .as_deref()
                                    .unwrap_or("00000000")
                                    .to_uppercase(),
                            )
                        })
                        .collect();
                    items.sort();
                    let total_size: u64 = items.iter().map(|(s, _)| *s).sum();
                    let mut hasher = Sha256::new();
                    for (idx, (sz, crc)) in items.iter().enumerate() {
                        if idx > 0 {
                            hasher.update(b"|");
                        }
                        hasher.update(format!("{}:{}", sz, crc).as_bytes());
                    }
                    let digest = hex::encode(hasher.finalize());
                    return Some(ContentFingerprint {
                        fingerprint: format!("set:{}:{}:{}", items.len(), total_size, digest),
                        inner_size: total_size as i64,
                        inner_crc32: None,
                        from_archive: true,
                    });
                }
            }
        }
    }

    if file_size <= FULL_HASH_MAX_BYTES {
        let crc = existing_hashes
            .map(|h| h.crc32.to_uppercase())
            .or_else(|| compute_full_file_crc32(path).ok())?;
        return Some(ContentFingerprint {
            fingerprint: format!("rom:{}:{}", file_size, crc),
            inner_size: file_size as i64,
            inner_crc32: Some(crc),
            from_archive: false,
        });
    }

    let (head_crc, tail_crc) =
        compute_head_tail_crc32(path, file_size, existing_hashes.map(|h| h.crc32.as_str())).ok()?;
    Some(ContentFingerprint {
        fingerprint: format!("large:{}:{}:{}", file_size, head_crc, tail_crc),
        inner_size: file_size as i64,
        inner_crc32: None,
        from_archive: false,
    })
}

/// Backfills missing `content_fingerprint` and `inner_size` columns for existing `games` and `game_extras`
/// so duplicate detection works immediately on libraries scanned before this feature was added.
pub fn backfill_missing_fingerprints(pool: &DbPool) -> usize {
    let mut updated = 0usize;
    let Ok(conn) = pool.get() else {
        return 0;
    };

    let missing_games: Vec<(i64, String, i64, Option<String>)> = conn
        .prepare(
            "SELECT id, file_path, file_size, crc32 FROM games
             WHERE content_fingerprint IS NULL AND file_path NOT LIKE 'pending://%'",
        )
        .and_then(|mut stmt| {
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            Ok(rows.filter_map(|x| x.ok()).collect())
        })
        .unwrap_or_default();

    for (id, fp_str, file_size, crc_opt) in missing_games {
        let path = Path::new(&fp_str);
        // Fast path for non-archive files <= 512 MiB that already have crc32 in DB
        if !is_archive_path(path) && file_size > 0 && (file_size as u64) <= FULL_HASH_MAX_BYTES {
            if let Some(ref crc) = crc_opt {
                if !crc.is_empty() {
                    let fp = format!("rom:{}:{}", file_size, crc.to_uppercase());
                    if conn
                        .execute(
                            "UPDATE games SET content_fingerprint = ?1, inner_size = ?2 WHERE id = ?3",
                            params![fp, file_size, id],
                        )
                        .is_ok()
                    {
                        updated += 1;
                    }
                    continue;
                }
            }
        }
        if !path.is_file() {
            continue;
        }
        if let Some(cfp) = compute_content_fingerprint(path, None) {
            if conn
                .execute(
                    "UPDATE games SET content_fingerprint = ?1, inner_size = ?2, crc32 = COALESCE(crc32, ?3) WHERE id = ?4",
                    params![cfp.fingerprint, cfp.inner_size, cfp.inner_crc32, id],
                )
                .is_ok()
            {
                updated += 1;
            }
        }
    }

    let missing_extras: Vec<(i64, String, i64, Option<String>)> = conn
        .prepare(
            "SELECT id, file_path, file_size, crc32 FROM game_extras
             WHERE content_fingerprint IS NULL",
        )
        .and_then(|mut stmt| {
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            Ok(rows.filter_map(|x| x.ok()).collect())
        })
        .unwrap_or_default();

    for (id, fp_str, file_size, crc_opt) in missing_extras {
        let path = Path::new(&fp_str);
        if !is_archive_path(path) && file_size > 0 && (file_size as u64) <= FULL_HASH_MAX_BYTES {
            if let Some(ref crc) = crc_opt {
                if !crc.is_empty() {
                    let fp = format!("rom:{}:{}", file_size, crc.to_uppercase());
                    if conn
                        .execute(
                            "UPDATE game_extras SET content_fingerprint = ?1, inner_size = ?2 WHERE id = ?3",
                            params![fp, file_size, id],
                        )
                        .is_ok()
                    {
                        updated += 1;
                    }
                    continue;
                }
            }
        }
        if !path.is_file() {
            continue;
        }
        if let Some(cfp) = compute_content_fingerprint(path, None) {
            if conn
                .execute(
                    "UPDATE game_extras SET content_fingerprint = ?1, inner_size = ?2, crc32 = COALESCE(crc32, ?3) WHERE id = ?4",
                    params![cfp.fingerprint, cfp.inner_size, cfp.inner_crc32, id],
                )
                .is_ok()
            {
                updated += 1;
            }
        }
    }

    updated
}

/// Compute CRC32, MD5, SHA1 for a file (streaming in 1MB chunks; caps full hashing for huge ISOs > 256MB to avoid blocking for minutes while still computing CRC32/size).
pub fn compute_file_hashes(path: &Path) -> Result<FileHashes> {
    let meta = fs::metadata(path)?;
    let size = meta.len() as i64;
    let mut file = File::open(path)?;

    let mut crc = Crc32Hasher::new();
    let mut md5 = Md5::new();
    let mut sha1 = Sha1::new();

    let mut buf = vec![0u8; 1024 * 1024];
    // For very large disc images (> 512 MB), hashing takes a while, still stream cleanly up to 512MB or full if <= 512MB
    let full_hash = size <= 512 * 1024 * 1024;
    let mut total_read: i64 = 0;

    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        crc.update(&buf[..n]);
        if full_hash {
            md5.update(&buf[..n]);
            sha1.update(&buf[..n]);
        }
        total_read += n as i64;
        if !full_hash && total_read >= 16 * 1024 * 1024 {
            // Fast partial fingerprint for multi-GB ISOs
            break;
        }
    }

    let crc32_hex = format!("{:08X}", crc.finalize());
    let (md5_hex, sha1_hex) = if full_hash {
        (
            hex::encode(md5.finalize()),
            hex::encode(sha1.finalize()),
        )
    } else {
        (String::new(), String::new())
    };

    Ok(FileHashes {
        crc32: crc32_hex,
        md5: md5_hex,
        sha1: sha1_hex,
        size,
    })
}

pub fn check_fs_status(roms_dir: &str) -> FsStatus {
    let root = Path::new(roms_dir);
    let exists = root.exists() && root.is_dir();

    let writable = if exists {
        let probe = root.join(".romvault_write_test");
        match fs::write(&probe, b"ok") {
            Ok(_) => {
                let _ = fs::remove_file(&probe);
                true
            }
            Err(_) => false,
        }
    } else {
        false
    };

    let mut existing_esde_folders = 0usize;
    let mut detected_files_count = 0usize;

    if exists {
        for sys in ESDE_SYSTEMS {
            let sys_dir = root.join(sys.id);
            if sys_dir.exists() && sys_dir.is_dir() {
                existing_esde_folders += 1;
                if let Ok(entries) = fs::read_dir(&sys_dir) {
                    for e in entries.flatten() {
                        if let Ok(ft) = e.file_type() {
                            if ft.is_file() {
                                if let Some(name) = e.file_name().to_str() {
                                    if is_valid_rom_for_system(sys, name) {
                                        detected_files_count += 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    FsStatus {
        roms_dir: roms_dir.to_string(),
        exists,
        writable,
        existing_esde_folders,
        total_esde_folders: ESDE_SYSTEMS.len(),
        detected_files_count,
    }
}

pub fn init_esde_directories(roms_dir: &str) -> Result<usize> {
    let root = Path::new(roms_dir);
    fs::create_dir_all(root)?;
    let mut created = 0usize;

    for sys in ESDE_SYSTEMS {
        let dir = root.join(sys.id);
        if !dir.exists() {
            fs::create_dir_all(&dir)?;
            created += 1;
        }
        // Write ES-DE friendly systeminfo.txt if not present
        let info_path = dir.join("systeminfo.txt");
        if !info_path.exists() {
            let content = format!(
                "System name:\n{}\n\nFull system name:\n{}\n\nSupported file extensions:\n{}\n",
                sys.id,
                sys.name,
                sys.extensions
                    .iter()
                    .map(|e| format!(".{}", e))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            let _ = fs::write(info_path, content);
        }
    }

    Ok(created)
}

pub fn scan_library(pool: &DbPool, roms_dir: &str, media_dir: Option<&Path>) -> Result<ScanResult> {
    let root = Path::new(roms_dir);
    if !root.exists() {
        return Ok(ScanResult {
            scanned_systems: 0,
            added_games: 0,
            updated_games: 0,
            removed_games: 0,
            total_games: 0,
        });
    }

    let mut scanned_systems = 0usize;
    let mut added_games = 0usize;
    let mut updated_games = 0usize;
    let mut found_paths: HashSet<String> = HashSet::new();
    let mut found_extra_paths: HashSet<String> = HashSet::new();

    for sys in ESDE_SYSTEMS {
        let sys_dir = root.join(sys.id);
        if !sys_dir.exists() || !sys_dir.is_dir() {
            continue;
        }
        scanned_systems += 1;

        let mut base_entries = Vec::new();
        let mut extra_entries = Vec::new();

        for entry in WalkDir::new(&sys_dir)
            .max_depth(3)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                name != ".romvault_tmp"
                    && !name.ends_with(".romvault_bak")
                    && !name.ends_with(".romvault_tmp")
            })
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path().to_path_buf();
            let Some(filename) = path.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()) else {
                continue;
            };
            if filename.ends_with(".romvault_bak") || filename.ends_with(".romvault_tmp") {
                continue;
            }
            if !is_valid_rom_for_system(sys, &filename) {
                continue;
            }
            let file_size = entry.metadata().map(|m| m.len() as i64).unwrap_or(0);
            let mut class = classify_rom_content_with_path(sys.id, &filename, Some(&path));
            // Also respect explicit _updates / _dlc subdirectories
            if let Some(parent_name) = path.parent().and_then(|p| p.file_name()).and_then(|s| s.to_str()) {
                if parent_name.eq_ignore_ascii_case("_updates") && class.kind == ContentKind::Base {
                    apply_forced_kind(&mut class, ContentKind::Update, &filename);
                } else if parent_name.eq_ignore_ascii_case("_dlc") && class.kind == ContentKind::Base {
                    apply_forced_kind(&mut class, ContentKind::Dlc, &filename);
                }
            }

            if class.kind == ContentKind::Base {
                base_entries.push((path, filename, file_size, class));
            } else {
                extra_entries.push((path, filename, file_size, class));
            }
        }

        // 1. Index Base Games first
        for (path, filename, file_size, class) in base_entries {
            let file_path_str = path.to_string_lossy().to_string();
            found_paths.insert(file_path_str.clone());

            let conn = pool.get()?;
            let existing: Option<(i64, i64)> = conn
                .query_row(
                    "SELECT id, file_size FROM games WHERE file_path = ?1",
                    params![file_path_str],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();

            if let Some((game_id, old_size)) = existing {
                let reg_lang = crate::region_detect::detect_region_and_languages(
                    sys.id,
                    &filename,
                    Some(&path),
                );
                if old_size != file_size {
                    let hashes = compute_file_hashes(&path).ok();
                    let cfp = compute_content_fingerprint(&path, hashes.as_ref());
                    let now = Utc::now().to_rfc3339();
                    conn.execute(
                        "UPDATE games SET file_size = ?1, crc32 = COALESCE(?2, crc32), md5 = COALESCE(?3, md5), sha1 = COALESCE(?4, sha1), title_id = COALESCE(?5, title_id), region = COALESCE(region, ?6), languages = COALESCE(languages, ?7), content_fingerprint = COALESCE(?8, content_fingerprint), inner_size = COALESCE(?9, inner_size), compression_status = NULL, compression_checked_size = NULL, updated_at = ?10 WHERE id = ?11",
                        params![
                            file_size,
                            hashes.as_ref().map(|h| h.crc32.clone()),
                            hashes.as_ref().and_then(|h| if h.md5.is_empty() { None } else { Some(h.md5.clone()) }),
                            hashes.as_ref().and_then(|h| if h.sha1.is_empty() { None } else { Some(h.sha1.clone()) }),
                            class.base_title_id,
                            reg_lang.region,
                            reg_lang.languages,
                            cfp.as_ref().map(|c| c.fingerprint.clone()),
                            cfp.as_ref().map(|c| c.inner_size),
                            now,
                            game_id
                        ],
                    )?;
                    updated_games += 1;
                } else {
                    let needs_fp: bool = conn
                        .query_row(
                            "SELECT content_fingerprint IS NULL FROM games WHERE id = ?1",
                            params![game_id],
                            |r| r.get(0),
                        )
                        .unwrap_or(false);
                    let cfp = if needs_fp {
                        compute_content_fingerprint(&path, None)
                    } else {
                        None
                    };
                    if class.base_title_id.is_some()
                        || reg_lang.region.is_some()
                        || reg_lang.languages.is_some()
                        || cfp.is_some()
                    {
                        let _ = conn.execute(
                            "UPDATE games SET title_id = COALESCE(title_id, ?1), region = COALESCE(region, ?2), languages = COALESCE(languages, ?3), content_fingerprint = COALESCE(content_fingerprint, ?4), inner_size = COALESCE(inner_size, ?5) WHERE id = ?6",
                            params![
                                class.base_title_id,
                                reg_lang.region,
                                reg_lang.languages,
                                cfp.as_ref().map(|c| c.fingerprint.clone()),
                                cfp.as_ref().map(|c| c.inner_size),
                                game_id
                            ],
                        );
                    }
                }
            } else {
                let hashes = compute_file_hashes(&path).ok();
                let cfp = compute_content_fingerprint(&path, hashes.as_ref());
                let reg_lang = crate::region_detect::detect_region_and_languages(
                    sys.id,
                    &filename,
                    Some(&path),
                );
                let now = Utc::now().to_rfc3339();
                conn.execute(
                    "INSERT INTO games (
                        system_id, filename, file_path, file_size,
                        crc32, md5, sha1, title, title_id, region, languages, content_fingerprint, inner_size, created_at, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                    params![
                        sys.id,
                        filename,
                        file_path_str,
                        file_size,
                        hashes.as_ref().map(|h| h.crc32.clone()),
                        hashes.as_ref().and_then(|h| if h.md5.is_empty() { None } else { Some(h.md5.clone()) }),
                        hashes.as_ref().and_then(|h| if h.sha1.is_empty() { None } else { Some(h.sha1.clone()) }),
                        class.clean_base_title,
                        class.base_title_id,
                        reg_lang.region,
                        reg_lang.languages,
                        cfp.as_ref().map(|c| c.fingerprint.clone()),
                        cfp.as_ref().map(|c| c.inner_size),
                        now,
                        now
                    ],
                )?;
                added_games += 1;
            }
        }

        // 2. Index Updates & DLCs and attach them to their base game
        for (path, filename, file_size, class) in extra_entries {
            let file_path_str = path.to_string_lossy().to_string();
            found_extra_paths.insert(file_path_str.clone());

            let conn = pool.get()?;
            let parent_id: i64 = if let Some((pid, _)) = find_matching_base_game(
                &conn,
                sys.id,
                class.base_title_id.as_deref(),
                &class.clean_base_title,
            ) {
                if let Some(ref btid) = class.base_title_id {
                    let _ = conn.execute(
                        "UPDATE games SET title_id = COALESCE(title_id, ?1) WHERE id = ?2",
                        params![btid, pid],
                    );
                }
                pid
            } else {
                let now = Utc::now().to_rfc3339();
                let placeholder = format!("pending://{}/{}", sys.id, uuid::Uuid::new_v4());
                conn.execute(
                    "INSERT INTO games (
                        system_id, filename, file_path, file_size, title, title_id, created_at, updated_at
                    ) VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?7)",
                    params![
                        sys.id,
                        format!("{} (Jeu de base non importé)", class.clean_base_title),
                        placeholder,
                        class.clean_base_title,
                        class.base_title_id,
                        now,
                        now
                    ],
                )?;
                added_games += 1;
                conn.last_insert_rowid()
            };

            let existing_extra_fp: Option<(i64, Option<String>, Option<String>)> = conn
                .query_row(
                    "SELECT file_size, crc32, content_fingerprint FROM game_extras WHERE file_path = ?1",
                    params![file_path_str],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .ok();
            let (extra_crc, extra_fp, extra_inner_size) = match existing_extra_fp {
                Some((old_sz, Some(c), Some(fp))) if old_sz == file_size => {
                    (Some(c), Some(fp), None)
                }
                _ => {
                    let hashes = compute_file_hashes(&path).ok();
                    let cfp = compute_content_fingerprint(&path, hashes.as_ref());
                    (
                        hashes.map(|h| h.crc32),
                        cfp.as_ref().map(|c| c.fingerprint.clone()),
                        cfp.map(|c| c.inner_size),
                    )
                }
            };

            let now = Utc::now().to_rfc3339();
            conn.execute(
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
                    crc32 = COALESCE(excluded.crc32, game_extras.crc32),
                    content_fingerprint = COALESCE(excluded.content_fingerprint, game_extras.content_fingerprint),
                    inner_size = COALESCE(excluded.inner_size, game_extras.inner_size),
                    compression_status = CASE WHEN game_extras.file_size != excluded.file_size THEN NULL ELSE game_extras.compression_status END,
                    compression_checked_size = CASE WHEN game_extras.file_size != excluded.file_size THEN NULL ELSE game_extras.compression_checked_size END",
                params![
                    parent_id,
                    class.kind.as_str(),
                    class.extra_label,
                    class.version,
                    class.title_id,
                    filename,
                    file_path_str,
                    file_size,
                    extra_crc,
                    extra_fp,
                    extra_inner_size,
                    now
                ],
            )?;
        }
    }

    // Remove DB entries whose files no longer exist on disk under roms_dir (keep pending:// shells that still have extras)
    let conn = pool.get()?;
    let mut extra_stmt = conn.prepare("SELECT id, file_path FROM game_extras")?;
    let all_extras: Vec<(i64, String)> = extra_stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .filter_map(|x| x.ok())
        .collect();
    for (eid, efp) in all_extras {
        if found_paths.contains(&efp) || (!found_extra_paths.contains(&efp) && !Path::new(&efp).exists()) {
            let _ = conn.execute("DELETE FROM game_extras WHERE id = ?1", params![eid]);
        }
    }

    // Consolidate any orphaned/duplicate pending:// shells into their real base games
    let mut removed_games = consolidate_all_pending_shells(&conn, media_dir);

    let mut stmt = conn.prepare("SELECT id, file_path FROM games")?;
    let all_rows: Vec<(i64, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .filter_map(|x| x.ok())
        .collect();

    for (id, fp) in all_rows {
        if fp.starts_with("pending://") {
            let extras_left: i64 = conn
                .query_row("SELECT COUNT(*) FROM game_extras WHERE game_id = ?1", params![id], |r| r.get(0))
                .unwrap_or(0);
            if extras_left == 0 {
                let _ = conn.execute("DELETE FROM games WHERE id = ?1", params![id]);
                removed_games += 1;
            }
            continue;
        }
        if found_extra_paths.contains(&fp) || (!found_paths.contains(&fp) && !Path::new(&fp).exists()) {
            let _ = conn.execute("DELETE FROM games WHERE id = ?1", params![id]);
            removed_games += 1;
        }
    }

    let total_games: i64 = conn
        .query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))
        .unwrap_or(0);

    crate::storage::invalidate_storage_cache();

    Ok(ScanResult {
        scanned_systems,
        added_games,
        updated_games,
        removed_games,
        total_games: total_games as usize,
    })
}
