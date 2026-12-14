use anyhow::Result;
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::params;
use std::path::Path;

use crate::crypto::{decrypt_secret, encrypt_secret};
use crate::models::{AppSettings, SafeSettingsResponse, UpdateSettingsRequest};

pub type DbPool = Pool<SqliteConnectionManager>;

pub fn init_pool(db_path: &Path, default_roms_dir: &str) -> Result<DbPool> {
    let manager = SqliteConnectionManager::file(db_path).with_init(|c| {
        c.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 10000;")
    });
    let pool = Pool::builder().max_size(24).build(manager)?;
    let conn = pool.get()?;

    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;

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

        CREATE TABLE IF NOT EXISTS game_extras (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            title TEXT NOT NULL,
            version TEXT,
            title_id TEXT,
            filename TEXT NOT NULL,
            file_path TEXT NOT NULL UNIQUE,
            file_size INTEGER NOT NULL DEFAULT 0,
            crc32 TEXT,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_game_extras_game ON game_extras(game_id);

        CREATE TABLE IF NOT EXISTS audit_logs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER,
            username TEXT NOT NULL,
            action TEXT NOT NULL,
            category TEXT NOT NULL,
            target_type TEXT,
            target_id TEXT,
            target_name TEXT,
            details TEXT,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_audit_created ON audit_logs(created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_audit_user ON audit_logs(user_id);
        CREATE INDEX IF NOT EXISTS idx_audit_category ON audit_logs(category);

        CREATE TABLE IF NOT EXISTS webauthn_credentials (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            credential_id TEXT NOT NULL UNIQUE,
            label TEXT NOT NULL,
            passkey_json TEXT NOT NULL,
            created_at TEXT NOT NULL,
            last_used_at TEXT
        );

        CREATE INDEX IF NOT EXISTS idx_webauthn_user ON webauthn_credentials(user_id);

        CREATE TABLE IF NOT EXISTS bios_files (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            system_id TEXT NOT NULL,
            slot_id TEXT NOT NULL,
            kind TEXT NOT NULL,
            filename TEXT NOT NULL,
            stored_path TEXT NOT NULL UNIQUE,
            file_size INTEGER NOT NULL DEFAULT 0,
            md5 TEXT,
            sha1 TEXT,
            crc32 TEXT,
            detected_name TEXT,
            detected_version TEXT,
            detected_region TEXT,
            detected_languages TEXT,
            extra_info TEXT,
            verification_status TEXT NOT NULL DEFAULT 'unverified',
            uploaded_by TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_bios_system ON bios_files(system_id);
        CREATE INDEX IF NOT EXISTS idx_bios_slot ON bios_files(system_id, slot_id);
        CREATE INDEX IF NOT EXISTS idx_bios_md5 ON bios_files(md5);

        CREATE TABLE IF NOT EXISTS compression_journal (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            run_id TEXT NOT NULL,
            item_key TEXT NOT NULL,
            target_kind TEXT NOT NULL,
            target_id INTEGER NOT NULL,
            system_id TEXT NOT NULL,
            title TEXT NOT NULL,
            source_path TEXT NOT NULL,
            target_path TEXT,
            backup_path TEXT,
            temp_dir TEXT,
            stage TEXT NOT NULL DEFAULT 'pending',
            error_category TEXT,
            error_message TEXT,
            options_json TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_comp_journal_run ON compression_journal(run_id);
        CREATE INDEX IF NOT EXISTS idx_comp_journal_stage ON compression_journal(stage);
        ",
    )?;

    // Idempotent column migrations for existing DBs
    let _ = conn.execute("ALTER TABLE games ADD COLUMN title_id TEXT", []);
    let _ = conn.execute("ALTER TABLE games ADD COLUMN languages TEXT", []);
    let _ = conn.execute("ALTER TABLE games ADD COLUMN uploaded_by TEXT", []);
    let _ = conn.execute("ALTER TABLE games ADD COLUMN content_fingerprint TEXT", []);
    let _ = conn.execute("ALTER TABLE games ADD COLUMN inner_size INTEGER", []);
    let _ = conn.execute("ALTER TABLE games ADD COLUMN compression_status TEXT", []);
    let _ = conn.execute("ALTER TABLE games ADD COLUMN compression_profile TEXT", []);
    let _ = conn.execute("ALTER TABLE games ADD COLUMN compression_checked_size INTEGER", []);
    let _ = conn.execute("ALTER TABLE games ADD COLUMN compression_saved_bytes INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE games ADD COLUMN compression_checked_at TEXT", []);
    let _ = conn.execute("ALTER TABLE games ADD COLUMN inner_md5 TEXT", []);
    let _ = conn.execute("ALTER TABLE game_extras ADD COLUMN content_fingerprint TEXT", []);
    let _ = conn.execute("ALTER TABLE game_extras ADD COLUMN inner_size INTEGER", []);
    let _ = conn.execute("ALTER TABLE game_extras ADD COLUMN compression_status TEXT", []);
    let _ = conn.execute("ALTER TABLE game_extras ADD COLUMN compression_profile TEXT", []);
    let _ = conn.execute("ALTER TABLE game_extras ADD COLUMN compression_checked_size INTEGER", []);
    let _ = conn.execute("ALTER TABLE game_extras ADD COLUMN compression_saved_bytes INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE game_extras ADD COLUMN compression_checked_at TEXT", []);
    let _ = conn.execute("ALTER TABLE import_jobs ADD COLUMN content_kind TEXT DEFAULT 'base'", []);
    let _ = conn.execute("ALTER TABLE import_jobs ADD COLUMN title_id TEXT", []);
    let _ = conn.execute("ALTER TABLE import_jobs ADD COLUMN version TEXT", []);
    let _ = conn.execute("ALTER TABLE import_jobs ADD COLUMN uploaded_by TEXT", []);
    let _ = conn.execute("ALTER TABLE import_jobs ADD COLUMN preview_box_art TEXT", []);
    let _ = conn.execute("ALTER TABLE import_jobs ADD COLUMN preview_description TEXT", []);
    let _ = conn.execute("ALTER TABLE import_jobs ADD COLUMN content_fingerprint TEXT", []);
    let _ = conn.execute("ALTER TABLE import_jobs ADD COLUMN inner_size INTEGER", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_games_fp ON games(content_fingerprint)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_games_crc ON games(crc32)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_games_title_id ON games(title_id)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_extras_fp ON game_extras(content_fingerprint)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_extras_title_id ON game_extras(title_id)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_jobs_fp ON import_jobs(content_fingerprint)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_games_comp_status ON games(compression_status)", []);
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_extras_comp_status ON game_extras(compression_status)", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN can_download INTEGER NOT NULL DEFAULT 1", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN can_import INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN can_edit_metadata INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN can_delete INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN blocked_until TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN block_reason TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN last_login_at TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN display_name TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN email_enc TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN totp_secret_enc TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN totp_enabled INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN totp_recovery_codes_enc TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN avatar_url TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN banner_url TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN bio TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN favorite_console TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN accent_color TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN ra_username TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN ra_api_key_enc TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN oidc_sub TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN oidc_issuer TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN oidc_provider TEXT", []);
    let _ = conn.execute("ALTER TABLE users ADD COLUMN email_hash TEXT", []);
    let _ = conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_users_oidc_identity ON users(oidc_issuer, oidc_sub) WHERE oidc_sub IS NOT NULL",
        [],
    );
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_users_email_hash ON users(email_hash)", []);

    // Backfill email_hash for existing users whose email_enc is already populated (requires master secret if needed later, or done lazily; safe index exists)
    // Ensure existing admin accounts always have full permissions
    let _ = conn.execute(
        "UPDATE users SET can_download = 1, can_import = 1, can_edit_metadata = 1, can_delete = 1 WHERE role = 'admin'",
        [],
    );

    // Seed default settings if absent
    let defaults = [
        ("roms_dir", default_roms_dir),
        ("ss_user", ""),
        ("ss_password", ""),
        ("ss_language", "fr"),
        ("ss_region", "eu"),
        ("ra_username", ""),
        ("ra_api_key", ""),
        ("auto_scrape_on_import", "true"),
        ("auto_ra_on_import", "true"),
        ("oidc_enabled", "false"),
        ("oidc_provider_name", "Authentik"),
        ("oidc_issuer_url", ""),
        ("oidc_client_id", ""),
        ("oidc_client_secret", ""),
        ("oidc_redirect_uri", ""),
        ("oidc_scopes", "openid profile email groups"),
        ("oidc_auto_register", "true"),
        ("oidc_link_by_email", "true"),
        ("oidc_auto_redirect", "false"),
        ("oidc_disable_local_login", "false"),
        ("oidc_sync_groups", "true"),
        ("oidc_admin_groups", "romvault-admins,authentik Admins"),
        ("oidc_import_groups", "romvault-importers"),
        ("oidc_edit_groups", "romvault-editors"),
        ("oidc_delete_groups", "romvault-deleters"),
        ("oidc_default_can_download", "true"),
        ("oidc_default_can_import", "false"),
        ("oidc_default_can_edit", "false"),
        ("oidc_default_can_delete", "false"),
        ("oidc_allow_private_ips", "true"),
    ];

    for (k, v) in defaults {
        conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES (?1, ?2)",
            params![k, v],
        )?;
    }

    Ok(pool)
}

pub fn get_settings(pool: &DbPool, master_secret: &str) -> Result<AppSettings> {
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

    let ss_dev_id_db = map.get("ss_dev_id").cloned().unwrap_or_default();
    let ss_dev_pw_db = decrypt_secret(
        map.get("ss_dev_password").map(|s| s.as_str()).unwrap_or(""),
        master_secret,
    );
    let ss_dev_id = if !ss_dev_id_db.trim().is_empty() {
        ss_dev_id_db
    } else {
        std::env::var("SS_DEV_ID").unwrap_or_default()
    };
    let ss_dev_password = if !ss_dev_pw_db.trim().is_empty() {
        ss_dev_pw_db
    } else {
        std::env::var("SS_DEV_PASSWORD").unwrap_or_default()
    };

    let ss_password = decrypt_secret(
        map.get("ss_password").map(|s| s.as_str()).unwrap_or(""),
        master_secret,
    );
    let igdb_client_id_db = map.get("igdb_client_id").cloned().unwrap_or_default();
    let igdb_client_secret_db = decrypt_secret(
        map.get("igdb_client_secret").map(|s| s.as_str()).unwrap_or(""),
        master_secret,
    );
    let igdb_client_id = if !igdb_client_id_db.trim().is_empty() {
        igdb_client_id_db
    } else {
        std::env::var("IGDB_CLIENT_ID").unwrap_or_default()
    };
    let igdb_client_secret = if !igdb_client_secret_db.trim().is_empty() {
        igdb_client_secret_db
    } else {
        std::env::var("IGDB_CLIENT_SECRET").unwrap_or_default()
    };

    let ra_api_key = decrypt_secret(
        map.get("ra_api_key").map(|s| s.as_str()).unwrap_or(""),
        master_secret,
    );

    let parse_env_bool = |var_name: &str| -> Option<bool> {
        std::env::var(var_name)
            .ok()
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
            .and_then(|v| match v.as_str() {
                "1" | "true" | "yes" | "on" => Some(true),
                "0" | "false" | "no" | "off" => Some(false),
                _ => None,
            })
    };
    let env_non_empty = |var_name: &str| -> Option<String> {
        std::env::var(var_name)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let db_bool = |key: &str, default_val: bool| -> bool {
        map.get(key)
            .map(|v| v.trim().eq_ignore_ascii_case("true") || v.trim() == "1")
            .unwrap_or(default_val)
    };

    let oidc_issuer_url = env_non_empty("OIDC_ISSUER_URL")
        .unwrap_or_else(|| map.get("oidc_issuer_url").cloned().unwrap_or_default());
    let oidc_client_id = env_non_empty("OIDC_CLIENT_ID")
        .unwrap_or_else(|| map.get("oidc_client_id").cloned().unwrap_or_default());
    let oidc_client_secret_db = decrypt_secret(
        map.get("oidc_client_secret").map(|s| s.as_str()).unwrap_or(""),
        master_secret,
    );
    let oidc_client_secret = env_non_empty("OIDC_CLIENT_SECRET").unwrap_or(oidc_client_secret_db);
    let oidc_enabled = parse_env_bool("OIDC_ENABLED").unwrap_or_else(|| {
        if env_non_empty("OIDC_ISSUER_URL").is_some() && env_non_empty("OIDC_CLIENT_ID").is_some() {
            true
        } else {
            db_bool("oidc_enabled", false)
        }
    });
    let oidc_provider_name = env_non_empty("OIDC_PROVIDER_NAME").unwrap_or_else(|| {
        map.get("oidc_provider_name")
            .cloned()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Authentik".to_string())
    });
    let oidc_redirect_uri = env_non_empty("OIDC_REDIRECT_URI")
        .unwrap_or_else(|| map.get("oidc_redirect_uri").cloned().unwrap_or_default());
    let oidc_scopes = env_non_empty("OIDC_SCOPES").unwrap_or_else(|| {
        map.get("oidc_scopes")
            .cloned()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "openid profile email groups".to_string())
    });
    let oidc_auto_register =
        parse_env_bool("OIDC_AUTO_REGISTER").unwrap_or_else(|| db_bool("oidc_auto_register", true));
    let oidc_link_by_email =
        parse_env_bool("OIDC_LINK_BY_EMAIL").unwrap_or_else(|| db_bool("oidc_link_by_email", true));
    let oidc_auto_redirect =
        parse_env_bool("OIDC_AUTO_REDIRECT").unwrap_or_else(|| db_bool("oidc_auto_redirect", false));
    let oidc_disable_local_login = parse_env_bool("OIDC_DISABLE_LOCAL_LOGIN")
        .unwrap_or_else(|| db_bool("oidc_disable_local_login", false));
    let oidc_sync_groups =
        parse_env_bool("OIDC_SYNC_GROUPS").unwrap_or_else(|| db_bool("oidc_sync_groups", true));
    let oidc_admin_groups = std::env::var("OIDC_ADMIN_GROUPS")
        .ok()
        .unwrap_or_else(|| map.get("oidc_admin_groups").cloned().unwrap_or_default());
    let oidc_import_groups = std::env::var("OIDC_IMPORT_GROUPS")
        .ok()
        .unwrap_or_else(|| map.get("oidc_import_groups").cloned().unwrap_or_default());
    let oidc_edit_groups = std::env::var("OIDC_EDIT_GROUPS")
        .ok()
        .unwrap_or_else(|| map.get("oidc_edit_groups").cloned().unwrap_or_default());
    let oidc_delete_groups = std::env::var("OIDC_DELETE_GROUPS")
        .ok()
        .unwrap_or_else(|| map.get("oidc_delete_groups").cloned().unwrap_or_default());
    let oidc_default_can_download = parse_env_bool("OIDC_DEFAULT_CAN_DOWNLOAD")
        .unwrap_or_else(|| db_bool("oidc_default_can_download", true));
    let oidc_default_can_import = parse_env_bool("OIDC_DEFAULT_CAN_IMPORT")
        .unwrap_or_else(|| db_bool("oidc_default_can_import", false));
    let oidc_default_can_edit = parse_env_bool("OIDC_DEFAULT_CAN_EDIT")
        .unwrap_or_else(|| db_bool("oidc_default_can_edit", false));
    let oidc_default_can_delete = parse_env_bool("OIDC_DEFAULT_CAN_DELETE")
        .unwrap_or_else(|| db_bool("oidc_default_can_delete", false));
    let oidc_allow_private_ips = parse_env_bool("OIDC_ALLOW_PRIVATE_IPS")
        .unwrap_or_else(|| db_bool("oidc_allow_private_ips", true));

    Ok(AppSettings {
        roms_dir: map.get("roms_dir").cloned().unwrap_or_else(|| "/roms".to_string()),
        ss_dev_id,
        ss_dev_password,
        ss_user: map.get("ss_user").cloned().unwrap_or_default(),
        ss_password,
        ss_language: map.get("ss_language").cloned().unwrap_or_else(|| "fr".to_string()),
        ss_region: map.get("ss_region").cloned().unwrap_or_else(|| "eu".to_string()),
        igdb_client_id,
        igdb_client_secret,
        ra_username: map.get("ra_username").cloned().unwrap_or_default(),
        ra_api_key,
        auto_scrape_on_import: map
            .get("auto_scrape_on_import")
            .map(|v| v == "true")
            .unwrap_or(true),
        auto_ra_on_import: map
            .get("auto_ra_on_import")
            .map(|v| v == "true")
            .unwrap_or(true),
        oidc_enabled,
        oidc_provider_name,
        oidc_issuer_url,
        oidc_client_id,
        oidc_client_secret,
        oidc_redirect_uri,
        oidc_scopes,
        oidc_auto_register,
        oidc_link_by_email,
        oidc_auto_redirect,
        oidc_disable_local_login,
        oidc_sync_groups,
        oidc_admin_groups,
        oidc_import_groups,
        oidc_edit_groups,
        oidc_delete_groups,
        oidc_default_can_download,
        oidc_default_can_import,
        oidc_default_can_edit,
        oidc_default_can_delete,
        oidc_allow_private_ips,
    })
}

pub fn is_oidc_from_env() -> bool {
    let has_iss = std::env::var("OIDC_ISSUER_URL")
        .ok()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_cid = std::env::var("OIDC_CLIENT_ID")
        .ok()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    has_iss && has_cid
}

pub fn get_safe_settings(pool: &DbPool, master_secret: &str) -> Result<SafeSettingsResponse> {
    let s = get_settings(pool, master_secret)?;
    let env_dev_id = std::env::var("SS_DEV_ID").unwrap_or_default();
    let env_dev_pw = std::env::var("SS_DEV_PASSWORD").unwrap_or_default();
    let ss_dev_from_env = !env_dev_id.trim().is_empty() && !env_dev_pw.trim().is_empty();
    let oidc_from_env = is_oidc_from_env();
    Ok(SafeSettingsResponse {
        roms_dir: s.roms_dir,
        ss_dev_id: if ss_dev_from_env { String::new() } else { s.ss_dev_id },
        ss_dev_password_set: !s.ss_dev_password.is_empty(),
        ss_dev_from_env,
        ss_user: s.ss_user,
        ss_password_set: !s.ss_password.is_empty(),
        ss_language: s.ss_language,
        ss_region: s.ss_region,
        igdb_client_id: s.igdb_client_id,
        igdb_client_secret_set: !s.igdb_client_secret.is_empty(),
        ra_username: s.ra_username,
        ra_api_key_set: !s.ra_api_key.is_empty(),
        auto_scrape_on_import: s.auto_scrape_on_import,
        auto_ra_on_import: s.auto_ra_on_import,
        oidc_from_env,
        oidc_enabled: s.oidc_enabled,
        oidc_provider_name: s.oidc_provider_name,
        oidc_issuer_url: s.oidc_issuer_url,
        oidc_client_id: s.oidc_client_id,
        oidc_client_secret_set: !s.oidc_client_secret.is_empty(),
        oidc_redirect_uri: s.oidc_redirect_uri,
        oidc_scopes: s.oidc_scopes,
        oidc_auto_register: s.oidc_auto_register,
        oidc_link_by_email: s.oidc_link_by_email,
        oidc_auto_redirect: s.oidc_auto_redirect,
        oidc_disable_local_login: s.oidc_disable_local_login,
        oidc_sync_groups: s.oidc_sync_groups,
        oidc_admin_groups: s.oidc_admin_groups,
        oidc_import_groups: s.oidc_import_groups,
        oidc_edit_groups: s.oidc_edit_groups,
        oidc_delete_groups: s.oidc_delete_groups,
        oidc_default_can_download: s.oidc_default_can_download,
        oidc_default_can_import: s.oidc_default_can_import,
        oidc_default_can_edit: s.oidc_default_can_edit,
        oidc_default_can_delete: s.oidc_default_can_delete,
        oidc_allow_private_ips: s.oidc_allow_private_ips,
    })
}

pub fn save_settings(pool: &DbPool, req: &UpdateSettingsRequest, master_secret: &str) -> Result<()> {
    let conn = pool.get()?;
    let pairs = [
        ("roms_dir", req.roms_dir.trim()),
        ("ss_user", req.ss_user.trim()),
        ("ss_language", req.ss_language.as_str()),
        ("ss_region", req.ss_region.as_str()),
        (
            "auto_scrape_on_import",
            if req.auto_scrape_on_import { "true" } else { "false" },
        ),
    ];

    for (k, v) in pairs {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![k, v],
        )?;
    }

    if let Some(ref ra_user) = req.ra_username {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('ra_username', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![ra_user.trim()],
        )?;
    }

    if let Some(auto_ra) = req.auto_ra_on_import {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('auto_ra_on_import', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![if auto_ra { "true" } else { "false" }],
        )?;
    }

    if let Some(ref dev_id) = req.ss_dev_id {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('ss_dev_id', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![dev_id.trim()],
        )?;
    }

    if let Some(ref dev_pw) = req.ss_dev_password {
        if !dev_pw.is_empty() {
            let enc = encrypt_secret(dev_pw, master_secret);
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('ss_dev_password', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![enc],
            )?;
        }
    }

    // Only update encrypted secrets when a non-empty value is supplied
    if let Some(ref pw) = req.ss_password {
        if !pw.is_empty() {
            let enc = encrypt_secret(pw, master_secret);
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('ss_password', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![enc],
            )?;
        }
    }

    if let Some(ref cid) = req.igdb_client_id {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('igdb_client_id', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![cid.trim()],
        )?;
    }

    if let Some(ref csec) = req.igdb_client_secret {
        if !csec.is_empty() {
            let enc = encrypt_secret(csec.trim(), master_secret);
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('igdb_client_secret', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![enc],
            )?;
        }
    }

    if let Some(ref key) = req.ra_api_key {
        if !key.is_empty() {
            let enc = encrypt_secret(key.trim(), master_secret);
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('ra_api_key', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![enc],
            )?;
        }
    }

    let upsert_opt_str = |key: &str, opt: &Option<String>| -> Result<()> {
        if let Some(ref val) = opt {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, val.trim()],
            )?;
        }
        Ok(())
    };
    let upsert_opt_bool = |key: &str, opt: Option<bool>| -> Result<()> {
        if let Some(val) = opt {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, if val { "true" } else { "false" }],
            )?;
        }
        Ok(())
    };

    upsert_opt_bool("oidc_enabled", req.oidc_enabled)?;
    upsert_opt_str("oidc_provider_name", &req.oidc_provider_name)?;
    upsert_opt_str("oidc_issuer_url", &req.oidc_issuer_url)?;
    upsert_opt_str("oidc_client_id", &req.oidc_client_id)?;
    upsert_opt_str("oidc_redirect_uri", &req.oidc_redirect_uri)?;
    upsert_opt_str("oidc_scopes", &req.oidc_scopes)?;
    upsert_opt_bool("oidc_auto_register", req.oidc_auto_register)?;
    upsert_opt_bool("oidc_link_by_email", req.oidc_link_by_email)?;
    upsert_opt_bool("oidc_auto_redirect", req.oidc_auto_redirect)?;
    upsert_opt_bool("oidc_disable_local_login", req.oidc_disable_local_login)?;
    upsert_opt_bool("oidc_sync_groups", req.oidc_sync_groups)?;
    upsert_opt_str("oidc_admin_groups", &req.oidc_admin_groups)?;
    upsert_opt_str("oidc_import_groups", &req.oidc_import_groups)?;
    upsert_opt_str("oidc_edit_groups", &req.oidc_edit_groups)?;
    upsert_opt_str("oidc_delete_groups", &req.oidc_delete_groups)?;
    upsert_opt_bool("oidc_default_can_download", req.oidc_default_can_download)?;
    upsert_opt_bool("oidc_default_can_import", req.oidc_default_can_import)?;
    upsert_opt_bool("oidc_default_can_edit", req.oidc_default_can_edit)?;
    upsert_opt_bool("oidc_default_can_delete", req.oidc_default_can_delete)?;
    upsert_opt_bool("oidc_allow_private_ips", req.oidc_allow_private_ips)?;

    if req.clear_oidc_client_secret == Some(true) {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('oidc_client_secret', '') ON CONFLICT(key) DO UPDATE SET value = ''",
            [],
        )?;
    } else if let Some(ref osec) = req.oidc_client_secret {
        if !osec.trim().is_empty() {
            let enc = encrypt_secret(osec.trim(), master_secret);
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('oidc_client_secret', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![enc],
            )?;
        }
    }

    Ok(())
}

