use anyhow::{anyhow, Result};
use chrono::{DateTime, Duration, Utc};
use rusqlite::params;
use serde::Deserialize;
use serde_json::Value;
use tracing::{info, warn};

use crate::db::DbPool;
use crate::models::AppSettings;
use crate::systems::find_system;

pub fn has_ra_creds(settings: &AppSettings) -> bool {
    !settings.ra_api_key.trim().is_empty()
}

#[derive(Debug, Deserialize)]
struct RaGameListEntry {
    #[serde(rename = "ID")]
    id: i64,
    #[serde(rename = "Title")]
    title: String,
    #[serde(rename = "NumAchievements")]
    num_achievements: Option<i64>,
    #[serde(rename = "Points")]
    points: Option<i64>,
    #[serde(rename = "Hashes")]
    hashes: Option<Vec<String>>,
}

fn normalize_title(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

async fn get_console_game_list(
    http: &reqwest::Client,
    pool: &DbPool,
    api_key: &str,
    ra_console_id: u32,
) -> Result<Vec<RaGameListEntry>> {
    // Check SQLite cache (valid 24h)
    {
        let conn = pool.get()?;
        let cached: Option<(String, String)> = conn
            .query_row(
                "SELECT payload_json, updated_at FROM ra_console_cache WHERE console_id = ?1",
                params![ra_console_id as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();

        if let Some((payload, updated_at)) = cached {
            if let Ok(dt) = DateTime::parse_from_rfc3339(&updated_at) {
                if Utc::now() - dt.with_timezone(&Utc) < Duration::hours(24) {
                    if let Ok(list) = serde_json::from_str::<Vec<RaGameListEntry>>(&payload) {
                        return Ok(list);
                    }
                }
            }
        }
    }

    let url = format!(
        "https://retroachievements.org/API/API_GetGameList.php?i={}&f=1&h=1&y={}",
        ra_console_id,
        urlencoding::encode(api_key)
    );

    let resp = http
        .get(&url)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await?;

    if !resp.status().is_success() {
        return Err(anyhow!(
            "RetroAchievements API_GetGameList error: {}",
            resp.status()
        ));
    }

    let text = resp.text().await?;
    let list: Vec<RaGameListEntry> = serde_json::from_str(&text)?;

    {
        let conn = pool.get()?;
        let now = Utc::now().to_rfc3339();
        let _ = conn.execute(
            "INSERT INTO ra_console_cache (console_id, payload_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(console_id) DO UPDATE SET payload_json = excluded.payload_json, updated_at = excluded.updated_at",
            params![ra_console_id as i64, text, now],
        );
    }

    Ok(list)
}

pub async fn check_game_retroachievements(
    http: &reqwest::Client,
    pool: &DbPool,
    master_secret: &str,
    game_id: i64,
) -> Result<(Option<i64>, i64, i64)> {
    let settings = crate::db::get_settings(pool, master_secret)?;
    if !has_ra_creds(&settings) {
        return Err(anyhow!(
            "Clé API RetroAchievements non configurée (rendez-vous dans Configuration)"
        ));
    }

    let (system_id, title, md5, inner_md5): (String, String, Option<String>, Option<String>) = {
        let conn = pool.get()?;
        conn.query_row(
            "SELECT system_id, title, md5, inner_md5 FROM games WHERE id = ?1",
            params![game_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?
    };

    let Some(sys) = find_system(&system_id) else {
        return Ok((None, 0, 0));
    };

    let Some(ra_console_id) = sys.ra_console_id else {
        let conn = pool.get()?;
        conn.execute(
            "UPDATE games SET ra_checked = 1, updated_at = ?1 WHERE id = ?2",
            params![Utc::now().to_rfc3339(), game_id],
        )?;
        return Ok((None, 0, 0));
    };

    let list = get_console_game_list(http, pool, settings.ra_api_key.trim(), ra_console_id).await?;

    // 1. Exact MD5 match (prefer inner_md5 preserved across compression, then fallback to outer md5)
    let mut matched: Option<&RaGameListEntry> = None;
    for candidate_md5 in [inner_md5.as_deref(), md5.as_deref()].into_iter().flatten() {
        let lower_md5 = candidate_md5.trim().to_lowercase();
        if lower_md5.is_empty() {
            continue;
        }
        matched = list.iter().find(|entry| {
            entry
                .hashes
                .as_ref()
                .map(|hs| hs.iter().any(|h| h.eq_ignore_ascii_case(&lower_md5)))
                .unwrap_or(false)
        });
        if matched.is_some() {
            break;
        }
    }

    // 2. Normalized title match fallback
    if matched.is_none() {
        let norm_target = normalize_title(&title);
        if !norm_target.is_empty() {
            matched = list
                .iter()
                .find(|entry| normalize_title(&entry.title) == norm_target)
                .or_else(|| {
                    list.iter().find(|entry| {
                        let nt = normalize_title(&entry.title);
                        nt.len() >= 4 && (nt.contains(&norm_target) || norm_target.contains(&nt))
                    })
                });
        }
    }

    let Some(entry) = matched else {
        let conn = pool.get()?;
        conn.execute(
            "UPDATE games SET ra_game_id = NULL, ra_achievements_count = 0, ra_points = 0, ra_checked = 1, updated_at = ?1 WHERE id = ?2",
            params![Utc::now().to_rfc3339(), game_id],
        )?;
        return Ok((None, 0, 0));
    };

    // Fetch extended achievements list for this game
    let ext_url = format!(
        "https://retroachievements.org/API/API_GetGameExtended.php?i={}&y={}",
        entry.id,
        urlencoding::encode(settings.ra_api_key.trim())
    );

    let mut ach_count = entry.num_achievements.unwrap_or(0);
    let mut total_points = entry.points.unwrap_or(0);
    let mut achievements: Vec<(i64, String, String, i64, Option<String>, i64)> = Vec::new();

    match http
        .get(&ext_url)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(json) = resp.json::<Value>().await {
                if let Some(ach_map) = json.get("Achievements").and_then(|v| v.as_object()) {
                    ach_count = ach_map.len() as i64;
                    total_points = 0;
                    for (_k, v) in ach_map {
                        let ra_id = v.get("ID").and_then(|x| x.as_i64()).unwrap_or(0);
                        let t = v
                            .get("Title")
                            .and_then(|x| x.as_str())
                            .unwrap_or("Achievement")
                            .to_string();
                        let d = v
                            .get("Description")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        let pts = v.get("Points").and_then(|x| x.as_i64()).unwrap_or(0);
                        let order = v.get("DisplayOrder").and_then(|x| x.as_i64()).unwrap_or(0);
                        let badge = v.get("BadgeName").and_then(|x| x.as_str()).map(|b| {
                            format!("https://media.retroachievements.org/Badge/{}.png", b)
                        });
                        total_points += pts;
                        achievements.push((ra_id, t, d, pts, badge, order));
                    }
                    achievements.sort_by_key(|a| a.5);
                }
            }
        }
        Err(e) => warn!("Failed to fetch RA extended details: {}", e),
        _ => {}
    }

    let conn = pool.get()?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE games SET ra_game_id = ?1, ra_achievements_count = ?2, ra_points = ?3, ra_checked = 1, updated_at = ?4 WHERE id = ?5",
        params![entry.id, ach_count, total_points, now, game_id],
    )?;

    conn.execute("DELETE FROM ra_achievements WHERE game_id = ?1", params![game_id])?;
    for (ra_id, t, d, pts, badge, order) in achievements {
        conn.execute(
            "INSERT INTO ra_achievements (game_id, ra_id, title, description, points, badge_url, display_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![game_id, ra_id, t, d, pts, badge, order],
        )?;
    }

    info!(
        "Matched game {} with RetroAchievements ID {} ({} achievements, {} pts)",
        game_id, entry.id, ach_count, total_points
    );

    Ok((Some(entry.id), ach_count, total_points))
}
