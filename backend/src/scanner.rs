use anyhow::Result;
use chrono::Utc;
use crc32fast::Hasher as Crc32Hasher;
use md5::{Digest as Md5Digest, Md5};
use rusqlite::params;
use sha1::{Digest as Sha1Digest, Sha1};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use walkdir::WalkDir;

use crate::db::DbPool;
use crate::models::{FsStatus, ScanResult};
use crate::systems::{clean_title_from_filename, is_valid_rom_for_system, ESDE_SYSTEMS};

#[derive(Debug, Clone)]
pub struct FileHashes {
    pub crc32: String,
    pub md5: String,
    pub sha1: String,
    pub size: i64,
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

pub fn scan_library(pool: &DbPool, roms_dir: &str) -> Result<ScanResult> {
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

    for sys in ESDE_SYSTEMS {
        let sys_dir = root.join(sys.id);
        if !sys_dir.exists() || !sys_dir.is_dir() {
            continue;
        }
        scanned_systems += 1;

        for entry in WalkDir::new(&sys_dir)
            .max_depth(2)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let Some(filename) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !is_valid_rom_for_system(sys, filename) {
                continue;
            }

            let file_path_str = path.to_string_lossy().to_string();
            found_paths.insert(file_path_str.clone());

            let file_size = entry.metadata().map(|m| m.len() as i64).unwrap_or(0);

            let conn = pool.get()?;
            let existing: Option<(i64, i64)> = conn
                .query_row(
                    "SELECT id, file_size FROM games WHERE file_path = ?1",
                    params![file_path_str],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();

            if let Some((game_id, old_size)) = existing {
                if old_size != file_size {
                    let hashes = compute_file_hashes(path).ok();
                    let now = Utc::now().to_rfc3339();
                    conn.execute(
                        "UPDATE games SET file_size = ?1, crc32 = COALESCE(?2, crc32), md5 = COALESCE(?3, md5), sha1 = COALESCE(?4, sha1), updated_at = ?5 WHERE id = ?6",
                        params![
                            file_size,
                            hashes.as_ref().map(|h| h.crc32.clone()),
                            hashes.as_ref().and_then(|h| if h.md5.is_empty() { None } else { Some(h.md5.clone()) }),
                            hashes.as_ref().and_then(|h| if h.sha1.is_empty() { None } else { Some(h.sha1.clone()) }),
                            now,
                            game_id
                        ],
                    )?;
                    updated_games += 1;
                }
            } else {
                let hashes = compute_file_hashes(path).ok();
                let title = clean_title_from_filename(filename);
                let now = Utc::now().to_rfc3339();
                conn.execute(
                    "INSERT INTO games (
                        system_id, filename, file_path, file_size,
                        crc32, md5, sha1, title, created_at, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        sys.id,
                        filename,
                        file_path_str,
                        file_size,
                        hashes.as_ref().map(|h| h.crc32.clone()),
                        hashes.as_ref().and_then(|h| if h.md5.is_empty() { None } else { Some(h.md5.clone()) }),
                        hashes.as_ref().and_then(|h| if h.sha1.is_empty() { None } else { Some(h.sha1.clone()) }),
                        title,
                        now,
                        now
                    ],
                )?;
                added_games += 1;
            }
        }
    }

    // Remove DB entries whose files no longer exist on disk under roms_dir
    let conn = pool.get()?;
    let mut stmt = conn.prepare("SELECT id, file_path FROM games")?;
    let all_rows: Vec<(i64, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .filter_map(|x| x.ok())
        .collect();

    let mut removed_games = 0usize;
    for (id, fp) in all_rows {
        if !found_paths.contains(&fp) && !Path::new(&fp).exists() {
            let _ = conn.execute("DELETE FROM games WHERE id = ?1", params![id]);
            removed_games += 1;
        }
    }

    let total_games: i64 = conn
        .query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))
        .unwrap_or(0);

    Ok(ScanResult {
        scanned_systems,
        added_games,
        updated_games,
        removed_games,
        total_games: total_games as usize,
    })
}
