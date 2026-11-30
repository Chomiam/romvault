use anyhow::{anyhow, Result};
use chrono::Utc;
use rusqlite::params;
use serde_json::Value;
use std::path::Path;
use tracing::{info, warn};

use crate::db::DbPool;
use crate::models::{AppSettings, ScreenScraperTestResult};
use crate::systems::{find_system, find_system_by_screenscraper_id};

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
        .map(|n| (n / 20.0) * 5.0); // ScreenScraper is /20 -> normalize to /5

    let genre = jeu
        .get("genres")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|g| g.get("noms").and_then(|v| v.as_array()))
        .and_then(|noms| pick_localized(Some(noms), &lang_pref, "langue"));

    let medias = jeu.get("medias").and_then(|v| v.as_array());
    let box_art_remote = pick_media(medias, "box-2D", &reg_pref)
        .or_else(|| pick_media(medias, "box-3D", &reg_pref))
        .or_else(|| pick_media(medias, "mixrbv2", &reg_pref));
    let screenshot_remote = pick_media(medias, "ss", &reg_pref)
        .or_else(|| pick_media(medias, "sstitle", &reg_pref));
    let fanart_remote = pick_media(medias, "fanart", &reg_pref)
        .or_else(|| pick_media(medias, "screenmarquee", &reg_pref));
    let wheel_remote = pick_media(medias, "wheel", &reg_pref)
        .or_else(|| pick_media(medias, "wheel-hd", &reg_pref));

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
        region: Some(settings.ss_region.clone()),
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

    let mut params_vec = base_ss_params(settings);
    params_vec.push(("romtype", "rom".to_string()));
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
        warn!("ScreenScraper jeuInfos status: {}", resp.status());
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
        return Ok(None);
    }

    let json: Value = resp.json().await?;
    if let Some(first_jeu) = json
        .get("response")
        .and_then(|r| r.get("jeux"))
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
    {
        return Ok(Some(parse_jeu_object(first_jeu, settings)));
    }

    Ok(None)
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

fn libretro_system_name(system_id: &str) -> Option<&'static str> {
    match system_id {
        "nes" => Some("Nintendo - Nintendo Entertainment System"),
        "fds" => Some("Nintendo - Family Computer Disk System"),
        "snes" => Some("Nintendo - Super Nintendo Entertainment System"),
        "n64" => Some("Nintendo - Nintendo 64"),
        "gc" => Some("Nintendo - GameCube"),
        "wii" => Some("Nintendo - Wii"),
        "gb" => Some("Nintendo - Game Boy"),
        "gbc" => Some("Nintendo - Game Boy Color"),
        "gba" => Some("Nintendo - Game Boy Advance"),
        "nds" => Some("Nintendo - Nintendo DS"),
        "n3ds" => Some("Nintendo - Nintendo 3DS"),
        "virtualboy" => Some("Nintendo - Virtual Boy"),
        "mastersystem" => Some("Sega - Master System - Mark III"),
        "megadrive" => Some("Sega - Mega Drive - Genesis"),
        "segacd" => Some("Sega - Mega-CD - Sega CD"),
        "sega32x" => Some("Sega - 32X"),
        "saturn" => Some("Sega - Saturn"),
        "dreamcast" => Some("Sega - Dreamcast"),
        "gamegear" => Some("Sega - Game Gear"),
        "psx" => Some("Sony - PlayStation"),
        "ps2" => Some("Sony - PlayStation 2"),
        "psp" => Some("Sony - PlayStation Portable"),
        "pcengine" => Some("NEC - PC Engine - TurboGrafx 16"),
        "pcenginecd" => Some("NEC - PC Engine CD - TurboGrafx-CD"),
        "neogeo" => Some("SNK - Neo Geo"),
        "ngp" => Some("SNK - Neo Geo Pocket"),
        "ngpc" => Some("SNK - Neo Geo Pocket Color"),
        "wonderswan" => Some("Bandai - WonderSwan"),
        "wonderswancolor" => Some("Bandai - WonderSwan Color"),
        "atari2600" => Some("Atari - 2600"),
        "atari7800" => Some("Atari - 7800"),
        "atarilynx" => Some("Atari - Lynx"),
        "atarijaguar" => Some("Atari - Jaguar"),
        "arcade" | "mame" | "fbneo" => Some("MAME"),
        _ => None,
    }
}

fn sanitize_libretro_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '&' | '*' | '/' | ':' | '`' | '<' | '>' | '?' | '\\' | '|' | '"' => '_',
            _ => c,
        })
        .collect()
}

