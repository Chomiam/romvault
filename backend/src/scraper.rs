use anyhow::{anyhow, Result};
use chrono::Utc;
use rusqlite::params;
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::OnceLock;
use tokio::sync::{Mutex, Semaphore};
use tracing::{info, warn};

use crate::db::DbPool;
use crate::models::{AppSettings, IgdbTestResult, ScreenScraperTestResult};
use crate::systems::{find_system, find_system_by_screenscraper_id};

/// ScreenScraper API v2 ToS compliance:
/// - Strict 1 concurrent request by default (respects free `maxthreads = 1`)
/// - Minimum 1200ms spacing between requests
/// - Global circuit breaker on HTTP 423 / 426 / 429 / 430 / 431
static SS_SEMAPHORE: OnceLock<Semaphore> = OnceLock::new();
static SS_LAST_REQ: OnceLock<Mutex<i64>> = OnceLock::new();
static SS_COOLDOWN_UNTIL: AtomicI64 = AtomicI64::new(0);

fn ss_semaphore() -> &'static Semaphore {
    SS_SEMAPHORE.get_or_init(|| Semaphore::new(1))
}

fn ss_last_req() -> &'static Mutex<i64> {
    SS_LAST_REQ.get_or_init(|| Mutex::new(0))
}

pub fn ss_cooldown_remaining_secs() -> i64 {
    let until = SS_COOLDOWN_UNTIL.load(Ordering::Relaxed);
    let now = Utc::now().timestamp();
    (until - now).max(0)
}

fn trigger_ss_cooldown(status_code: u16) -> String {
    let now = Utc::now().timestamp();
    let (secs, msg) = match status_code {
        430 => (3600, "Quota journalier ScreenScraper atteint (HTTP 430) — pause automatique"),
        423 => (900, "Serveurs ScreenScraper fermés ou surchargés (HTTP 423) — pause 15 min"),
        429 => (60, "Limite de threads/requêtes ScreenScraper atteinte (HTTP 429) — pause 60s"),
        426 | 431 => (1800, "Restriction API ScreenScraper (HTTP 426/431) — pause 30 min"),
        _ => (0, ""),
    };
    if secs > 0 {
        SS_COOLDOWN_UNTIL.store(now + secs, Ordering::Relaxed);
        warn!("ScreenScraper circuit breaker triggered: {}", msg);
    }
    msg.to_string()
}

async fn acquire_ss_slot() -> Result<tokio::sync::SemaphorePermit<'static>> {
    let rem = ss_cooldown_remaining_secs();
    if rem > 0 {
        return Err(anyhow!(
            "Pause automatique ScreenScraper active ({}s restantes) pour respecter les conditions d'utilisation.",
            rem
        ));
    }
    let permit = ss_semaphore()
        .acquire()
        .await
        .map_err(|_| anyhow!("Erreur interne sémaphore ScreenScraper"))?;

    let mut last = ss_last_req().lock().await;
    let now_ms = Utc::now().timestamp_millis();
    let elapsed = now_ms - *last;
    if elapsed < 1200 {
        tokio::time::sleep(std::time::Duration::from_millis((1200 - elapsed) as u64)).await;
    }
    *last = Utc::now().timestamp_millis();
    Ok(permit)
}

fn detect_ss_romtype(filename: &str) -> &'static str {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "iso" | "chd" | "cue" | "bin" | "img" | "rvz" | "wbfs" | "gcm" | "gcz" | "cso" | "cdi"
        | "gdi" | "pbp" | "nsp" | "xci" | "nsz" | "xcz" | "wua" | "wux" | "wud" => "iso",
        _ => "rom",
    }
}

#[derive(Debug, Clone)]
pub struct ScrapedGameInfo {
    pub screenscraper_id: Option<String>,
    pub detected_system_id: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub release_date: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genre: Option<String>,
    pub players: Option<String>,
    pub rating: Option<f64>,
    pub region: Option<String>,
    pub languages: Option<String>,
    pub box_art_remote: Option<String>,
    pub screenshot_remote: Option<String>,
    pub fanart_remote: Option<String>,
    pub wheel_remote: Option<String>,
}

pub fn has_screenscraper_creds(settings: &AppSettings) -> bool {
    !settings.ss_user.trim().is_empty() && !settings.ss_password.trim().is_empty()
}

pub fn has_screenscraper_dev_creds(settings: &AppSettings) -> bool {
    !settings.ss_dev_id.trim().is_empty() && !settings.ss_dev_password.trim().is_empty()
}

fn base_ss_params(settings: &AppSettings) -> Vec<(&'static str, String)> {
    let mut params_vec: Vec<(&'static str, String)> = vec![
        ("softname", "RomVault".to_string()),
        ("output", "json".to_string()),
        ("ssid", settings.ss_user.trim().to_string()),
        ("sspassword", settings.ss_password.clone()),
    ];
    if has_screenscraper_dev_creds(settings) {
        params_vec.push(("devid", settings.ss_dev_id.trim().to_string()));
        params_vec.push(("devpassword", settings.ss_dev_password.clone()));
    }
    params_vec
}

pub async fn test_screenscraper_connection(
    http: &reqwest::Client,
    settings: &AppSettings,
) -> ScreenScraperTestResult {
    if !has_screenscraper_creds(settings) {
        return ScreenScraperTestResult {
            ok: false,
            message: "Veuillez renseigner votre identifiant et votre mot de passe ScreenScraper."
                .to_string(),
            username: None,
            level: None,
            max_threads: None,
            requests_today: None,
            max_requests_per_day: None,
        };
    }

    if !has_screenscraper_dev_creds(settings) {
        return ScreenScraperTestResult {
            ok: false,
            message: "Identifiants utilisateur enregistrés et chiffrés, mais l'API v2 de ScreenScraper exige aussi des clés Développeur (devid / devpassword) sur chaque requête. Renseignez-les dans « Clés API Développeur (requis par ScreenScraper API v2) » ci-dessous (gratuits via le Discord ScreenScraper). En attendant, le scraping automatique de jaquettes via Libretro Thumbnails reste actif !".to_string(),
            username: Some(settings.ss_user.clone()),
            level: None,
            max_threads: None,
            requests_today: None,
            max_requests_per_day: None,
        };
    }

    let params_vec = base_ss_params(settings);
    let resp = match http
        .get("https://api.screenscraper.fr/api2/ssuserInfos.php")
        .query(&params_vec)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return ScreenScraperTestResult {
                ok: false,
                message: format!("Impossible de joindre ScreenScraper : {}", e),
                username: None,
                level: None,
                max_threads: None,
                requests_today: None,
                max_requests_per_day: None,
            };
        }
    };

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();

    if !status.is_success() {
        let friendly = match status.as_u16() {
            401 | 403 => {
                if body.to_lowercase().contains("dev") {
                    "Identifiants refusés par ScreenScraper (API dev requise ou identifiants invalides)."
                        .to_string()
                } else {
                    "Identifiant ou mot de passe ScreenScraper invalide.".to_string()
                }
            }
            429 | 430 => "Quota de requêtes ScreenScraper atteint pour aujourd'hui.".to_string(),
            423 => "Serveurs ScreenScraper temporairement fermés ou surchargés.".to_string(),
            _ => format!("Erreur ScreenScraper (HTTP {}) : {}", status.as_u16(), body.chars().take(160).collect::<String>()),
        };
        return ScreenScraperTestResult {
            ok: false,
            message: friendly,
            username: None,
            level: None,
            max_threads: None,
            requests_today: None,
            max_requests_per_day: None,
        };
    }

    let Ok(json) = serde_json::from_str::<Value>(&body) else {
        return ScreenScraperTestResult {
            ok: false,
            message: "Réponse inattendue de ScreenScraper (identifiants invalides ou serveur saturé).".to_string(),
            username: None,
            level: None,
            max_threads: None,
            requests_today: None,
            max_requests_per_day: None,
        };
    };

    let Some(ssuser) = json.get("response").and_then(|r| r.get("ssuser")) else {
        return ScreenScraperTestResult {
            ok: false,
            message: "Impossible de valider le compte ScreenScraper.".to_string(),
            username: None,
            level: None,
            max_threads: None,
            requests_today: None,
            max_requests_per_day: None,
        };
    };

    let get_str = |k: &str| -> Option<String> {
        ssuser.get(k).and_then(|v| {
            v.as_str()
                .map(|s| s.to_string())
                .or_else(|| v.as_i64().map(|n| n.to_string()))
        })
    };

    let username = get_str("id").or_else(|| Some(settings.ss_user.clone()));
    let level = get_str("niveau");
    let max_threads = get_str("maxthreads");
    let requests_today = get_str("requeststoday");
    let max_requests_per_day = get_str("maxrequestsperday");

    ScreenScraperTestResult {
        ok: true,
        message: "Connexion ScreenScraper réussie et identifiants chiffrés enregistrés !".to_string(),
        username,
        level,
        max_threads,
        requests_today,
        max_requests_per_day,
    }
}

