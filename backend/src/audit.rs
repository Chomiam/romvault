use chrono::Utc;
use rusqlite::params;

use crate::db::DbPool;

pub fn log_event(
    pool: &DbPool,
    user_id: Option<i64>,
    username: &str,
    action: &str,
    category: &str,
    target_type: Option<&str>,
    target_id: Option<&str>,
    target_name: Option<&str>,
    details: Option<&str>,
) {
    if let Ok(conn) = pool.get() {
        let _ = conn.execute(
            "INSERT INTO audit_logs (
                user_id, username, action, category, target_type, target_id, target_name, details, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                user_id,
                username,
                action,
                category,
                target_type,
                target_id,
                target_name,
                details,
                Utc::now().to_rfc3339()
            ],
        );
    }
}