pub fn save_screenscraper_creds(
    pool: &DbPool,
    ss_user: &str,
    ss_password: Option<&str>,
    ss_dev_id: Option<&str>,
    ss_dev_password: Option<&str>,
    master_secret: &str,
) -> Result<()> {
    let conn = pool.get()?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('ss_user', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![ss_user.trim()],
    )?;
    if let Some(pw) = ss_password {
        if !pw.is_empty() {
            let enc = encrypt_secret(pw, master_secret);
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('ss_password', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![enc],
            )?;
        }
    }
    if let Some(dev_id) = ss_dev_id {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('ss_dev_id', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![dev_id.trim()],
        )?;
    }
    if let Some(dev_pw) = ss_dev_password {
        if !dev_pw.is_empty() {
            let enc = encrypt_secret(dev_pw, master_secret);
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('ss_dev_password', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![enc],
            )?;
        }
    }
    Ok(())
}

pub fn save_igdb_creds(
    pool: &DbPool,
    client_id: &str,
    client_secret: Option<&str>,
    master_secret: &str,
) -> Result<()> {
    let conn = pool.get()?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('igdb_client_id', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![client_id.trim()],
    )?;
    if let Some(sec) = client_secret {
        if !sec.is_empty() {
            let enc = encrypt_secret(sec.trim(), master_secret);
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('igdb_client_secret', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![enc],
            )?;
        }
    }
    Ok(())
}