fn pick_localized(items: Option<&Vec<Value>>, pref_regions: &[&str], field_key: &str) -> Option<String> {
    let list = items?;
    for pref in pref_regions {
        for item in list {
            let key = item
                .get(field_key)
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if key.eq_ignore_ascii_case(pref) {
                if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
                    let t = text.trim();
                    if !t.is_empty() {
                        return Some(t.to_string());
                    }
                }
            }
        }
    }
    for item in list {
        if let Some(text) = item.get("text").and_then(|v| v.as_str()) {
            let t = text.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

fn pick_media(medias: Option<&Vec<Value>>, media_type: &str, pref_regions: &[&str]) -> Option<String> {
    let list = medias?;
    for pref in pref_regions {
        for m in list {
            let t = m.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let r = m.get("region").and_then(|v| v.as_str()).unwrap_or("");
            if t == media_type && r.eq_ignore_ascii_case(pref) {
                if let Some(url) = m.get("url").and_then(|v| v.as_str()) {
                    if !url.is_empty() {
                        return Some(url.to_string());
                    }
                }
            }
        }
    }
    for m in list {
        let t = m.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if t == media_type {
            if let Some(url) = m.get("url").and_then(|v| v.as_str()) {
                if !url.is_empty() {
                    return Some(url.to_string());
                }
            }
        }
    }
    None
}

fn normalize_match_title(s: &str) -> String {
    crate::content_kind::fold_accents_and_symbols(s)
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn score_title_similarity(query: &str, candidate: &str) -> f64 {
    let q = normalize_match_title(query);
    let c = normalize_match_title(candidate);
    if q.is_empty() || c.is_empty() {
        return 0.0;
    }
    if q == c {
        return 1.0;
    }
    let q_words: std::collections::HashSet<&str> = q.split_whitespace().collect();
    let c_words: std::collections::HashSet<&str> = c.split_whitespace().collect();
    let inter = q_words.intersection(&c_words).count() as f64;
    let union = q_words.union(&c_words).count().max(1) as f64;
    let jaccard = inter / union;
    if c.starts_with(&q) || q.starts_with(&c) {
        // Prefer closer-length titles over bundles like "Pokémon Sword + Pokémon Sword Expansion Pass"
        return 0.70 + 0.20 * jaccard;
    }
    jaccard
}

#[cfg(test)]
mod title_similarity_tests {
    use super::*;

    #[test]
    fn pokemon_sword_exact_beats_expansion_bundle() {
        let exact = score_title_similarity("Pokemon Sword", "Pokémon Sword");
        let bundle = score_title_similarity(
            "Pokemon Sword",
            "Pokémon Sword + Pokémon Sword Expansion Pass",
        );
        assert_eq!(exact, 1.0);
        assert!(exact > bundle, "exact ({}) should beat bundle ({})", exact, bundle);
    }
}

fn map_ss_region_code(raw: &str) -> Option<&'static str> {
    match raw.to_lowercase().as_str() {
        "eu" | "eur" => Some("EU"),
        "fr" | "fra" => Some("FR"),
        "us" | "usa" => Some("US"),
        "jp" | "jpn" => Some("JP"),
        "wor" | "world" => Some("WOR"),
        "uk" | "gb" => Some("UK"),
        "de" | "ger" => Some("DE"),
        "es" | "spa" => Some("ES"),
        "it" | "ita" => Some("IT"),
        "au" | "aus" => Some("AU"),
        "kr" | "kor" => Some("KR"),
        "cn" | "chn" => Some("CN"),
        _ => None,
    }
}

fn parse_jeu_object(jeu: &Value, settings: &AppSettings) -> ScrapedGameInfo {
    let lang_pref = [settings.ss_language.as_str(), "fr", "en", "us"];
    let reg_pref = [settings.ss_region.as_str(), "eu", "fr", "wor", "us", "ss", "jp"];

    let ss_id = jeu
        .get("id")
        .and_then(|v| v.as_str().map(|s| s.to_string()).or_else(|| v.as_u64().map(|n| n.to_string())));

    let detected_system_id = jeu
        .get("systeme")
        .and_then(|s| s.get("id"))
        .and_then(|v| v.as_str().and_then(|s| s.parse::<u32>().ok()).or_else(|| v.as_u64().map(|n| n as u32)))
        .and_then(|sid| find_system_by_screenscraper_id(sid).map(|sys| sys.id.to_string()));

    let title = pick_localized(jeu.get("noms").and_then(|v| v.as_array()), &reg_pref, "region");
    let description = pick_localized(jeu.get("synopsis").and_then(|v| v.as_array()), &lang_pref, "langue");
    let release_date = pick_localized(jeu.get("dates").and_then(|v| v.as_array()), &reg_pref, "region");
    let developer = jeu.get("developpeur").and_then(|v| v.get("text")).and_then(|v| v.as_str()).map(|s| s.to_string());
    let publisher = jeu.get("editeur").and_then(|v| v.get("text")).and_then(|v| v.as_str()).map(|s| s.to_string());
    let players = jeu.get("joueurs").and_then(|v| v.get("text")).and_then(|v| v.as_str()).map(|s| s.to_string());

    let rating = jeu
        .get("note")
        .and_then(|v| v.get("text"))
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .map(|n| ((n / 20.0) * 5.0 * 10.0).round() / 10.0); // ScreenScraper is /20 -> normalize to /5

    // Extract up to 2 localized genres ("Combat / Action")
    let genre = jeu
        .get("genres")
        .and_then(|v| v.as_array())
        .map(|arr| {
            let mut gs: Vec<String> = Vec::new();
            for g in arr.iter().take(2) {
                if let Some(noms) = g.get("noms").and_then(|v| v.as_array()) {
                    if let Some(lbl) = pick_localized(Some(noms), &lang_pref, "langue") {
                        if !gs.contains(&lbl) {
                            gs.push(lbl);
                        }
                    }
                }
            }
            gs.join(" / ")
        })
        .filter(|s| !s.is_empty());

    // Extract actual matched ROM region & languages from `jeu.rom` when available
    let rom_region = jeu
        .get("rom")
        .and_then(|r| r.get("regions"))
        .and_then(|r| r.get("regions_shortname"))
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().and_then(map_ss_region_code))
                .next()
        })
        .map(|s| s.to_string());

    let rom_languages = jeu
        .get("rom")
        .and_then(|r| r.get("langues"))
        .and_then(|r| r.get("langues_shortname"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            let mut langs: Vec<String> = Vec::new();
            for v in arr {
                if let Some(code) = v.as_str() {
                    let up = code.trim().to_uppercase();
                    if up.len() == 2 && !langs.contains(&up) {
                        langs.push(up);
                    }
                }
            }
            langs.join(",")
        })
        .filter(|s| !s.is_empty());

    let medias = jeu.get("medias").and_then(|v| v.as_array());
    let box_art_remote = pick_media(medias, "box-2D", &reg_pref)
        .or_else(|| pick_media(medias, "box-3D", &reg_pref))
        .or_else(|| pick_media(medias, "mixrbv2", &reg_pref));
    let screenshot_remote = pick_media(medias, "ss", &reg_pref)
        .or_else(|| pick_media(medias, "sstitle", &reg_pref));
    let fanart_remote = pick_media(medias, "fanart", &reg_pref)
        .or_else(|| pick_media(medias, "screenmarquee", &reg_pref));
    let wheel_remote = pick_media(medias, "wheel-hd", &reg_pref)
        .or_else(|| pick_media(medias, "wheel", &reg_pref))
        .or_else(|| pick_media(medias, "wheel-steel", &reg_pref));

    ScrapedGameInfo {
        screenscraper_id: ss_id,
        detected_system_id,
        title,
        description,
        release_date,
        developer,
        publisher,
        genre,
        players,
        rating,
        region: rom_region,
        languages: rom_languages,
        box_art_remote,
        screenshot_remote,
        fanart_remote,
        wheel_remote,
    }
}

pub async fn query_screenscraper_by_rom(
    http: &reqwest::Client,
    settings: &AppSettings,
    system_id: Option<&str>,
    filename: &str,
    file_size: i64,
    crc32: Option<&str>,
    md5: Option<&str>,
    sha1: Option<&str>,
) -> Result<Option<ScrapedGameInfo>> {
    if !has_screenscraper_creds(settings) {
        return Ok(None);
    }

    let _permit = acquire_ss_slot().await?;
    let mut params_vec = base_ss_params(settings);
    params_vec.push(("romtype", detect_ss_romtype(filename).to_string()));
    params_vec.push(("romnom", filename.to_string()));
    if let Some(sys_id) = system_id {
        if let Some(sys) = find_system(sys_id) {
            if let Some(ss_sys) = sys.screenscraper_id {
                params_vec.push(("systemeid", ss_sys.to_string()));
            }
        }
    }
    if file_size > 0 {
        params_vec.push(("romtaille", file_size.to_string()));
    }
    if let Some(c) = crc32 {
        if !c.is_empty() {
            params_vec.push(("crc", c.to_string()));
        }
    }
    if let Some(m) = md5 {
        if !m.is_empty() {
            params_vec.push(("md5", m.to_string()));
        }
    }
    if let Some(s) = sha1 {
        if !s.is_empty() {
            params_vec.push(("sha1", s.to_string()));
        }
    }

    let resp = http
        .get("https://api.screenscraper.fr/api2/jeuInfos.php")
        .query(&params_vec)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await?;

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        warn!("ScreenScraper jeuInfos status: {}", resp.status());
        if matches!(code, 423 | 426 | 429 | 430 | 431) {
            let msg = trigger_ss_cooldown(code);
            return Err(anyhow!(msg));
        }
        return Ok(None);
    }

    let json: Value = resp.json().await?;
    if let Some(jeu) = json.get("response").and_then(|r| r.get("jeu")) {
        return Ok(Some(parse_jeu_object(jeu, settings)));
    }
    Ok(None)
}

