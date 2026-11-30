use anyhow::Result;
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::params;
use std::path::Path;

use crate::models::AppSettings;

pub type DbPool = Pool<SqliteConnectionManager>;

pub fn init_pool(db_path: &Path, default_roms_dir: &str) -> Result<DbPool> {
    let manager = SqliteConnectionManager::file(db_path);
    let pool = Pool::builder().max_size(12).build(manager)?;
    let conn = pool.get()?;

    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;

        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            username TEXT NOT NULL UNIQUE COLLATE NOCASE,
            password_hash TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'user',
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS games (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            system_id TEXT NOT NULL,
            filename TEXT NOT NULL,
            file_path TEXT NOT NULL UNIQUE,
            file_size INTEGER NOT NULL DEFAULT 0,
            crc32 TEXT,
            md5 TEXT,
            sha1 TEXT,
            title TEXT NOT NULL,
            description TEXT,
            release_date TEXT,
            developer TEXT,
            publisher TEXT,
            genre TEXT,
            players TEXT,
            rating REAL,
            region TEXT,
            box_art_url TEXT,
            screenshot_url TEXT,
            fanart_url TEXT,
            wheel_url TEXT,
            screenscraper_id TEXT,
            scraped INTEGER NOT NULL DEFAULT 0,
            ra_game_id INTEGER,
            ra_achievements_count INTEGER NOT NULL DEFAULT 0,
            ra_points INTEGER NOT NULL DEFAULT 0,
            ra_checked INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_games_system ON games(system_id);
        CREATE INDEX IF NOT EXISTS idx_games_title ON games(title);

        CREATE TABLE IF NOT EXISTS ra_achievements (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
            ra_id INTEGER NOT NULL,
            title TEXT NOT NULL,
            description TEXT NOT NULL,
            points INTEGER NOT NULL DEFAULT 0,
            badge_url TEXT,
            display_order INTEGER NOT NULL DEFAULT 0
        );

        CREATE INDEX IF NOT EXISTS idx_ra_game ON ra_achievements(game_id);

        CREATE TABLE IF NOT EXISTS import_jobs (
            id TEXT PRIMARY KEY,
            original_filename TEXT NOT NULL,
            staged_path TEXT NOT NULL,
            file_size INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL,
            progress INTEGER NOT NULL DEFAULT 0,
            stage_detail TEXT NOT NULL DEFAULT '',
            crc32 TEXT,
            md5 TEXT,
            sha1 TEXT,
            detected_system TEXT,
            detection_method TEXT,
            candidates_json TEXT NOT NULL DEFAULT '[]',
            detected_title TEXT,
            game_id INTEGER,
            error TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS ra_console_cache (
            console_id INTEGER PRIMARY KEY,
            payload_json TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        ",
    )?;

    // Seed default settings if absent
    let defaults = [
        ("roms_dir", default_roms_dir),
        ("ss_dev_id", ""),
        ("ss_dev_password", ""),
        ("ss_user", ""),
        ("ss_password", ""),
        ("ss_language", "fr"),
        ("ss_region", "eu"),
        ("ra_username", ""),
        ("ra_api_key", ""),
        ("auto_scrape_on_import", "true"),
        ("auto_ra_on_import", "true"),
    ];

    for (k, v) in defaults {
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES (?1, ?2)",
            params![k, v],
        )?;
    }

    Ok(pool)
}

pub fn get_settings(pool: &DbPool) -> Result<AppSettings> {
    let conn = pool.get()?;
    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;

    let mut map = std::collections::HashMap::new();
    for r in rows {
        let (k, v) = r?;
        map.insert(k, v);
    }

    Ok(AppSettings {
        roms_dir: map.get("roms_dir").cloned().unwrap_or_else(|| "/roms".to_string()),
        ss_dev_id: map.get("ss_dev_id").cloned().unwrap_or_default(),
        ss_dev_password: map.get("ss_dev_password").cloned().unwrap_or_default(),
        ss_user: map.get("ss_user").cloned().unwrap_or_default(),
        ss_password: map.get("ss_password").cloned().unwrap_or_default(),
        ss_language: map.get("ss_language").cloned().unwrap_or_else(|| "fr".to_string()),
        ss_region: map.get("ss_region").cloned().unwrap_or_else(|| "eu".to_string()),
        ra_username: map.get("ra_username").cloned().unwrap_or_default(),
        ra_api_key: map.get("ra_api_key").cloned().unwrap_or_default(),
        auto_scrape_on_import: map
            .get("auto_scrape_on_import")
            .map(|v| v == "true")
            .unwrap_or(true),
        auto_ra_on_import: map
            .get("auto_ra_on_import")
            .map(|v| v == "true")
            .unwrap_or(true),
    })
}

pub fn save_settings(pool: &DbPool, s: &AppSettings) -> Result<()> {
    let conn = pool.get()?;
    let pairs = [
        ("roms_dir", s.roms_dir.as_str()),
        ("ss_dev_id", s.ss_dev_id.as_str()),
        ("ss_dev_password", s.ss_dev_password.as_str()),
        ("ss_user", s.ss_user.as_str()),
        ("ss_password", s.ss_password.as_str()),
        ("ss_language", s.ss_language.as_str()),
        ("ss_region", s.ss_region.as_str()),
        ("ra_username", s.ra_username.as_str()),
        ("ra_api_key", s.ra_api_key.as_str()),
        (
            "auto_scrape_on_import",
            if s.auto_scrape_on_import { "true" } else { "false" },
        ),
        (
            "auto_ra_on_import",
            if s.auto_ra_on_import { "true" } else { "false" },
        ),
    ];

    for (k, v) in pairs {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![k, v],
        )?;
    }

    Ok(())
}