pub fn save_oidc_creds(
    pool: &DbPool,
    issuer_url: &str,
    client_id: &str,
    client_secret: Option<&str>,
    allow_private_ips: Option<bool>,
    master_secret: &str,
) -> Result<()> {
    let conn = pool.get()?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('oidc_issuer_url', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![issuer_url.trim()],
    )?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('oidc_client_id', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![client_id.trim()],
    )?;
    if let Some(sec) = client_secret {
        if !sec.trim().is_empty() {
            let enc = encrypt_secret(sec.trim(), master_secret);
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('oidc_client_secret', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![enc],
            )?;
        }
    }
    if let Some(allow_priv) = allow_private_ips {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('oidc_allow_private_ips', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![if allow_priv { "true" } else { "false" }],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_pool_sets_foreign_keys_and_busy_timeout_on_all_connections() {
        let dir = std::env::temp_dir().join(format!(
            "romvault_db_pool_test_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("pool_test.db");

        let pool = init_pool(&db_path, "/tmp/roms").expect("init_pool should succeed");

        // Hold multiple simultaneous connections so r2d2 must open distinct SQLite handles
        let conns: Vec<_> = (0..4)
            .map(|_| pool.get().expect("should acquire pool connection"))
            .collect();

        for (idx, conn) in conns.iter().enumerate() {
            let fk: i64 = conn
                .query_row("PRAGMA foreign_keys;", [], |r| r.get(0))
                .expect("PRAGMA foreign_keys should succeed");
            let busy: i64 = conn
                .query_row("PRAGMA busy_timeout;", [], |r| r.get(0))
                .expect("PRAGMA busy_timeout should succeed");
            assert_eq!(fk, 1, "connection {} must have foreign_keys = 1", idx);
            assert_eq!(busy, 10000, "connection {} must have busy_timeout = 10000", idx);
        }

        drop(conns);
        drop(pool);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