async fn scrape_libretro_fallback(
    http: &reqwest::Client,
    media_dir: &Path,
    system_id: &str,
    game_id: i64,
    filename: &str,
    title: &str,
) -> (Option<String>, Option<String>) {
    let Some(lr_sys) = libretro_system_name(system_id) else {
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
        sanitize_libretro_name(title),
    ];
    candidates.dedup();

    let encoded_sys = urlencoding::encode(lr_sys);
    let mut box_local = None;
    let mut ss_local = None;

    for cand in &candidates {
        let enc_name = urlencoding::encode(cand);
        if box_local.is_none() {
            let url = format!(
                "https://thumbnails.libretro.com/{}/Named_Boxarts/{}.png",
                encoded_sys, enc_name
            );
            box_local =
                download_media_to_local(http, &url, media_dir, system_id, game_id, "box").await;
        }
        if ss_local.is_none() {
            let url = format!(
                "https://thumbnails.libretro.com/{}/Named_Snaps/{}.png",
                encoded_sys, enc_name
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

pub async fn scrape_game_and_save(
    http: &reqwest::Client,
    pool: &DbPool,
    master_secret: &str,
    media_dir: &Path,
    game_id: i64,
    custom_query: Option<&str>,
) -> Result<bool> {
    let settings = crate::db::get_settings(pool, master_secret)?;

    let (system_id, filename, file_size, crc32, md5, sha1, current_title): (
        String,
        String,
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
    ) = {
        let conn = pool.get()?;
        conn.query_row(
            "SELECT system_id, filename, file_size, crc32, md5, sha1, title FROM games WHERE id = ?1",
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
                ))
            },
        )?
    };

    // 1. Try ScreenScraper API v2 if dev + user credentials are configured
    let info_opt = if has_screenscraper_creds(&settings) && has_screenscraper_dev_creds(&settings) {
        if let Some(q) = custom_query {
            query_screenscraper_by_name(http, &settings, Some(&system_id), q).await?
        } else {
            let by_rom = query_screenscraper_by_rom(
                http,
                &settings,
                Some(&system_id),
                &filename,
                file_size,
                crc32.as_deref(),
                md5.as_deref(),
                sha1.as_deref(),
            )
            .await?;

            if by_rom.is_some() {
                by_rom
            } else {
                query_screenscraper_by_name(http, &settings, Some(&system_id), &current_title)
                    .await?
            }
        }
    } else {
        None
    };

    let Some(info) = info_opt else {
        // 2. Automatic Libretro Thumbnails fallback (works without any API key!)
        let search_title = custom_query.unwrap_or(&current_title);
        let (box_lr, ss_lr) =
            scrape_libretro_fallback(http, media_dir, &system_id, game_id, &filename, search_title)
                .await;

        if box_lr.is_some() || ss_lr.is_some() {
            let conn = pool.get()?;
            let now = Utc::now().to_rfc3339();
            conn.execute(
                "UPDATE games SET
                    box_art_url = COALESCE(?1, box_art_url),
                    screenshot_url = COALESCE(?2, screenshot_url),
                    scraped = 1,
                    updated_at = ?3
                 WHERE id = ?4",
                params![box_lr, ss_lr, now, game_id],
            )?;
            info!("Scraped game {} via Libretro Thumbnails fallback", game_id);
            return Ok(true);
        }

        if !has_screenscraper_dev_creds(&settings) {
            return Err(anyhow!(
                "Aucune jaquette Libretro trouvée et les clés Développeur ScreenScraper ne sont pas configurées (Configuration → ScreenScraper)"
            ));
        }
        return Ok(false);
    };

    let box_art_local = match info.box_art_remote.as_deref() {
        Some(u) => download_media_to_local(http, u, media_dir, &system_id, game_id, "box").await,
        None => None,
    };
    let screenshot_local = match info.screenshot_remote.as_deref() {
        Some(u) => download_media_to_local(http, u, media_dir, &system_id, game_id, "ss").await,
        None => None,
    };
    let fanart_local = match info.fanart_remote.as_deref() {
        Some(u) => download_media_to_local(http, u, media_dir, &system_id, game_id, "fanart").await,
        None => None,
    };
    let wheel_local = match info.wheel_remote.as_deref() {
        Some(u) => download_media_to_local(http, u, media_dir, &system_id, game_id, "wheel").await,
        None => None,
    };

    let conn = pool.get()?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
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
            box_art_url = COALESCE(?10, box_art_url),
            screenshot_url = COALESCE(?11, screenshot_url),
            fanart_url = COALESCE(?12, fanart_url),
            wheel_url = COALESCE(?13, wheel_url),
            screenscraper_id = COALESCE(?14, screenscraper_id),
            scraped = 1,
            updated_at = ?15
         WHERE id = ?16",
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
            box_art_local,
            screenshot_local,
            fanart_local,
            wheel_local,
            info.screenscraper_id,
            now,
            game_id
        ],
    )?;

    info!("Scraped game {} successfully", game_id);
    Ok(true)
}