pub async fn query_screenscraper_by_name(
    http: &reqwest::Client,
    settings: &AppSettings,
    system_id: Option<&str>,
    query: &str,
) -> Result<Option<ScrapedGameInfo>> {
    if !has_screenscraper_creds(settings) {
        return Ok(None);
    }

    let _permit = acquire_ss_slot().await?;
    let mut params_vec = base_ss_params(settings);
    params_vec.push(("recherche", query.to_string()));
    if let Some(sys_id) = system_id {
        if let Some(sys) = find_system(sys_id) {
            if let Some(ss_sys) = sys.screenscraper_id {
                params_vec.push(("systemeid", ss_sys.to_string()));
            }
        }
    }

    let resp = http
        .get("https://api.screenscraper.fr/api2/jeuRecherche.php")
        .query(&params_vec)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await?;

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        if matches!(code, 423 | 426 | 429 | 430 | 431) {
            let msg = trigger_ss_cooldown(code);
            return Err(anyhow!(msg));
        }
        return Ok(None);
    }

    let json: Value = resp.json().await?;
    if let Some(jeux) = json
        .get("response")
        .and_then(|r| r.get("jeux"))
        .and_then(|v| v.as_array())
    {
        // Score all candidates by best localized title match so sequels/spin-offs don't win blindly
        let mut best_jeu: Option<&Value> = None;
        let mut best_score = -1.0_f64;
        for jeu in jeux.iter().take(12) {
            let mut local_best = 0.0_f64;
            if let Some(noms) = jeu.get("noms").and_then(|v| v.as_array()) {
                for n in noms {
                    if let Some(t) = n.get("text").and_then(|v| v.as_str()) {
                        let sc = score_title_similarity(query, t);
                        if sc > local_best {
                            local_best = sc;
                        }
                    }
                }
            }
            if local_best > best_score {
                best_score = local_best;
                best_jeu = Some(jeu);
            }
        }
        if let Some(chosen) = best_jeu.or_else(|| jeux.first()) {
            return Ok(Some(parse_jeu_object(chosen, settings)));
        }
    }

    Ok(None)
}

