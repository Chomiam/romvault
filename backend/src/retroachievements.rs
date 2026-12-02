use anyhow::{anyhow, Result};
use chrono::{DateTime, Duration, Utc};
use rusqlite::params;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration as StdDuration, Instant};
use tracing::{info, warn};

use crate::db::DbPool;
use crate::models::{AppSettings, ProfileRaSummary};
use crate::systems::find_system;

#[derive(Clone)]
struct CachedPersonalRa {
    fetched_at: Instant,
    data: PersonalRaData,
}

#[derive(Clone, Default)]
pub struct PersonalRaData {
    pub ra_username: String,
    pub ra_linked: bool,
    pub total_points: i64,
    pub total_softcore_points: i64,
    pub rank: Option<i64>,
    pub total_ranked: Option<i64>,
    pub awarded_achievements: i64,
    pub mastered_games: i64,
    pub rich_presence_msg: Option<String>,
    pub motto: Option<String>,
    pub avatar_url_ra: Option<String>,
    pub last_synced_at: Option<String>,
}

const PERSONAL_RA_CACHE_TTL: StdDuration = StdDuration::from_secs(15 * 60);
static PERSONAL_RA_CACHE: OnceLock<Mutex<HashMap<String, CachedPersonalRa>>> = OnceLock::new();

fn personal_ra_cache() -> &'static Mutex<HashMap<String, CachedPersonalRa>> {
    PERSONAL_RA_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn parse_i64_flexible(v: Option<&Value>) -> Option<i64> {
    let val = v?;
    if let Some(n) = val.as_i64() {
        return Some(n);
    }
    if let Some(s) = val.as_str() {
        return s.trim().parse::<i64>().ok();
    }
    None
}

pub async fn fetch_personal_ra_summary(
    http: &reqwest::Client,
    api_key: &str,
    ra_username: &str,
    force_refresh: bool,
) -> PersonalRaData {
    let uname = ra_username.trim();
    if uname.is_empty() || api_key.trim().is_empty() {
        return PersonalRaData {
            ra_username: uname.to_string(),
            ra_linked: false,
            ..Default::default()
        };
    }

    let cache_key = uname.to_ascii_lowercase();
    if !force_refresh {
        if let Ok(cache) = personal_ra_cache().lock() {
            if let Some(entry) = cache.get(&cache_key) {
                if Instant::now().duration_since(entry.fetched_at) < PERSONAL_RA_CACHE_TTL {
                    return entry.data.clone();
                }
            }
        }
    }

    let url = format!(
        "https://retroachievements.org/API/API_GetUserSummary.php?u={}&g=0&a=0&y={}",
        urlencoding::encode(uname),
        urlencoding::encode(api_key.trim())
    );

    let fetched = match http
        .get(&url)
        .timeout(StdDuration::from_secs(10))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
            Ok(json) => {
                // RetroAchievements returns an object with ID/TotalPoints/Rank/UserPic/Awarded...
                let has_user = json.get("ID").and_then(|v| v.as_i64()).unwrap_or(0) > 0
                    || json.get("TotalPoints").is_some()
                    || json.get("UserPic").is_some();

                if !has_user {
                    PersonalRaData {
                        ra_username: uname.to_string(),
                        ra_linked: false,
                        ..Default::default()
                    }
                } else {
                    let total_points = parse_i64_flexible(json.get("TotalPoints")).unwrap_or(0);
                    let total_softcore_points =
                        parse_i64_flexible(json.get("TotalSoftcorePoints")).unwrap_or(0);
                    let rank = parse_i64_flexible(json.get("Rank")).filter(|&r| r > 0);
                    let total_ranked =
                        parse_i64_flexible(json.get("TotalRanked")).filter(|&r| r > 0);
                    let motto = json
                        .get("Motto")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    let rich_presence_msg = json
                        .get("RichPresenceMsg")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    let avatar_url_ra = json
                        .get("UserPic")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(|s| {
                            if s.starts_with("http://") || s.starts_with("https://") {
                                s.to_string()
                            } else if s.starts_with('/') {
                                format!("https://media.retroachievements.org{}", s)
                            } else {
                                format!("https://media.retroachievements.org/{}", s)
                            }
                        });

                    let mut awarded_achievements = 0i64;
                    let mut mastered_games = 0i64;
                    if let Some(awarded_obj) = json.get("Awarded").and_then(|v| v.as_object()) {
                        for (_gid, entry) in awarded_obj {
                            let achieved = parse_i64_flexible(entry.get("NumAchieved")).unwrap_or(0);
                            let achieved_hc =
                                parse_i64_flexible(entry.get("NumAchievedHardcore")).unwrap_or(0);
                            let possible =
                                parse_i64_flexible(entry.get("NumPossibleAchievements"))
                                    .unwrap_or(0);
                            awarded_achievements += achieved.max(achieved_hc);
                            if possible > 0 && (achieved_hc >= possible || achieved >= possible) {
                                mastered_games += 1;
                            }
                        }
                    }

                    PersonalRaData {
                        ra_username: uname.to_string(),
                        ra_linked: true,
                        total_points,
                        total_softcore_points,
                        rank,
                        total_ranked,
                        awarded_achievements,
                        mastered_games,
                        rich_presence_msg,
                        motto,
                        avatar_url_ra,
                        last_synced_at: Some(Utc::now().to_rfc3339()),
                    }
                }
            }
            Err(e) => {
                warn!("Failed to parse RA user summary for {}: {}", uname, e);
                PersonalRaData {
                    ra_username: uname.to_string(),
                    ra_linked: false,
                    ..Default::default()
                }
            }
        },
        Ok(resp) => {
            warn!(
                "RetroAchievements API_GetUserSummary HTTP {} for {}",
                resp.status(),
                uname
            );
            PersonalRaData {
                ra_username: uname.to_string(),
                ra_linked: false,
                ..Default::default()
            }
        }
        Err(e) => {
            warn!("RetroAchievements API_GetUserSummary error for {}: {}", uname, e);
            PersonalRaData {
                ra_username: uname.to_string(),
                ra_linked: false,
                ..Default::default()
            }
        }
    };

    if fetched.ra_linked {
        if let Ok(mut cache) = personal_ra_cache().lock() {
            cache.insert(
                cache_key,
                CachedPersonalRa {
                    fetched_at: Instant::now(),
                    data: fetched.clone(),
                },
            );
        }
    }

    fetched
}