/// Fetch rich media gallery variants directly from ScreenScraper (`box-2D`, `box-3D`, `mixrbv2`,
/// `ss`, `sstitle`, `fanart`, `wheel-hd`, `screenmarquee`) across regions.
async fn query_screenscraper_media_gallery(
    http: &reqwest::Client,
    settings: &AppSettings,
    system_id: Option<&str>,
    query: &str,
) -> Vec<MediaCandidate> {
    if !has_screenscraper_creds(settings)
        || !has_screenscraper_dev_creds(settings)
        || ss_cooldown_remaining_secs() > 0
    {
        return Vec::new();
    }
    let Ok(_permit) = acquire_ss_slot().await else {
        return Vec::new();
    };

    let mut params_vec = base_ss_params(settings);
    params_vec.push(("recherche", query.to_string()));
    if let Some(sys_id) = system_id {
        if let Some(sys) = find_system(sys_id) {
            if let Some(ss_sys) = sys.screenscraper_id {
                params_vec.push(("systemeid", ss_sys.to_string()));
            }
        }
    }

    let Ok(resp) = http
        .get("https://api.screenscraper.fr/api2/jeuRecherche.php")
        .query(&params_vec)
        .timeout(std::time::Duration::from_secs(18))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        if matches!(code, 423 | 426 | 429 | 430 | 431) {
            let _ = trigger_ss_cooldown(code);
        }
        return Vec::new();
    }
    let Ok(json) = resp.json::<Value>().await else {
        return Vec::new();
    };
    let Some(jeux) = json
        .get("response")
        .and_then(|r| r.get("jeux"))
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };

    // Pick best-matching game
    let best_jeu = jeux
        .iter()
        .take(10)
        .max_by(|a, b| {
            let score_of = |j: &Value| {
                j.get("noms")
                    .and_then(|v| v.as_array())
                    .map(|noms| {
                        noms.iter()
                            .filter_map(|n| n.get("text").and_then(|v| v.as_str()))
                            .map(|t| score_title_similarity(query, t))
                            .fold(0.0_f64, f64::max)
                    })
                    .unwrap_or(0.0)
            };
            score_of(a)
                .partial_cmp(&score_of(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .or_else(|| jeux.first());

    let Some(medias) = best_jeu.and_then(|j| j.get("medias")).and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    let wanted = [
        ("box-2D", "box", "Jaquette 2D"),
        ("box-3D", "box", "Boîte 3D"),
        ("mixrbv2", "box", "Mix v2"),
        ("fanart", "fanart", "Fanart HD"),
        ("screenmarquee", "fanart", "Marquee"),
        ("ss", "ss", "Capture in-game"),
        ("sstitle", "ss", "Écran titre"),
        ("wheel-hd", "fanart", "Logo Wheel HD"),
    ];
    let pref_regions = [settings.ss_region.as_str(), "fr", "eu", "wor", "us", "jp", "ss"];

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for (mtype, skind, label) in wanted {
        let mut hits = 0usize;
        for reg in pref_regions {
            for m in medias {
                let t = m.get("type").and_then(|v| v.as_str()).unwrap_or("");
                let r = m.get("region").and_then(|v| v.as_str()).unwrap_or("");
                if t == mtype && r.eq_ignore_ascii_case(reg) {
                    if let Some(u) = m.get("url").and_then(|v| v.as_str()) {
                        if !u.is_empty() && seen.insert(u.to_string()) {
                            out.push(MediaCandidate {
                                url: u.to_string(),
                                label: format!("{} ({})", label, r.to_uppercase()),
                                source: "ScreenScraper".to_string(),
                                suggested_kind: skind.to_string(),
                            });
                            hits += 1;
                            if hits >= 2 {
                                break;
                            }
                        }
                    }
                }
            }
            if hits >= 2 {
                break;
            }
        }
    }

    out
}

async fn download_media_to_local(
    http: &reqwest::Client,
    url: &str,
    media_root: &Path,
    system_id: &str,
    game_id: i64,
    kind: &str,
) -> Option<String> {
    let sys_dir = media_root.join(system_id);
    let _ = std::fs::create_dir_all(&sys_dir);

    let resp = http
        .get(url)
        .timeout(std::time::Duration::from_secs(25))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }

    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/png")
        .to_lowercase();

    let ext = if ct.contains("jpeg") || ct.contains("jpg") {
        "jpg"
    } else if ct.contains("webp") {
        "webp"
    } else {
        "png"
    };

    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() {
        return None;
    }

    let fname = format!("{}_{}.{}", game_id, kind, ext);
    let dest = sys_dir.join(&fname);
    std::fs::write(&dest, &bytes).ok()?;
    Some(format!("/media/{}/{}", system_id, fname))
}

fn libretro_github_repo(system_id: &str) -> Option<&'static str> {
    match system_id {
        "nes" => Some("Nintendo_-_Nintendo_Entertainment_System"),
        "fds" => Some("Nintendo_-_Family_Computer_Disk_System"),
        "snes" => Some("Nintendo_-_Super_Nintendo_Entertainment_System"),
        "n64" => Some("Nintendo_-_Nintendo_64"),
        "gc" => Some("Nintendo_-_GameCube"),
        "wii" => Some("Nintendo_-_Wii"),
        "wiiu" => Some("Nintendo_-_Wii_U"),
        "switch" => Some("Nintendo_-_Nintendo_Switch"),
        "gb" => Some("Nintendo_-_Game_Boy"),
        "gbc" => Some("Nintendo_-_Game_Boy_Color"),
        "gba" => Some("Nintendo_-_Game_Boy_Advance"),
        "nds" => Some("Nintendo_-_Nintendo_DS"),
        "n3ds" => Some("Nintendo_-_Nintendo_3DS"),
        "virtualboy" => Some("Nintendo_-_Virtual_Boy"),
        "mastersystem" => Some("Sega_-_Master_System_-_Mark_III"),
        "megadrive" => Some("Sega_-_Mega_Drive_-_Genesis"),
        "segacd" => Some("Sega_-_Mega-CD_-_Sega_CD"),
        "sega32x" => Some("Sega_-_32X"),
        "saturn" => Some("Sega_-_Saturn"),
        "dreamcast" => Some("Sega_-_Dreamcast"),
        "gamegear" => Some("Sega_-_Game_Gear"),
        "psx" => Some("Sony_-_PlayStation"),
        "ps2" => Some("Sony_-_PlayStation_2"),
        "ps3" => Some("Sony_-_PlayStation_3"),
        "psp" => Some("Sony_-_PlayStation_Portable"),
        "psvita" => Some("Sony_-_PlayStation_Vita"),
        "xbox" => Some("Microsoft_-_Xbox"),
        "xbox360" => Some("Microsoft_-_Xbox_360"),
        "pcengine" => Some("NEC_-_PC_Engine_-_TurboGrafx_16"),
        "pcenginecd" => Some("NEC_-_PC_Engine_CD_-_TurboGrafx-CD"),
        "neogeo" => Some("SNK_-_Neo_Geo"),
        "ngp" => Some("SNK_-_Neo_Geo_Pocket"),
        "ngpc" => Some("SNK_-_Neo_Geo_Pocket_Color"),
        "wonderswan" => Some("Bandai_-_WonderSwan"),
        "wonderswancolor" => Some("Bandai_-_WonderSwan_Color"),
        "atari2600" => Some("Atari_-_2600"),
        "atari7800" => Some("Atari_-_7800"),
        "atarilynx" => Some("Atari_-_Lynx"),
        "atarijaguar" => Some("Atari_-_Jaguar"),
        "arcade" | "mame" | "fbneo" => Some("MAME"),
        "amiga" => Some("Commodore_-_Amiga"),
        "c64" => Some("Commodore_-_64"),
        "msx" => Some("Microsoft_-_MSX"),
        _ => None,
    }
}

fn map_hasheous_platform_to_esde(platform_name: &str) -> Option<&'static str> {
    let p = platform_name.to_lowercase();
    if p.contains("super nintendo") || p.contains("snes") || p.contains("super famicom") {
        Some("snes")
    } else if p.contains("famicom disk") {
        Some("fds")
    } else if p.contains("nintendo entertainment system") || p == "nes" {
        Some("nes")
    } else if p.contains("nintendo 64") {
        Some("n64")
    } else if p.contains("gamecube") {
        Some("gc")
    } else if p.contains("wii u") {
        Some("wiiu")
    } else if p.contains("wii") {
        Some("wii")
    } else if p.contains("switch") {
        Some("switch")
    } else if p.contains("game boy advance") {
        Some("gba")
    } else if p.contains("game boy color") {
        Some("gbc")
    } else if p.contains("game boy") {
        Some("gb")
    } else if p.contains("3ds") {
        Some("n3ds")
    } else if p.contains("nintendo ds") {
        Some("nds")
    } else if p.contains("virtual boy") {
        Some("virtualboy")
    } else if p.contains("master system") {
        Some("mastersystem")
    } else if p.contains("mega drive") || p.contains("genesis") {
        Some("megadrive")
    } else if p.contains("sega cd") || p.contains("mega-cd") {
        Some("segacd")
    } else if p.contains("32x") {
        Some("sega32x")
    } else if p.contains("saturn") {
        Some("saturn")
    } else if p.contains("dreamcast") {
        Some("dreamcast")
    } else if p.contains("game gear") {
        Some("gamegear")
    } else if p.contains("playstation 2") || p.contains("ps2") {
        Some("ps2")
    } else if p.contains("playstation 3") || p.contains("ps3") {
        Some("ps3")
    } else if p.contains("playstation portable") || p.contains("psp") {
        Some("psp")
    } else if p.contains("vita") {
        Some("psvita")
    } else if p.contains("playstation") {
        Some("psx")
    } else if p.contains("xbox 360") {
        Some("xbox360")
    } else if p.contains("xbox") {
        Some("xbox")
    } else if p.contains("pc engine cd") || p.contains("turbografx-cd") {
        Some("pcenginecd")
    } else if p.contains("pc engine") || p.contains("turbografx") {
        Some("pcengine")
    } else if p.contains("neo geo pocket color") {
        Some("ngpc")
    } else if p.contains("neo geo pocket") {
        Some("ngp")
    } else if p.contains("neo geo") {
        Some("neogeo")
    } else if p.contains("wonderswan color") {
        Some("wonderswancolor")
    } else if p.contains("wonderswan") {
        Some("wonderswan")
    } else if p.contains("atari 2600") {
        Some("atari2600")
    } else if p.contains("atari 7800") {
        Some("atari7800")
    } else if p.contains("lynx") {
        Some("atarilynx")
    } else if p.contains("jaguar") {
        Some("atarijaguar")
    } else if p.contains("arcade") || p.contains("mame") {
        Some("arcade")
    } else if p.contains("amiga") {
        Some("amiga")
    } else if p.contains("commodore 64") {
        Some("c64")
    } else if p.contains("msx") {
        Some("msx")
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub struct HasheousMatch {
    pub title: String,
    pub system_id: Option<String>,
    pub ra_game_id: Option<i64>,
    pub region: Option<String>,
    pub languages: Option<String>,
}

/// Free, no-API-key ROM hash lookup via Hasheous (https://hasheous.org)
pub async fn lookup_hasheous_by_hash(
    http: &reqwest::Client,
    md5: Option<&str>,
    sha1: Option<&str>,
    crc32: Option<&str>,
) -> Option<HasheousMatch> {
    let mut payload = serde_json::Map::new();
    if let Some(m) = md5 {
        if !m.trim().is_empty() {
            payload.insert("mD5".to_string(), Value::String(m.trim().to_lowercase()));
        }
    }
    if let Some(s) = sha1 {
        if !s.trim().is_empty() {
            payload.insert("sHA1".to_string(), Value::String(s.trim().to_lowercase()));
        }
    }
    if let Some(c) = crc32 {
        if !c.trim().is_empty() {
            payload.insert("cRC".to_string(), Value::String(c.trim().to_lowercase()));
        }
    }
    if payload.is_empty() {
        return None;
    }

    let resp = http
        .post("https://hasheous.org/api/v1/Lookup/ByHash?returnAllSources=true&returnFields=Metadata,Attributes")
        .json(&Value::Object(payload))
        .timeout(std::time::Duration::from_secs(12))
        .send()
        .await
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let json: Value = resp.json().await.ok()?;
    let title = json
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;

    let system_id = json
        .get("platform")
        .and_then(|p| p.get("name"))
        .and_then(|v| v.as_str())
        .and_then(map_hasheous_platform_to_esde)
        .map(|s| s.to_string());

    let ra_game_id = json
        .get("metadata")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter().find_map(|m| {
                let src = m.get("source").and_then(|s| s.as_str()).unwrap_or("");
                if src.eq_ignore_ascii_case("RetroAchievements") {
                    m.get("id")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<i64>().ok())
                } else {
                    None
                }
            })
        });

    // Extract region / languages from Hasheous attributes (e.g. No-Intro/Redump ROM name or Region/Language attrs)
    let mut reg_lang = crate::region_detect::RegionLangInfo::default();
    if let Some(attrs) = json.get("attributes").and_then(|v| v.as_array()) {
        for a in attrs {
            let name = a.get("attributeName").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
            let val = a.get("value").and_then(|v| v.as_str()).unwrap_or("");
            if val.is_empty() {
                continue;
            }
            if name.contains("region") || name.contains("name") || name.contains("lang") {
                let parsed = crate::region_detect::detect_from_filename(&format!("({})", val));
                if reg_lang.region.is_none() {
                    reg_lang.region = parsed.region;
                }
                if reg_lang.languages.is_none() {
                    reg_lang.languages = parsed.languages;
                }
            }
        }
    }

    Some(HasheousMatch {
        title,
        system_id,
        ra_game_id,
        region: reg_lang.region,
        languages: reg_lang.languages,
    })
}

/// Free, no-API-key synopsis + fallback image from Wikipedia (FR preferred, EN fallback)
async fn fetch_wikipedia_info(
    http: &reqwest::Client,
    lang: &str,
    title: &str,
    console_short: &str,
) -> Option<(String, Option<String>)> {
    let base = format!("https://{}.wikipedia.org/w/api.php", lang);
    let suffix = if lang == "fr" { "jeu vidéo" } else { "video game" };
    let search_q = format!("{} {} {}", title, console_short, suffix);

    let search_resp = http
        .get(&base)
        .query(&[
            ("action", "query"),
            ("list", "search"),
            ("srsearch", search_q.as_str()),
            ("format", "json"),
            ("srlimit", "3"),
        ])
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .ok()?;

    if !search_resp.status().is_success() {
        return None;
    }

    let search_json: Value = search_resp.json().await.ok()?;
    let results = search_json
        .get("query")
        .and_then(|q| q.get("search"))
        .and_then(|s| s.as_array())?;

    // Guard against unrelated Wikipedia matches (e.g. Tetris for Pokémon Legends Z-A):
    // Require at least half of the meaningful words from `title` to appear in the Wikipedia page title.
    let norm_words: Vec<String> = crate::content_kind::normalize_for_matching(title)
        .split_whitespace()
        .filter(|w| w.len() >= 3)
        .map(|s| s.to_string())
        .collect();

    let page_title = results
        .iter()
        .filter_map(|item| item.get("title").and_then(|t| t.as_str()))
        .find(|cand| {
            if norm_words.is_empty() {
                return true;
            }
            let cand_norm = crate::content_kind::normalize_for_matching(cand);
            let hits = norm_words
                .iter()
                .filter(|w| cand_norm.contains(w.as_str()))
                .count();
            hits * 2 >= norm_words.len()
        })?
        .to_string();

    let detail_resp = http
        .get(&base)
        .query(&[
            ("action", "query"),
            ("titles", page_title.as_str()),
            ("prop", "extracts|pageimages"),
            ("exintro", "1"),
            ("explaintext", "1"),
            ("pithumbsize", "600"),
            ("format", "json"),
        ])
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .ok()?;

    if !detail_resp.status().is_success() {
        return None;
    }

    let detail_json: Value = detail_resp.json().await.ok()?;
    let pages = detail_json.get("query")?.get("pages")?.as_object()?;
    let page = pages.values().next()?;
    let extract = page
        .get("extract")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() >= 40)?;

    let thumb = page
        .get("thumbnail")
        .and_then(|t| t.get("source"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    Some((extract, thumb))
}

fn sanitize_libretro_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '&' | '*' | '/' | ':' | '`' | '<' | '>' | '?' | '\\' | '|' | '"' => '_',
            _ => c,
        })
        .collect()
}

fn encode_github_path_segment(s: &str) -> String {
    // GitHub raw URLs expect spaces as %20, but keep parentheses unencoded for readability/compatibility
    urlencoding::encode(s)
        .replace("%28", "(")
        .replace("%29", ")")
}

async fn scrape_libretro_fallback(
    http: &reqwest::Client,
    media_dir: &Path,
    system_id: &str,
    game_id: i64,
    filename: &str,
    title: &str,
) -> (Option<String>, Option<String>) {
    let Some(repo) = libretro_github_repo(system_id) else {
        return (None, None);
    };

    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(title);

    let mut candidates = vec![
        sanitize_libretro_name(stem),
        sanitize_libretro_name(&format!("{} (USA)", title)),
        sanitize_libretro_name(&format!("{} (Europe)", title)),
        sanitize_libretro_name(&format!("{} (France)", title)),
        sanitize_libretro_name(&format!("{} (USA, Europe)", title)),
        sanitize_libretro_name(&format!("{} (World)", title)),
        sanitize_libretro_name(&format!("{} (Europe) (En,Fr,De,Es,It)", title)),
        sanitize_libretro_name(&format!("{} (Japan)", title)),
        sanitize_libretro_name(title),
    ];
    candidates.dedup();

    let mut box_local = None;
    let mut ss_local = None;

    for cand in &candidates {
        let enc_name = encode_github_path_segment(cand);
        if box_local.is_none() {
            let url = format!(
                "https://raw.githubusercontent.com/libretro-thumbnails/{}/master/Named_Boxarts/{}.png",
                repo, enc_name
            );
            box_local =
                download_media_to_local(http, &url, media_dir, system_id, game_id, "box").await;
        }
        if ss_local.is_none() {
            let url = format!(
                "https://raw.githubusercontent.com/libretro-thumbnails/{}/master/Named_Snaps/{}.png",
                repo, enc_name
            );
            ss_local =
                download_media_to_local(http, &url, media_dir, system_id, game_id, "ss").await;
        }
        if box_local.is_some() && ss_local.is_some() {
            break;
        }
    }

    (box_local, ss_local)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MediaCandidate {
    pub url: String,
    pub label: String,
    pub source: String,
    pub suggested_kind: String, // "box" | "ss" | "fanart"
}

/// Search multiple online sources (IGDB if configured, Libretro GitHub, Wikipedia EN/FR
/// with `pilicense=any`, and ScreenScraper if configured) to offer a gallery of selectable media.
pub async fn search_media_candidates(
    http: &reqwest::Client,
    settings: &AppSettings,
    system_id: &str,
    filename: &str,
    query: &str,
) -> Vec<MediaCandidate> {
    let mut results: Vec<MediaCandidate> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    let mut push_unique = |cand: MediaCandidate| {
        if seen.insert(cand.url.clone()) {
            results.push(cand);
        }
    };

    // 0. IGDB API v4 (high-res covers, artworks & screenshots if configured)
    if has_igdb_creds(settings) {
        if let Ok(igdb_games) = query_igdb_games(http, settings, Some(system_id), query, 4).await {
            for g in igdb_games.into_iter().take(3) {
                if let Some(cid) = g.cover_image_id {
                    push_unique(MediaCandidate {
                        url: igdb_image_url(&cid, "t_cover_big_2x"),
                        label: format!("{} — Jaquette", g.name),
                        source: "IGDB".to_string(),
                        suggested_kind: "box".to_string(),
                    });
                }
                for (idx, aid) in g.artwork_image_ids.iter().take(2).enumerate() {
                    push_unique(MediaCandidate {
                        url: igdb_image_url(aid, "t_1080p"),
                        label: format!("{} — Artwork {}", g.name, idx + 1),
                        source: "IGDB".to_string(),
                        suggested_kind: "fanart".to_string(),
                    });
                }
                for (idx, sid) in g.screenshot_image_ids.iter().take(2).enumerate() {
                    push_unique(MediaCandidate {
                        url: igdb_image_url(sid, "t_screenshot_big"),
                        label: format!("{} — Capture {}", g.name, idx + 1),
                        source: "IGDB".to_string(),
                        suggested_kind: "ss".to_string(),
                    });
                }
            }
        }
    }

    // 1. Libretro Thumbnails (GitHub) — check Boxarts, Snaps, Titles across region variants via HEAD
    if let Some(repo) = libretro_github_repo(system_id) {
        let stem = Path::new(filename)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(query);
        let mut names = vec![
            sanitize_libretro_name(stem),
            sanitize_libretro_name(&format!("{} (USA)", query)),
            sanitize_libretro_name(&format!("{} (Europe)", query)),
            sanitize_libretro_name(&format!("{} (France)", query)),
            sanitize_libretro_name(&format!("{} (USA, Europe)", query)),
            sanitize_libretro_name(&format!("{} (World)", query)),
            sanitize_libretro_name(&format!("{} (Japan)", query)),
            sanitize_libretro_name(query),
        ];
        names.dedup();

        let kinds = [
            ("Named_Boxarts", "box", "Jaquette"),
            ("Named_Snaps", "ss", "Capture"),
            ("Named_Titles", "fanart", "Écran titre"),
        ];

        for (folder, skind, klabel) in kinds {
            let mut kind_hits = 0usize;
            for name in &names {
                let enc = encode_github_path_segment(name);
                let url = format!(
                    "https://raw.githubusercontent.com/libretro-thumbnails/{}/master/{}/{}.png",
                    repo, folder, enc
                );
                if let Ok(resp) = http
                    .head(&url)
                    .timeout(std::time::Duration::from_secs(4))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        push_unique(MediaCandidate {
                            url,
                            label: format!("{} ({})", name, klabel),
                            source: "Libretro".to_string(),
                            suggested_kind: skind.to_string(),
                        });
                        kind_hits += 1;
                        if kind_hits >= 3 {
                            break;
                        }
                    }
                }
            }
        }
    }

    // 2. Wikipedia EN & FR (pilicense=any returns official game box art covers!)
    let console_short = find_system(system_id)
        .map(|s| s.short_name)
        .unwrap_or(system_id);

    for lang in ["en", "fr"] {
        let base = format!("https://{}.wikipedia.org/w/api.php", lang);
        let search_q = format!("{} {}", query, console_short);
        if let Ok(resp) = http
            .get(&base)
            .query(&[
                ("action", "query"),
                ("generator", "search"),
                ("gsrsearch", search_q.as_str()),
                ("gsrlimit", "6"),
                ("prop", "pageimages"),
                ("piprop", "thumbnail|original"),
                ("pilicense", "any"),
                ("pithumbsize", "600"),
                ("format", "json"),
            ])
            .timeout(std::time::Duration::from_secs(8))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(json) = resp.json::<Value>().await {
                    if let Some(pages) = json
                        .get("query")
                        .and_then(|q| q.get("pages"))
                        .and_then(|p| p.as_object())
                    {
                        let mut sorted_pages: Vec<&Value> = pages.values().collect();
                        sorted_pages.sort_by_key(|p| {
                            p.get("index").and_then(|v| v.as_u64()).unwrap_or(99)
                        });
                        for p in sorted_pages {
                            let ptitle = p
                                .get("title")
                                .and_then(|v| v.as_str())
                                .unwrap_or(query);
                            let img_url = p
                                .get("thumbnail")
                                .and_then(|t| t.get("source"))
                                .and_then(|v| v.as_str())
                                .or_else(|| {
                                    p.get("original")
                                        .and_then(|t| t.get("source"))
                                        .and_then(|v| v.as_str())
                                });
                            if let Some(u) = img_url {
                                push_unique(MediaCandidate {
                                    url: u.to_string(),
                                    label: format!("{} ({})", ptitle, lang.to_uppercase()),
                                    source: "Wikipedia".to_string(),
                                    suggested_kind: "box".to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. ScreenScraper rich media gallery (box-2D, box-3D, mixrbv2, fanart, ss, sstitle, wheel-hd)
    for cand in query_screenscraper_media_gallery(http, settings, Some(system_id), query).await {
        push_unique(cand);
    }

    results
}

#[derive(Debug, Clone, Copy)]
pub struct ScrapeOptions<'a> {
    pub overwrite_metadata: bool,
    pub overwrite_media: bool,
    pub custom_query: Option<&'a str>,
}

#[derive(Debug, Clone)]
pub struct ScrapeOutcome {
    pub matched: bool,
    pub source: String,
    pub box_art_url: Option<String>,
}

pub async fn scrape_game_and_save(
    http: &reqwest::Client,
    pool: &DbPool,
    master_secret: &str,
    media_dir: &Path,
    game_id: i64,
    custom_query: Option<&str>,
) -> Result<bool> {
    let outcome = scrape_game_with_options(
        http,
        pool,
        master_secret,
        media_dir,
        game_id,
        ScrapeOptions {
            overwrite_metadata: true,
            overwrite_media: custom_query.is_some(),
            custom_query,
        },
    )
    .await?;
    Ok(outcome.matched)
}

pub async fn scrape_game_with_options(
    http: &reqwest::Client,
    pool: &DbPool,
    master_secret: &str,
    media_dir: &Path,
    game_id: i64,
    opts: ScrapeOptions<'_>,
) -> Result<ScrapeOutcome> {
    let custom_query = opts.custom_query;
    let settings = crate::db::get_settings(pool, master_secret)?;

    let (system_id, filename, file_size, crc32, md5, sha1, current_title, existing_box): (
        String,
        String,
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
    ) = {
        let conn = pool.get()?;
        conn.query_row(
            "SELECT system_id, filename, file_size, crc32, md5, sha1, title, box_art_url FROM games WHERE id = ?1",
            params![game_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )?
    };

    // 1. Try ScreenScraper API v2 if dev + user credentials are configured
    let mut used_ss = false;
    let mut used_igdb = false;
    let mut info_opt = if has_screenscraper_creds(&settings) && has_screenscraper_dev_creds(&settings) {
        let res = if let Some(q) = custom_query {
            match query_screenscraper_by_name(http, &settings, Some(&system_id), q).await {
                Ok(v) => v,
                Err(e) => {
                    warn!(
                        "ScreenScraper error for game {} (query '{}'): {} — falling back to IGDB/Free sources",
                        game_id, q, e
                    );
                    None
                }
            }
        } else {
            match query_screenscraper_by_rom(
                http,
                &settings,
                Some(&system_id),
                &filename,
                file_size,
                crc32.as_deref(),
                md5.as_deref(),
                sha1.as_deref(),
            )
            .await
            {
                Ok(Some(by_rom)) => Some(by_rom),
                Ok(None) => {
                    match query_screenscraper_by_name(http, &settings, Some(&system_id), &current_title)
                        .await
                    {
                        Ok(v) => v,
                        Err(e) => {
                            warn!(
                                "ScreenScraper name search error for game {} ({}): {} — falling back to IGDB/Free sources",
                                game_id, current_title, e
                            );
                            None
                        }
                    }
                }
                Err(e) => {
                    warn!(
                        "ScreenScraper ROM lookup error for game {} ({}): {} — falling back to IGDB/Free sources",
                        game_id, current_title, e
                    );
                    None
                }
            }
        };
        if res.is_some() {
            used_ss = true;
        }
        res
    } else {
        None
    };

    // 2. Multi-source fusion with IGDB API v4:
    //    - If ScreenScraper didn't match, IGDB is primary.
    //    - If ScreenScraper matched but is missing media/metadata (e.g. fanart, box art, rating, description),
    //      IGDB seamlessly fills ONLY the missing fields while preserving ScreenScraper's French metadata!
    if has_igdb_creds(&settings) {
        let needs_igdb = match &info_opt {
            None => true,
            Some(ss) => {
                ss.box_art_remote.is_none()
                    || ss.fanart_remote.is_none()
                    || ss.screenshot_remote.is_none()
                    || ss.description.is_none()
                    || ss.rating.is_none()
            }
        };
        if needs_igdb {
            let search_title = custom_query
                .or_else(|| info_opt.as_ref().and_then(|i| i.title.as_deref()))
                .unwrap_or(&current_title);
            if let Ok(Some(igdb_info)) =
                query_igdb_best_match(http, &settings, Some(&system_id), search_title).await
            {
                used_igdb = true;
                if let Some(ref mut ss) = info_opt {
                    if ss.description.is_none() { ss.description = igdb_info.description; }
                    if ss.release_date.is_none() { ss.release_date = igdb_info.release_date; }
                    if ss.developer.is_none() { ss.developer = igdb_info.developer; }
                    if ss.publisher.is_none() { ss.publisher = igdb_info.publisher; }
                    if ss.genre.is_none() { ss.genre = igdb_info.genre; }
                    if ss.rating.is_none() { ss.rating = igdb_info.rating; }
                    if ss.box_art_remote.is_none() { ss.box_art_remote = igdb_info.box_art_remote; }
                    if ss.screenshot_remote.is_none() { ss.screenshot_remote = igdb_info.screenshot_remote; }
                    if ss.fanart_remote.is_none() { ss.fanart_remote = igdb_info.fanart_remote; }
                } else {
                    info_opt = Some(igdb_info);
                }
            }
        }
    }

    let Some(info) = info_opt else {
        // 3. Free Multi-Source Scraper (0 API key): Hasheous + Libretro Thumbnails (GitHub) + Wikipedia FR/EN
        let hasheous = if custom_query.is_none() {
            lookup_hasheous_by_hash(http, md5.as_deref(), sha1.as_deref(), crc32.as_deref()).await
        } else {
            None
        };

        let resolved_title = custom_query
            .map(|s| s.to_string())
            .or_else(|| hasheous.as_ref().map(|h| h.title.clone()))
            .unwrap_or_else(|| current_title.clone());

        let (mut box_lr, ss_lr) = scrape_libretro_fallback(
            http,
            media_dir,
            &system_id,
            game_id,
            &filename,
            &resolved_title,
        )
        .await;

        let console_short = find_system(&system_id)
            .map(|s| s.short_name)
            .unwrap_or(&system_id);

        let wiki = match fetch_wikipedia_info(http, &settings.ss_language, &resolved_title, console_short).await {
            Some(w) => Some(w),
            None if settings.ss_language != "en" => {
                fetch_wikipedia_info(http, "en", &resolved_title, console_short).await
            }
            None => None,
        };

        let description = wiki.as_ref().map(|(desc, _)| desc.clone());
        if box_lr.is_none() {
            if let Some((_, Some(ref wiki_img))) = wiki {
                box_lr = download_media_to_local(http, wiki_img, media_dir, &system_id, game_id, "box").await;
            }
        }

        let found_anything = hasheous.is_some() || box_lr.is_some() || ss_lr.is_some() || description.is_some();
        if found_anything {
            let conn = pool.get()?;
            let now = Utc::now().to_rfc3339();
            let ts = Utc::now().timestamp();
            let box_out = box_lr.map(|u| if opts.overwrite_media { format!("{}?v={}", u, ts) } else { u });
            let ss_out = ss_lr.map(|u| if opts.overwrite_media { format!("{}?v={}", u, ts) } else { u });
            let sql = if opts.overwrite_metadata {
                "UPDATE games SET
                    title = COALESCE(?1, title),
                    description = COALESCE(?2, description),
                    box_art_url = COALESCE(?3, box_art_url),
                    screenshot_url = COALESCE(?4, screenshot_url),
                    ra_game_id = COALESCE(ra_game_id, ?5),
                    region = COALESCE(region, ?6),
                    languages = COALESCE(languages, ?7),
                    scraped = 1,
                    updated_at = ?8
                 WHERE id = ?9"
            } else {
                "UPDATE games SET
                    title = COALESCE(NULLIF(title, ''), ?1),
                    description = COALESCE(NULLIF(description, ''), ?2),
                    box_art_url = COALESCE(NULLIF(box_art_url, ''), ?3),
                    screenshot_url = COALESCE(NULLIF(screenshot_url, ''), ?4),
                    ra_game_id = COALESCE(ra_game_id, ?5),
                    region = COALESCE(NULLIF(region, ''), ?6),
                    languages = COALESCE(NULLIF(languages, ''), ?7),
                    scraped = 1,
                    updated_at = ?8
                 WHERE id = ?9"
            };
            conn.execute(
                sql,
                params![
                    Some(&resolved_title),
                    description,
                    box_out,
                    ss_out,
                    hasheous.as_ref().and_then(|h| h.ra_game_id),
                    hasheous.as_ref().and_then(|h| h.region.clone()),
                    hasheous.as_ref().and_then(|h| h.languages.clone()),
                    now,
                    game_id
                ],
            )?;
            info!("Scraped game {} via Free Scraper (Hasheous + Libretro + Wikipedia)", game_id);
            return Ok(ScrapeOutcome {
                matched: true,
                source: "Gratuit".to_string(),
                box_art_url: box_out.or(existing_box),
            });
        }

        return Ok(ScrapeOutcome {
            matched: false,
            source: "Aucun".to_string(),
            box_art_url: existing_box,
        });
    };

    // Respect ScreenScraper bandwidth: skip re-downloading media that are already cached locally
    // unless `overwrite_media` is requested.
    let (has_box, has_ss, has_fanart, has_wheel): (bool, bool, bool, bool) = if opts.overwrite_media {
        (false, false, false, false)
    } else {
        let conn = pool.get()?;
        conn.query_row(
            "SELECT box_art_url, screenshot_url, fanart_url, wheel_url FROM games WHERE id = ?1",
            params![game_id],
            |r| {
                let check = |u: Option<String>| -> bool {
                    u.and_then(|s| s.split('?').next().map(|p| p.to_string()))
                        .and_then(|p| p.strip_prefix("/media/").map(|rel| media_dir.join(rel).exists()))
                        .unwrap_or(false)
                };
                Ok((
                    check(r.get(0)?),
                    check(r.get(1)?),
                    check(r.get(2)?),
                    check(r.get(3)?),
                ))
            },
        )
        .unwrap_or((false, false, false, false))
    };

    let mut box_art_local = if has_box {
        None
    } else {
        match info.box_art_remote.as_deref() {
            Some(u) => download_media_to_local(http, u, media_dir, &system_id, game_id, "box").await,
            None => None,
        }
    };
    let mut screenshot_local = if has_ss {
        None
    } else {
        match info.screenshot_remote.as_deref() {
            Some(u) => download_media_to_local(http, u, media_dir, &system_id, game_id, "ss").await,
            None => None,
        }
    };
    // Libretro fallback if box art or screenshot is still missing after ScreenScraper + IGDB
    if (!has_box && box_art_local.is_none()) || (!has_ss && screenshot_local.is_none()) {
        let title_for_lr = info.title.as_deref().unwrap_or(&current_title);
        let (lr_box, lr_ss) =
            scrape_libretro_fallback(http, media_dir, &system_id, game_id, &filename, title_for_lr)
                .await;
        if !has_box && box_art_local.is_none() {
            box_art_local = lr_box;
        }
        if !has_ss && screenshot_local.is_none() {
            screenshot_local = lr_ss;
        }
    }
    let fanart_local = if has_fanart {
        None
    } else {
        match info.fanart_remote.as_deref() {
            Some(u) => download_media_to_local(http, u, media_dir, &system_id, game_id, "fanart").await,
            None => None,
        }
    };
    let wheel_local = if has_wheel {
        None
    } else {
        match info.wheel_remote.as_deref() {
            Some(u) => download_media_to_local(http, u, media_dir, &system_id, game_id, "wheel").await,
            None => None,
        }
    };

    let ts = Utc::now().timestamp();
    let bust = |opt: Option<String>| -> Option<String> {
        opt.map(|u| if opts.overwrite_media { format!("{}?v={}", u, ts) } else { u })
    };
    let box_out = bust(box_art_local);
    let ss_out = bust(screenshot_local);
    let fanart_out = bust(fanart_local);
    let wheel_out = bust(wheel_local);

    let conn = pool.get()?;
    let now = Utc::now().to_rfc3339();
    let sql = if opts.overwrite_metadata {
        "UPDATE games SET
            title = COALESCE(?1, title),
            description = COALESCE(?2, description),
            release_date = COALESCE(?3, release_date),
            developer = COALESCE(?4, developer),
            publisher = COALESCE(?5, publisher),
            genre = COALESCE(?6, genre),
            players = COALESCE(?7, players),
            rating = COALESCE(?8, rating),
            region = COALESCE(?9, region),
            languages = COALESCE(?10, languages),
            box_art_url = COALESCE(?11, box_art_url),
            screenshot_url = COALESCE(?12, screenshot_url),
            fanart_url = COALESCE(?13, fanart_url),
            wheel_url = COALESCE(?14, wheel_url),
            screenscraper_id = COALESCE(?15, screenscraper_id),
            scraped = 1,
            updated_at = ?16
         WHERE id = ?17"
    } else {
        "UPDATE games SET
            title = COALESCE(NULLIF(title, ''), ?1),
            description = COALESCE(NULLIF(description, ''), ?2),
            release_date = COALESCE(NULLIF(release_date, ''), ?3),
            developer = COALESCE(NULLIF(developer, ''), ?4),
            publisher = COALESCE(NULLIF(publisher, ''), ?5),
            genre = COALESCE(NULLIF(genre, ''), ?6),
            players = COALESCE(NULLIF(players, ''), ?7),
            rating = COALESCE(rating, ?8),
            region = COALESCE(NULLIF(region, ''), ?9),
            languages = COALESCE(NULLIF(languages, ''), ?10),
            box_art_url = COALESCE(NULLIF(box_art_url, ''), ?11),
            screenshot_url = COALESCE(NULLIF(screenshot_url, ''), ?12),
            fanart_url = COALESCE(NULLIF(fanart_url, ''), ?13),
            wheel_url = COALESCE(NULLIF(wheel_url, ''), ?14),
            screenscraper_id = COALESCE(NULLIF(screenscraper_id, ''), ?15),
            scraped = 1,
            updated_at = ?16
         WHERE id = ?17"
    };

    conn.execute(
        sql,
        params![
            info.title,
            info.description,
            info.release_date,
            info.developer,
            info.publisher,
            info.genre,
            info.players,
            info.rating,
            info.region,
            info.languages,
            box_out,
            ss_out,
            fanart_out,
            wheel_out,
            info.screenscraper_id,
            now,
            game_id
        ],
    )?;

    let source = match (used_ss, used_igdb) {
        (true, true) => "ScreenScraper + IGDB",
        (true, false) => "ScreenScraper",
        (false, true) => "IGDB",
        (false, false) => "Gratuit",
    }
    .to_string();

    info!("Scraped game {} successfully via {}", game_id, source);
    Ok(ScrapeOutcome {
        matched: true,
        source,
        box_art_url: box_out.or(existing_box),
    })
}

// ---------------------------------------------------------------------------
// IGDB API v4 (Twitch OAuth2 Client Credentials)
// ---------------------------------------------------------------------------

struct CachedIgdbToken {
    client_id: String,
    access_token: String,
    expires_at: i64,
}

static IGDB_TOKEN_CACHE: OnceLock<Mutex<Option<CachedIgdbToken>>> = OnceLock::new();
static IGDB_LAST_REQ: OnceLock<Mutex<i64>> = OnceLock::new();

fn igdb_token_cache() -> &'static Mutex<Option<CachedIgdbToken>> {
    IGDB_TOKEN_CACHE.get_or_init(|| Mutex::new(None))
}

fn igdb_last_req() -> &'static Mutex<i64> {
    IGDB_LAST_REQ.get_or_init(|| Mutex::new(0))
}

/// Respect IGDB's 4 requests/second rate limit (~260ms minimum spacing).
async fn acquire_igdb_slot() {
    let mut last = igdb_last_req().lock().await;
    let now_ms = Utc::now().timestamp_millis();
    let elapsed = now_ms - *last;
    if elapsed < 260 {
        tokio::time::sleep(std::time::Duration::from_millis((260 - elapsed) as u64)).await;
    }
    *last = Utc::now().timestamp_millis();
}

pub fn has_igdb_creds(settings: &AppSettings) -> bool {
    !settings.igdb_client_id.trim().is_empty() && !settings.igdb_client_secret.trim().is_empty()
}

pub fn igdb_image_url(image_id: &str, size: &str) -> String {
    format!("https://images.igdb.com/igdb/image/upload/{}/{}.jpg", size, image_id)
}

fn igdb_platform_id(system_id: &str) -> Option<u32> {
    match system_id.to_lowercase().as_str() {
        "nes" => Some(18),
        "fds" => Some(51),
        "snes" => Some(19),
        "n64" => Some(4),
        "gc" => Some(21),
        "wii" => Some(5),
        "wiiu" => Some(41),
        "switch" => Some(130),
        "gb" => Some(33),
        "gbc" => Some(22),
        "gba" => Some(24),
        "nds" => Some(20),
        "n3ds" => Some(37),
        "virtualboy" => Some(87),
        "mastersystem" => Some(64),
        "megadrive" => Some(29),
        "segacd" => Some(78),
        "sega32x" => Some(30),
        "saturn" => Some(32),
        "dreamcast" => Some(23),
        "gamegear" => Some(35),
        "psx" => Some(7),
        "ps2" => Some(8),
        "ps3" => Some(9),
        "psp" => Some(38),
        "psvita" => Some(46),
        "xbox" => Some(11),
        "xbox360" => Some(12),
        "pcengine" => Some(86),
        "pcenginecd" => Some(150),
        "neogeo" => Some(80),
        "ngp" => Some(119),
        "ngpc" => Some(120),
        "wonderswan" => Some(57),
        "wonderswancolor" => Some(123),
        "atari2600" => Some(59),
        "atari7800" => Some(60),
        "atarilynx" => Some(61),
        "atarijaguar" => Some(62),
        "arcade" | "fbneo" | "mame" => Some(52),
        "amiga" => Some(16),
        "c64" => Some(15),
        "msx" => Some(27),
        _ => None,
    }
}

async fn get_igdb_access_token(
    http: &reqwest::Client,
    client_id: &str,
    client_secret: &str,
    force_refresh: bool,
) -> Result<(String, i64)> {
    let cid = client_id.trim();
    let csec = client_secret.trim();
    let now = Utc::now().timestamp();

    if !force_refresh {
        let guard = igdb_token_cache().lock().await;
        if let Some(ref cached) = *guard {
            if cached.client_id == cid && cached.expires_at > now + 120 {
                return Ok((cached.access_token.clone(), cached.expires_at - now));
            }
        }
    }

    let resp = http
        .post("https://id.twitch.tv/oauth2/token")
        .query(&[
            ("client_id", cid),
            ("client_secret", csec),
            ("grant_type", "client_credentials"),
        ])
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "Échec authentification Twitch/IGDB (HTTP {}) : {}",
            status.as_u16(),
            body.chars().take(180).collect::<String>()
        ));
    }

    let json: Value = serde_json::from_str(&body)
        .map_err(|_| anyhow!("Réponse OAuth2 Twitch invalide"))?;
    let token = json
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("access_token absent de la réponse Twitch"))?
        .to_string();
    let expires_in = json
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .unwrap_or(3600);

    {
        let mut guard = igdb_token_cache().lock().await;
        *guard = Some(CachedIgdbToken {
            client_id: cid.to_string(),
            access_token: token.clone(),
            expires_at: now + expires_in,
        });
    }

    Ok((token, expires_in))
}