pub async fn build_profile_ra_summary(
    http: &reqwest::Client,
    pool: &DbPool,
    master_secret: &str,
    user_ra_username: Option<&str>,
    user_ra_api_key: Option<&str>,
    force_refresh: bool,
) -> ProfileRaSummary {
    let (library_ra_games, library_ra_achievements, library_ra_points): (i64, i64, i64) = pool
        .get()
        .ok()
        .and_then(|conn| {
            conn.query_row(
                "SELECT
                    COALESCE(SUM(CASE WHEN ra_game_id IS NOT NULL AND ra_achievements_count > 0 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN ra_game_id IS NOT NULL THEN ra_achievements_count ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN ra_game_id IS NOT NULL THEN ra_points ELSE 0 END), 0)
                 FROM games",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok()
        })
        .unwrap_or((0, 0, 0));

    // Per-user isolation: NEVER leak global/another user's RA username or stats.
    let effective_ra_user = user_ra_username
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(ref uname) = effective_ra_user {
        // Prefer the user's own API key; only fall back to legacy global settings.ra_api_key
        // when the user explicitly configured their own ra_username.
        let effective_api_key = user_ra_api_key
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                crate::db::get_settings(pool, master_secret)
                    .ok()
                    .map(|s| s.ra_api_key.trim().to_string())
                    .filter(|s| !s.is_empty())
            });

        if let Some(api_key) = effective_api_key {
            let personal = fetch_personal_ra_summary(http, &api_key, uname, force_refresh).await;
            return ProfileRaSummary {
                library_ra_games,
                library_ra_achievements,
                library_ra_points,
                ra_username: Some(personal.ra_username),
                ra_linked: personal.ra_linked,
                total_points: personal.total_points,
                total_softcore_points: personal.total_softcore_points,
                rank: personal.rank,
                total_ranked: personal.total_ranked,
                awarded_achievements: personal.awarded_achievements,
                mastered_games: personal.mastered_games,
                rich_presence_msg: personal.rich_presence_msg,
                motto: personal.motto,
                avatar_url_ra: personal.avatar_url_ra,
                last_synced_at: personal.last_synced_at,
            };
        }
    }

    ProfileRaSummary {
        library_ra_games,
        library_ra_achievements,
        library_ra_points,
        ra_username: effective_ra_user,
        ra_linked: false,
        ..Default::default()
    }
}

#[allow(dead_code)]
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
    ra_api_key_override: Option<&str>,
) -> Result<(Option<i64>, i64, i64)> {
    let api_key = ra_api_key_override
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| crate::security::resolve_any_ra_api_key(pool, master_secret))
        .ok_or_else(|| {
            anyhow!("Clé API RetroAchievements non configurée (rendez-vous dans votre Profil)")
        })?;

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

    let list = get_console_game_list(http, pool, &api_key, ra_console_id).await?;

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
        urlencoding::encode(&api_key)
    );

    let mut ach_count = entry.num_achievements.unwrap_or(0);
    let mut total_points = entry.points.unwrap_or(0);
    let mut achievements: Vec<(i64, String, String, i64, Option<String>, i64)> = Vec::new();
    let mut extended_ok = false;

    match http
        .get(&ext_url)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(json) = resp.json::<Value>().await {
                if let Some(ach_map) = json.get("Achievements").and_then(|v| v.as_object()) {
                    extended_ok = true;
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
        Ok(resp) => warn!(
            "RetroAchievements API_GetGameExtended HTTP {} for game {}",
            resp.status(),
            entry.id
        ),
    }

    let conn = pool.get()?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE games SET ra_game_id = ?1, ra_achievements_count = ?2, ra_points = ?3, ra_checked = 1, updated_at = ?4 WHERE id = ?5",
        params![entry.id, ach_count, total_points, now, game_id],
    )?;

    if extended_ok {
        conn.execute("DELETE FROM ra_achievements WHERE game_id = ?1", params![game_id])?;
        for (ra_id, t, d, pts, badge, order) in achievements {
            conn.execute(
                "INSERT INTO ra_achievements (game_id, ra_id, title, description, points, badge_url, display_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![game_id, ra_id, t, d, pts, badge, order],
            )?;
        }
    }

    info!(
        "Matched game {} with RetroAchievements ID {} ({} achievements, {} pts)",
        game_id, entry.id, ach_count, total_points
    );

    Ok((Some(entry.id), ach_count, total_points))
}