pub async fn test_igdb_connection(
    http: &reqwest::Client,
    settings: &AppSettings,
) -> IgdbTestResult {
    if !has_igdb_creds(settings) {
        return IgdbTestResult {
            ok: false,
            message: "Veuillez renseigner le Client ID et le Client Secret Twitch/IGDB.".to_string(),
            token_expires_in: None,
        };
    }

    let (token, expires_in) = match get_igdb_access_token(
        http,
        &settings.igdb_client_id,
        &settings.igdb_client_secret,
        true,
    )
    .await
    {
        Ok(t) => t,
        Err(e) => {
            return IgdbTestResult {
                ok: false,
                message: e.to_string(),
                token_expires_in: None,
            };
        }
    };

    acquire_igdb_slot().await;
    let resp = match http
        .post("https://api.igdb.com/v4/platforms")
        .header("Client-ID", settings.igdb_client_id.trim())
        .header("Authorization", format!("Bearer {}", token))
        .header("Accept", "application/json")
        .body("fields name; limit 1;")
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return IgdbTestResult {
                ok: false,
                message: format!("Token OAuth2 obtenu mais impossible de joindre api.igdb.com : {}", e),
                token_expires_in: Some(expires_in),
            };
        }
    };

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return IgdbTestResult {
            ok: false,
            message: format!(
                "Erreur API IGDB (HTTP {}) : {}",
                code,
                body.chars().take(160).collect::<String>()
            ),
            token_expires_in: Some(expires_in),
        };
    }

    IgdbTestResult {
        ok: true,
        message: "Connexion IGDB API v4 réussie et identifiants chiffrés enregistrés !".to_string(),
        token_expires_in: Some(expires_in),
    }
}

#[derive(Debug, Clone)]
pub struct IgdbGameEntry {
    pub name: String,
    pub summary: Option<String>,
    pub release_date: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genre: Option<String>,
    pub rating: Option<f64>,
    pub cover_image_id: Option<String>,
    pub screenshot_image_ids: Vec<String>,
    pub artwork_image_ids: Vec<String>,
}

fn sanitize_igdb_query(raw: &str) -> String {
    raw.replace('"', " ")
        .replace(';', " ")
        .replace('\\', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

async fn run_igdb_apicalypse(
    http: &reqwest::Client,
    client_id: &str,
    token: &str,
    body: String,
) -> Result<Vec<IgdbGameEntry>> {
    acquire_igdb_slot().await;
    let resp = http
        .post("https://api.igdb.com/v4/games")
        .header("Client-ID", client_id.trim())
        .header("Authorization", format!("Bearer {}", token))
        .header("Accept", "application/json")
        .body(body)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await?;

    if !resp.status().is_success() {
        return Err(anyhow!("IGDB HTTP {}", resp.status().as_u16()));
    }

    let arr: Vec<Value> = resp.json().await.unwrap_or_default();
    let mut out = Vec::new();
    for item in arr {
        let Some(name) = item.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()) else {
            continue;
        };
        let summary = item
            .get("summary")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let release_date = item
            .get("first_release_date")
            .and_then(|v| v.as_i64())
            .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
            .map(|dt| dt.format("%Y-%m-%d").to_string());

        let rating = item
            .get("total_rating")
            .and_then(|v| v.as_f64())
            .map(|r| ((r / 20.0) * 10.0).round() / 10.0);

        let genre = item
            .get("genres")
            .and_then(|v| v.as_array())
            .map(|gs| {
                gs.iter()
                    .filter_map(|g| g.get("name").and_then(|n| n.as_str()))
                    .take(2)
                    .collect::<Vec<_>>()
                    .join(" / ")
            })
            .filter(|s| !s.is_empty());

        let mut developer: Option<String> = None;
        let mut publisher: Option<String> = None;
        if let Some(ics) = item.get("involved_companies").and_then(|v| v.as_array()) {
            for ic in ics {
                let cname = ic
                    .get("company")
                    .and_then(|c| c.get("name"))
                    .and_then(|n| n.as_str())
                    .map(|s| s.to_string());
                if let Some(cn) = cname {
                    if developer.is_none() && ic.get("developer").and_then(|b| b.as_bool()).unwrap_or(false) {
                        developer = Some(cn.clone());
                    }
                    if publisher.is_none() && ic.get("publisher").and_then(|b| b.as_bool()).unwrap_or(false) {
                        publisher = Some(cn);
                    }
                }
            }
        }

        let cover_image_id = item
            .get("cover")
            .and_then(|c| c.get("image_id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let screenshot_image_ids: Vec<String> = item
            .get("screenshots")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| s.get("image_id").and_then(|id| id.as_str()).map(|x| x.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        let artwork_image_ids: Vec<String> = item
            .get("artworks")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| s.get("image_id").and_then(|id| id.as_str()).map(|x| x.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        out.push(IgdbGameEntry {
            name,
            summary,
            release_date,
            developer,
            publisher,
            genre,
            rating,
            cover_image_id,
            screenshot_image_ids,
            artwork_image_ids,
        });
    }

    Ok(out)
}

pub async fn query_igdb_games(
    http: &reqwest::Client,
    settings: &AppSettings,
    system_id: Option<&str>,
    query: &str,
    limit: usize,
) -> Result<Vec<IgdbGameEntry>> {
    if !has_igdb_creds(settings) {
        return Ok(Vec::new());
    }
    let clean = sanitize_igdb_query(query);
    if clean.len() < 2 {
        return Ok(Vec::new());
    }

    let (token, _) = get_igdb_access_token(
        http,
        &settings.igdb_client_id,
        &settings.igdb_client_secret,
        false,
    )
    .await?;

    let fields = "fields name,summary,first_release_date,total_rating,genres.name,involved_companies.company.name,involved_companies.developer,involved_companies.publisher,cover.image_id,screenshots.image_id,artworks.image_id;";

    // 1. Platform-scoped query first for maximum precision
    if let Some(pid) = system_id.and_then(igdb_platform_id) {
        let body = format!(
            "search \"{}\"; {} where platforms = ({}); limit {};",
            clean, fields, pid, limit
        );
        if let Ok(list) = run_igdb_apicalypse(http, &settings.igdb_client_id, &token, body).await {
            if !list.is_empty() {
                return Ok(list);
            }
        }
    }

    // 2. Fallback to platform-agnostic search
    let body = format!("search \"{}\"; {} limit {};", clean, fields, limit);
    run_igdb_apicalypse(http, &settings.igdb_client_id, &token, body).await
}

pub async fn query_igdb_best_match(
    http: &reqwest::Client,
    settings: &AppSettings,
    system_id: Option<&str>,
    query: &str,
) -> Result<Option<ScrapedGameInfo>> {
    let entries = query_igdb_games(http, settings, system_id, query, 5).await?;
    let Some(best) = entries.into_iter().next() else {
        return Ok(None);
    };

    let box_art_remote = best
        .cover_image_id
        .as_deref()
        .map(|id| igdb_image_url(id, "t_cover_big_2x"));
    let screenshot_remote = best
        .screenshot_image_ids
        .first()
        .map(|id| igdb_image_url(id, "t_screenshot_big"));
    let fanart_remote = best
        .artwork_image_ids
        .first()
        .map(|id| igdb_image_url(id, "t_1080p"))
        .or_else(|| {
            best.screenshot_image_ids
                .get(1)
                .map(|id| igdb_image_url(id, "t_1080p"))
        });

    Ok(Some(ScrapedGameInfo {
        screenscraper_id: None,
        detected_system_id: system_id.map(|s| s.to_string()),
        title: Some(best.name),
        description: best.summary,
        release_date: best.release_date,
        developer: best.developer,
        publisher: best.publisher,
        genre: best.genre,
        players: None,
        rating: best.rating,
        region: None,
        languages: None,
        box_art_remote,
        screenshot_remote,
        fanart_remote,
        wheel_remote: None,
    }))
}
