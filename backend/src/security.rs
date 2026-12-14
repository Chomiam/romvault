use axum::{
    extract::{Multipart, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, Utc};
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use qrcode::{render::svg, QrCode};
use rand::RngCore;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path as FsPath, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration as StdDuration, Instant, SystemTime, UNIX_EPOCH},
};
use url::Url;
use uuid::Uuid;
use webauthn_rs::prelude::{
    Passkey, PasskeyAuthentication, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential, Webauthn, WebauthnBuilder,
};

use crate::audit::log_event;
use crate::auth::{
    build_session_cookie, create_token, hash_password, is_user_blocked, row_to_user,
    verify_password, verify_totp_challenge_token, AuthUser, USER_SELECT_COLS,
};
use crate::crypto::{decrypt_secret, encrypt_secret};
use crate::models::{
    AuditLogEntry, PasskeyInfo, ProfileRaSummary, User, UserProfile, UserProfileBadge,
    UserProfileStats,
};
use crate::retroachievements::build_profile_ra_summary;
use crate::AppState;

type HmacSha1 = Hmac<Sha1>;

const CHALLENGE_TTL: StdDuration = StdDuration::from_secs(300);

struct PendingReg {
    user_id: i64,
    state: PasskeyRegistration,
    rp_id: String,
    rp_origin: Url,
    created_at: Instant,
}

struct PendingAuth {
    expected_user_id: Option<i64>,
    state: PasskeyAuthentication,
    rp_id: String,
    rp_origin: Url,
    created_at: Instant,
}

static REG_CHALLENGES: OnceLock<Mutex<HashMap<String, PendingReg>>> = OnceLock::new();
static AUTH_CHALLENGES: OnceLock<Mutex<HashMap<String, PendingAuth>>> = OnceLock::new();

fn reg_store() -> &'static Mutex<HashMap<String, PendingReg>> {
    REG_CHALLENGES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn auth_store() -> &'static Mutex<HashMap<String, PendingAuth>> {
    AUTH_CHALLENGES.get_or_init(|| Mutex::new(HashMap::new()))
}

// ---------------------------------------------------------------------------
// RFC 6238 TOTP Helpers (SHA-1, 6 digits, 30s period, ±1 step window)
// ---------------------------------------------------------------------------

fn generate_totp_secret() -> String {
    let mut bytes = [0u8; 20];
    rand::thread_rng().fill_bytes(&mut bytes);
    BASE32_NOPAD.encode(&bytes)
}

fn compute_totp(secret_bytes: &[u8], counter: u64) -> Option<u32> {
    let mut mac = HmacSha1::new_from_slice(secret_bytes).ok()?;
    mac.update(&counter.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = (hash[19] & 0x0f) as usize;
    let bin_code = ((hash[offset] as u32 & 0x7f) << 24)
        | ((hash[offset + 1] as u32 & 0xff) << 16)
        | ((hash[offset + 2] as u32 & 0xff) << 8)
        | (hash[offset + 3] as u32 & 0xff);
    Some(bin_code % 1_000_000)
}

fn verify_totp_code(secret_b32: &str, code: &str) -> bool {
    let cleaned: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    if cleaned.len() != 6 {
        return false;
    }
    let Ok(provided) = cleaned.parse::<u32>() else {
        return false;
    };
    let clean_secret: String = secret_b32
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '=')
        .collect::<String>()
        .to_ascii_uppercase();
    let Ok(secret_bytes) = BASE32_NOPAD.decode(clean_secret.as_bytes()) else {
        return false;
    };
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let step = now_secs / 30;

    let mut matched = false;
    for delta in [-1i64, 0, 1] {
        let candidate_step = (step as i64 + delta).max(0) as u64;
        if let Some(expected) = compute_totp(&secret_bytes, candidate_step) {
            if expected == provided {
                matched = true;
            }
        }
    }
    matched
}

fn build_otpauth_uri(username: &str, secret_b32: &str) -> String {
    let encoded_user = urlencoding::encode(username);
    format!(
        "otpauth://totp/RomVault:{}?secret={}&issuer=RomVault&algorithm=SHA1&digits=6&period=30",
        encoded_user, secret_b32
    )
}

fn generate_qr_svg(data: &str) -> Result<String, String> {
    let code = QrCode::new(data.as_bytes()).map_err(|e| e.to_string())?;
    Ok(code
        .render::<svg::Color>()
        .min_dimensions(220, 220)
        .dark_color(svg::Color("#0f172a"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

fn generate_recovery_codes() -> Vec<String> {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut rng = rand::thread_rng();
    let mut codes = Vec::with_capacity(8);
    for _ in 0..8 {
        let mut raw = [0u8; 8];
        rng.fill_bytes(&mut raw);
        let chars: Vec<char> = raw
            .iter()
            .map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char)
            .collect();
        let code = format!(
            "{}-{}",
            chars[0..4].iter().collect::<String>(),
            chars[4..8].iter().collect::<String>()
        );
        codes.push(code);
    }
    codes
}

fn normalize_recovery_code(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase()
}

fn try_consume_recovery_code(
    conn: &rusqlite::Connection,
    user_id: i64,
    enc_codes: Option<&str>,
    candidate: &str,
    master_secret: &str,
) -> bool {
    let Some(enc) = enc_codes.filter(|s| !s.is_empty()) else {
        return false;
    };
    let plain = decrypt_secret(enc, master_secret);
    let Ok(mut codes) = serde_json::from_str::<Vec<String>>(&plain) else {
        return false;
    };
    let norm = normalize_recovery_code(candidate);
    if norm.len() < 8 {
        return false;
    }
    if let Some(pos) = codes.iter().position(|c| normalize_recovery_code(c) == norm) {
        codes.remove(pos);
        let new_json = serde_json::to_string(&codes).unwrap_or_else(|_| "[]".to_string());
        let new_enc = encrypt_secret(&new_json, master_secret);
        let _ = conn.execute(
            "UPDATE users SET totp_recovery_codes_enc = ?1 WHERE id = ?2",
            params![new_enc, user_id],
        );
        return true;
    }
    false
}

fn count_recovery_codes(enc_codes: Option<&str>, master_secret: &str) -> usize {
    let Some(enc) = enc_codes.filter(|s| !s.is_empty()) else {
        return 0;
    };
    let plain = decrypt_secret(enc, master_secret);
    serde_json::from_str::<Vec<String>>(&plain)
        .map(|v| v.len())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Dynamic WebAuthn RP Builder (works behind HTTPS reverse proxy & localhost)
// ---------------------------------------------------------------------------

fn user_webauthn_uuid(user_id: i64) -> Uuid {
    let mut hasher = Sha256::new();
    hasher.update(b"romvault-webauthn-user-v1:");
    hasher.update(user_id.to_be_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    Uuid::from_bytes(bytes)
}

fn resolve_rp(headers: &HeaderMap) -> Result<(String, Url), String> {
    if let Some(origin_hdr) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if let Ok(url) = Url::parse(origin_hdr.trim()) {
            if let Some(host) = url.host_str() {
                if !host.is_empty() {
                    return Ok((host.to_string(), url));
                }
            }
        }
    }

    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').next().unwrap_or("http").trim())
        .filter(|s| *s == "http" || *s == "https")
        .unwrap_or("http");

    let host_hdr = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(header::HOST))
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').next().unwrap_or("").trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "En-tête Origin ou Host manquant pour WebAuthn".to_string())?;

    let origin_str = format!("{}://{}", proto, host_hdr);
    let url = Url::parse(&origin_str)
        .map_err(|e| format!("Origine WebAuthn invalide ({}): {}", origin_str, e))?;
    let rp_id = url
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "Domaine RP introuvable pour WebAuthn".to_string())?
        .to_string();

    Ok((rp_id, url))
}

fn build_webauthn(rp_id: &str, rp_origin: &Url) -> Result<Webauthn, String> {
    WebauthnBuilder::new(rp_id, rp_origin)
        .map_err(|e| format!("Configuration WebAuthn invalide : {}", e))?
        .rp_name("RomVault")
        .build()
        .map_err(|e| format!("Impossible d'initialiser WebAuthn : {}", e))
}

// ---------------------------------------------------------------------------
// Profile Customization, Validation, Badges & Gamification Helpers
// ---------------------------------------------------------------------------

pub const AVATAR_PRESETS: &[&str] = &[
    "preset:gameboy",
    "preset:snes",
    "preset:psx",
    "preset:switch",
    "preset:arcade",
    "preset:dreamcast",
    "preset:n64",
    "preset:trophy",
    "preset:pixel_heart",
    "preset:pixel_star",
    "preset:cartridge",
    "preset:crown",
];

pub const BANNER_PRESETS: &[&str] = &[
    "preset:synthwave",
    "preset:cyber_arcade",
    "preset:gameboy_matrix",
    "preset:famicom_gold",
    "preset:playstation_midnight",
    "preset:switch_neon",
    "preset:emerald_vault",
    "preset:nebula_violet",
];

pub fn is_valid_avatar_preset(value: &str) -> bool {
    AVATAR_PRESETS.contains(&value.trim())
}

pub fn is_valid_banner_preset(value: &str) -> bool {
    BANNER_PRESETS.contains(&value.trim())
}

pub fn is_valid_accent_color(value: &str) -> bool {
    let v = value.trim();
    v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit())
}

pub fn compute_email_hash(email: &str) -> String {
    let normalized = email.trim().to_ascii_lowercase();
    let mut hasher = Sha256::new();
    hasher.update(b"romvault-email-v1:");
    hasher.update(normalized.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn detect_image_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes[..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
        return Some("png");
    }
    if bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF] {
        return Some("jpg");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

/// Returns true only if `ip` is a globally routable public IP address (rejects loopback,
/// RFC1918 private, link-local, CGNAT, ULA, multicast, unspecified, documentation, and
/// IPv4-mapped private IPv6 addresses).
pub fn is_public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            if v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
            {
                return false;
            }
            // 0.0.0.0/8 ("this network")
            if o[0] == 0 {
                return false;
            }
            // CGNAT 100.64.0.0/10
            if o[0] == 100 && (o[1] & 0b1100_0000) == 64 {
                return false;
            }
            // Benchmarking 198.18.0.0/15
            if o[0] == 198 && (o[1] == 18 || o[1] == 19) {
                return false;
            }
            // Reserved / Class E 240.0.0.0/4
            if o[0] >= 240 {
                return false;
            }
            true
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_ip(std::net::IpAddr::V4(v4));
            }
            if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
                return false;
            }
            let seg = v6.segments();
            // ULA fc00::/7
            if (seg[0] & 0xfe00) == 0xfc00 {
                return false;
            }
            // Link-local fe80::/10
            if (seg[0] & 0xffc0) == 0xfe80 {
                return false;
            }
            // Deprecated site-local fec0::/10
            if (seg[0] & 0xffc0) == 0xfec0 {
                return false;
            }
            // Documentation 2001:db8::/32
            if seg[0] == 0x2001 && seg[1] == 0x0db8 {
                return false;
            }
            true
        }
    }
}

/// Validates that a user-supplied URL is syntactically safe for outbound HTTP(S) image fetches
/// (http/https only, no embedded credentials, no localhost/private IP literals).
pub fn validate_public_url(raw_url: &str) -> Result<Url, (StatusCode, String)> {
    let parsed = Url::parse(raw_url.trim())
        .map_err(|_| (StatusCode::BAD_REQUEST, "URL distante invalide".to_string()))?;

    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err((
            StatusCode::BAD_REQUEST,
            "Seuls les protocoles http:// et https:// sont autorisés".to_string(),
        ));
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Les identifiants intégrés dans l'URL sont interdits".to_string(),
        ));
    }

    let Some(host) = parsed.host() else {
        return Err((StatusCode::BAD_REQUEST, "Hôte manquant dans l'URL".to_string()));
    };

    match host {
        url::Host::Ipv4(v4) => {
            if !is_public_ip(std::net::IpAddr::V4(v4)) {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "Adresse IP privée ou locale interdite".to_string(),
                ));
            }
        }
        url::Host::Ipv6(v6) => {
            if !is_public_ip(std::net::IpAddr::V6(v6)) {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "Adresse IPv6 privée ou locale interdite".to_string(),
                ));
            }
        }
        url::Host::Domain(domain) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower.is_empty()
                || lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
            {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "Nom d'hôte local ou privé interdit".to_string(),
                ));
            }
        }
    }

    Ok(parsed)
}

/// Downloads an image from a public HTTP(S) URL with SSRF protection (DNS validation on every hop,
/// max 3 redirects) and bounded streaming reads (never allocates more than `max_bytes`).
pub async fn download_public_image_bytes(
    url: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, Option<String>), (StatusCode, String)> {
    const MAX_REDIRECTS: usize = 3;
    let mut current_url = url.trim().to_string();

    for redirect_count in 0..=MAX_REDIRECTS {
        let parsed = validate_public_url(&current_url)?;
        let port = parsed.port_or_known_default().unwrap_or(80);
        let host_str = parsed
            .host_str()
            .ok_or_else(|| (StatusCode::BAD_REQUEST, "Hôte manquant dans l'URL".to_string()))?;

        let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host_str, port))
            .await
            .map_err(|e| {
                (
                    StatusCode::BAD_GATEWAY,
                    format!("Résolution DNS impossible : {}", e),
                )
            })?
            .collect();

        if addrs.is_empty() {
            return Err((
                StatusCode::BAD_GATEWAY,
                "Aucune adresse IP trouvée pour l'hôte distant".to_string(),
            ));
        }

        for addr in &addrs {
            if !is_public_ip(addr.ip()) {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "L'hôte résout vers une adresse réseau privée ou interdite".to_string(),
                ));
            }
        }

        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(StdDuration::from_secs(20));

        if let Some(url::Host::Domain(domain)) = parsed.host() {
            builder = builder.resolve(domain, addrs[0]);
        }

        let client = builder.build().map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Erreur client HTTP : {}", e),
            )
        })?;

        let mut resp = client.get(parsed.clone()).send().await.map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                format!("Téléchargement impossible : {}", e),
            )
        })?;

        if resp.status().is_redirection() {
            if redirect_count >= MAX_REDIRECTS {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "Trop de redirections HTTP".to_string(),
                ));
            }
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| {
                    (
                        StatusCode::BAD_GATEWAY,
                        "Redirection HTTP sans en-tête Location".to_string(),
                    )
                })?;
            let next_url = parsed.join(loc).map_err(|_| {
                (
                    StatusCode::BAD_REQUEST,
                    "URL de redirection invalide".to_string(),
                )
            })?;
            current_url = next_url.to_string();
            continue;
        }

        if !resp.status().is_success() {
            return Err((
                StatusCode::BAD_GATEWAY,
                format!(
                    "Le serveur distant a répondu HTTP {}",
                    resp.status().as_u16()
                ),
            ));
        }

        if let Some(len) = resp.content_length() {
            if len > max_bytes as u64 {
                return Err((
                    StatusCode::PAYLOAD_TOO_LARGE,
                    format!(
                        "Image distante trop volumineuse (max {} Mo)",
                        max_bytes / (1024 * 1024)
                    ),
                ));
            }
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());

        let initial_cap = resp
            .content_length()
            .map(|l| (l as usize).min(max_bytes))
            .unwrap_or(0)
            .min(256 * 1024);
        let mut buf = Vec::with_capacity(initial_cap);

        while let Some(chunk) = resp.chunk().await.map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                format!("Erreur lors de la lecture de l'image : {}", e),
            )
        })? {
            if buf.len().saturating_add(chunk.len()) > max_bytes {
                return Err((
                    StatusCode::PAYLOAD_TOO_LARGE,
                    format!(
                        "Image distante trop volumineuse (max {} Mo)",
                        max_bytes / (1024 * 1024)
                    ),
                ));
            }
            buf.extend_from_slice(&chunk);
        }

        return Ok((buf, content_type));
    }

    Err((
        StatusCode::BAD_REQUEST,
        "Trop de redirections HTTP".to_string(),
    ))
}

fn tier_for_thresholds(value: i64, bronze: i64, silver: i64, gold: i64, platinum: i64) -> (&'static str, bool, i64) {
    if value >= platinum {
        ("platinum", true, platinum)
    } else if value >= gold {
        ("gold", true, platinum)
    } else if value >= silver {
        ("silver", true, gold)
    } else if value >= bronze {
        ("bronze", true, silver)
    } else {
        ("bronze", false, bronze)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compute_profile_stats_and_badges(
    downloads_count: i64,
    imports_count: i64,
    edits_count: i64,
    bios_uploads_count: i64,
    total_actions: i64,
    totp_enabled: bool,
    passkeys_count: i64,
    ra_personal_points: i64,
    library_ra_games: i64,
    account_age_days: i64,
) -> UserProfileStats {
    let dl = downloads_count.max(0);
    let imp = imports_count.max(0);
    let ed = edits_count.max(0);
    let bios = bios_uploads_count.max(0);
    let total = total_actions.max(0);
    let pk = passkeys_count.max(0);
    let ra_pts = ra_personal_points.max(0);
    let lib_ra = library_ra_games.max(0);
    let age_days = account_age_days.max(0);

    let xp = dl * 15
        + imp * 40
        + ed * 20
        + bios * 35
        + if totp_enabled { 120 } else { 0 }
        + pk.min(3) * 100
        + (ra_pts / 10).min(2000)
        + (lib_ra * 10).min(500)
        + (age_days / 7).min(52) * 10;

    let (rank_level, rank_title, next_rank_xp) = if xp >= 5000 {
        (6, "Légende 16-Bit", 5000)
    } else if xp >= 2800 {
        (5, "Maître du Vault", 5000)
    } else if xp >= 1400 {
        (4, "Chasseur de Succès", 2800)
    } else if xp >= 600 {
        (3, "Archiviste", 1400)
    } else if xp >= 200 {
        (2, "Collectionneur", 600)
    } else {
        (1, "Novice Rétro", 200)
    };

    let (arch_tier, arch_unlocked, arch_target) = tier_for_thresholds(imp, 1, 10, 50, 150);
    let (exp_tier, exp_unlocked, exp_target) = tier_for_thresholds(dl, 1, 15, 50, 150);
    let (cur_tier, cur_unlocked, cur_target) = tier_for_thresholds(ed, 1, 10, 40, 120);
    let ra_score = ra_pts.max(lib_ra * 25);
    let (ra_tier, ra_unlocked, ra_target) = tier_for_thresholds(ra_score, 50, 500, 2500, 10000);
    let vet_score = age_days.max(if total >= 10 { 7 } else { 0 });
    let (vet_tier, vet_unlocked, vet_target) = tier_for_thresholds(vet_score, 7, 30, 180, 365);

    let badges = vec![
        UserProfileBadge {
            id: "shield_2fa".to_string(),
            title: "Bouclier 2FA".to_string(),
            description: "Double authentification TOTP activée sur le compte".to_string(),
            icon: "shield".to_string(),
            tier: if totp_enabled { "gold" } else { "bronze" }.to_string(),
            unlocked: totp_enabled,
            progress_current: if totp_enabled { 1 } else { 0 },
            progress_target: 1,
        },
        UserProfileBadge {
            id: "hardware_key".to_string(),
            title: "Clé Matérielle".to_string(),
            description: "Au moins une Passkey FIDO2/WebAuthn enregistrée".to_string(),
            icon: "fingerprint".to_string(),
            tier: if pk >= 2 {
                "platinum"
            } else if pk >= 1 {
                "gold"
            } else {
                "bronze"
            }
            .to_string(),
            unlocked: pk >= 1,
            progress_current: pk,
            progress_target: if pk >= 1 { 2 } else { 1 },
        },
        UserProfileBadge {
            id: "archivist".to_string(),
            title: "Archiviste".to_string(),
            description: "Importer des ROMs dans la bibliothèque RomVault".to_string(),
            icon: "upload".to_string(),
            tier: arch_tier.to_string(),
            unlocked: arch_unlocked,
            progress_current: imp,
            progress_target: arch_target,
        },
        UserProfileBadge {
            id: "explorer".to_string(),
            title: "Explorateur".to_string(),
            description: "Télécharger des ROMs et extras depuis le Vault".to_string(),
            icon: "download".to_string(),
            tier: exp_tier.to_string(),
            unlocked: exp_unlocked,
            progress_current: dl,
            progress_target: exp_target,
        },
        UserProfileBadge {
            id: "curator".to_string(),
            title: "Conservateur".to_string(),
            description: "Enrichir les fiches, jaquettes et métadonnées".to_string(),
            icon: "sparkles".to_string(),
            tier: cur_tier.to_string(),
            unlocked: cur_unlocked,
            progress_current: ed,
            progress_target: cur_target,
        },
        UserProfileBadge {
            id: "ra_hunter".to_string(),
            title: "Chasseur de Succès".to_string(),
            description: "Cumuler des points RetroAchievements ou jeux compatibles".to_string(),
            icon: "trophy".to_string(),
            tier: ra_tier.to_string(),
            unlocked: ra_unlocked,
            progress_current: ra_score,
            progress_target: ra_target,
        },
        UserProfileBadge {
            id: "veteran".to_string(),
            title: "Vétéran".to_string(),
            description: "Membre fidèle et actif de la communauté RomVault".to_string(),
            icon: "crown".to_string(),
            tier: vet_tier.to_string(),
            unlocked: vet_unlocked,
            progress_current: vet_score,
            progress_target: vet_target,
        },
    ];

    UserProfileStats {
        downloads_count: dl,
        imports_count: imp,
        edits_count: ed,
        bios_uploads_count: bios,
        total_actions: total,
        xp,
        rank_title: rank_title.to_string(),
        rank_level,
        next_rank_xp,
        badges,
    }
}

fn cleanup_local_profile_media(
    media_dir: &FsPath,
    existing_url: Option<&str>,
    subdir: &str,
    keep_filename: Option<&str>,
) {
    let Some(url) = existing_url else {
        return;
    };
    let prefix = format!("/media/{}/", subdir);
    let Some(rest) = url.strip_prefix(&prefix) else {
        return;
    };
    let clean_name = rest.split('?').next().unwrap_or("").trim();
    if clean_name.is_empty()
        || clean_name.contains('/')
        || clean_name.contains('\\')
        || clean_name.contains("..")
    {
        return;
    }
    if keep_filename == Some(clean_name) {
        return;
    }
    let target = media_dir.join(subdir).join(clean_name);
    let _ = std::fs::remove_file(target);
}

// ---------------------------------------------------------------------------
// Per-User RetroAchievements API Key Helpers
// ---------------------------------------------------------------------------

pub fn resolve_user_ra_api_key(
    pool: &crate::db::DbPool,
    jwt_secret: &str,
    user_id: i64,
) -> Option<String> {
    let conn = pool.get().ok()?;
    let enc: Option<String> = conn
        .query_row(
            "SELECT ra_api_key_enc FROM users WHERE id = ?1",
            params![user_id],
            |r| r.get(0),
        )
        .ok()
        .flatten();
    enc.as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| decrypt_secret(s, jwt_secret).trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn resolve_any_ra_api_key(pool: &crate::db::DbPool, jwt_secret: &str) -> Option<String> {
    if let Ok(settings) = crate::db::get_settings(pool, jwt_secret) {
        let legacy = settings.ra_api_key.trim();
        if !legacy.is_empty() {
            return Some(legacy.to_string());
        }
    }
    let conn = pool.get().ok()?;
    let mut stmt = conn
        .prepare(
            "SELECT ra_api_key_enc FROM users
             WHERE ra_api_key_enc IS NOT NULL AND ra_api_key_enc != ''
             ORDER BY id ASC",
        )
        .ok()?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .ok()?;
    for row in rows.flatten() {
        let plain = decrypt_secret(&row, jwt_secret);
        let trimmed = plain.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Profile Endpoints
// ---------------------------------------------------------------------------

struct RawProfileData {
    user: User,
    banner_url: Option<String>,
    bio: Option<String>,
    favorite_console: Option<String>,
    ra_username: Option<String>,
    ra_api_key: Option<String>,
    email: Option<String>,
    oidc_sub: Option<String>,
    recovery_codes_remaining: usize,
    passkeys_count: i64,
    recent_activity: Vec<AuditLogEntry>,
    downloads_count: i64,
    imports_count: i64,
    edits_count: i64,
    bios_uploads_count: i64,
    total_actions: i64,
    account_age_days: i64,
}

fn load_raw_profile(
    conn: &rusqlite::Connection,
    user_id: i64,
    master_secret: &str,
) -> Result<RawProfileData, String> {
    let sql = format!(
        "SELECT {}, banner_url, bio, favorite_console, ra_username, ra_api_key_enc, email_enc, totp_recovery_codes_enc FROM users WHERE id = ?1",
        USER_SELECT_COLS
    );
    let (user, banner_url, bio, favorite_console, ra_username, ra_api_key_enc, email_enc, codes_enc, oidc_sub): (
        User,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = conn
        .query_row(&sql, params![user_id], |r| {
            Ok((
                row_to_user(r)?,
                r.get(18)?,
                r.get(19)?,
                r.get(20)?,
                r.get(21)?,
                r.get(22)?,
                r.get(23)?,
                r.get(24)?,
                r.get(15).ok().flatten(),
            ))
        })
        .map_err(|e| e.to_string())?;

    let ra_api_key = ra_api_key_enc
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| decrypt_secret(s, master_secret).trim().to_string())
        .filter(|s| !s.is_empty());

    let email = email_enc
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| decrypt_secret(s, master_secret))
        .filter(|s| !s.is_empty());

    let recovery_codes_remaining = count_recovery_codes(codes_enc.as_deref(), master_secret);

    let passkeys_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM webauthn_credentials WHERE user_id = ?1",
            params![user_id],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let (downloads_count, imports_count, edits_count, bios_uploads_count, total_actions): (
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = conn
        .query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN action IN ('download_rom', 'download_extra', 'download_bios') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN action = 'import_rom' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN action IN ('edit_metadata', 'edit_media', 'scrape_game') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN action = 'upload_bios' THEN 1 ELSE 0 END), 0),
                COUNT(*)
             FROM audit_logs
             WHERE user_id = ?1 OR username = ?2 COLLATE NOCASE",
            params![user_id, user.username],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap_or((0, 0, 0, 0, 0));

    let recent_activity: Vec<AuditLogEntry> = conn
        .prepare(
            "SELECT id, user_id, username, action, category, target_type, target_id, target_name, details, created_at
             FROM audit_logs
             WHERE user_id = ?1 OR username = ?2 COLLATE NOCASE
             ORDER BY id DESC
             LIMIT 25",
        )
        .ok()
        .and_then(|mut s| {
            s.query_map(params![user_id, user.username], |r| {
                Ok(AuditLogEntry {
                    id: r.get(0)?,
                    user_id: r.get(1)?,
                    username: r.get(2)?,
                    action: r.get(3)?,
                    category: r.get(4)?,
                    target_type: r.get(5)?,
                    target_id: r.get(6)?,
                    target_name: r.get(7)?,
                    details: r.get(8)?,
                    created_at: r.get(9)?,
                })
            })
            .ok()
            .map(|it| it.filter_map(|x| x.ok()).collect())
        })
        .unwrap_or_default();

    let account_age_days = DateTime::parse_from_rfc3339(&user.created_at)
        .map(|dt| (Utc::now() - dt.with_timezone(&Utc)).num_days().max(0))
        .unwrap_or(0);

    Ok(RawProfileData {
        user,
        banner_url,
        bio,
        favorite_console,
        ra_username,
        ra_api_key,
        email,
        oidc_sub,
        recovery_codes_remaining,
        passkeys_count,
        recent_activity,
        downloads_count,
        imports_count,
        edits_count,
        bios_uploads_count,
        total_actions,
        account_age_days,
    })
}

async fn build_full_user_profile(
    state: &AppState,
    user_id: i64,
    force_ra_refresh: bool,
) -> Result<UserProfile, String> {
    let raw = {
        let conn = state.db.get().map_err(|e| e.to_string())?;
        load_raw_profile(&conn, user_id, &state.config.jwt_secret)?
    };

    let ra_api_key_set = raw
        .ra_api_key
        .as_deref()
        .map(|s| !s.is_empty())
        .unwrap_or(false);

    let ra_summary = build_profile_ra_summary(
        &state.http,
        &state.db,
        &state.config.jwt_secret,
        raw.ra_username.as_deref(),
        raw.ra_api_key.as_deref(),
        force_ra_refresh,
    )
    .await;

    let stats = compute_profile_stats_and_badges(
        raw.downloads_count,
        raw.imports_count,
        raw.edits_count,
        raw.bios_uploads_count,
        raw.total_actions,
        raw.user.totp_enabled,
        raw.passkeys_count,
        ra_summary.total_points + ra_summary.total_softcore_points,
        ra_summary.library_ra_games,
        raw.account_age_days,
    );

    Ok(UserProfile {
        id: raw.user.id,
        username: raw.user.username,
        display_name: raw.user.display_name,
        email: raw.email,
        avatar_url: raw.user.avatar_url,
        banner_url: raw.banner_url,
        bio: raw.bio,
        favorite_console: raw.favorite_console,
        accent_color: raw.user.accent_color,
        ra_username: raw.ra_username,
        ra_api_key_set,
        role: raw.user.role,
        can_download: raw.user.can_download,
        can_import: raw.user.can_import,
        can_edit_metadata: raw.user.can_edit_metadata,
        can_delete: raw.user.can_delete,
        totp_enabled: raw.user.totp_enabled,
        oidc_linked: raw.user.oidc_linked,
        oidc_provider: raw.user.oidc_provider,
        oidc_sub: raw.oidc_sub,
        has_local_password: raw.user.has_local_password,
        recovery_codes_remaining: raw.recovery_codes_remaining,
        passkeys_count: raw.passkeys_count,
        created_at: raw.user.created_at,
        last_login_at: raw.user.last_login_at,
        recent_activity: raw.recent_activity,
        stats,
        ra_summary,
    })
}

pub async fn get_profile(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    match build_full_user_profile(&state, auth.id, false).await {
        Ok(profile) => Json(profile).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct UpdateProfileRequest {
    pub display_name: Option<String>,
    pub email: Option<String>,
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(default)]
    pub favorite_console: Option<String>,
    #[serde(default)]
    pub accent_color: Option<String>,
    #[serde(default)]
    pub ra_username: Option<String>,
    #[serde(default)]
    pub ra_api_key: Option<String>,
    #[serde(default)]
    pub clear_ra_api_key: Option<bool>,
    #[serde(default)]
    pub avatar_preset: Option<String>,
    #[serde(default)]
    pub banner_preset: Option<String>,
}

pub async fn update_profile(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateProfileRequest>,
) -> impl IntoResponse {
    let display_name = req
        .display_name
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(ref dn) = display_name {
        if dn.chars().count() > 80 {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Le nom d'affichage ne peut pas dépasser 80 caractères" })),
            )
                .into_response();
        }
    }

    let email_plain = req
        .email
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(ref em) = email_plain {
        if !em.contains('@') || !em.contains('.') || em.len() > 160 {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Adresse e-mail invalide" })),
            )
                .into_response();
        }
    }

    let bio = req
        .bio
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(ref b) = bio {
        if b.chars().count() > 280 {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "La bio ne peut pas dépasser 280 caractères" })),
            )
                .into_response();
        }
    }

    let favorite_console = req
        .favorite_console
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(ref fc) = favorite_console {
        if crate::systems::find_system(fc).is_none() {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Console favorite inconnue" })),
            )
                .into_response();
        }
    }

    let accent_color = req
        .accent_color
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(ref ac) = accent_color {
        if !is_valid_accent_color(ac) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Couleur d'accent invalide (format #RRGGBB attendu)" })),
            )
                .into_response();
        }
    }

    let ra_username = req
        .ra_username
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(ref rau) = ra_username {
        if rau.chars().count() > 64 {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Pseudo RetroAchievements trop long (max 64 caractères)" })),
            )
                .into_response();
        }
    }

    let ra_api_key_new = req
        .ra_api_key
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(ref rak) = ra_api_key_new {
        if rak.chars().count() > 256 {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Clé API RetroAchievements trop longue (max 256 caractères)" })),
            )
                .into_response();
        }
    }

    if let Some(ref ap) = req.avatar_preset {
        let trimmed = ap.trim();
        if !trimmed.is_empty() && !is_valid_avatar_preset(trimmed) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Preset d'avatar invalide" })),
            )
                .into_response();
        }
    }

    if let Some(ref bp) = req.banner_preset {
        let trimmed = bp.trim();
        if !trimmed.is_empty() && !is_valid_banner_preset(trimmed) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "Thème de bannière invalide" })),
            )
                .into_response();
        }
    }

    let email_enc = email_plain
        .as_deref()
        .map(|em| encrypt_secret(em, &state.config.jwt_secret));
    let email_hash = email_plain.as_deref().map(compute_email_hash);

    let ra_username_changed = {
        let conn = match state.db.get() {
            Ok(c) => c,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response()
            }
        };

        let (existing_avatar, existing_banner, existing_ra_username): (
            Option<String>,
            Option<String>,
            Option<String>,
        ) = conn
            .query_row(
                "SELECT avatar_url, banner_url, ra_username FROM users WHERE id = ?1",
                params![auth.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap_or((None, None, None));

        let ra_username_changed = existing_ra_username != ra_username;

        if let Err(e) = conn.execute(
            "UPDATE users
             SET display_name = ?1,
                 email_enc = ?2,
                 email_hash = ?3,
                 bio = ?4,
                 favorite_console = ?5,
                 accent_color = ?6,
                 ra_username = ?7
             WHERE id = ?8",
            params![
                display_name,
                email_enc,
                email_hash,
                bio,
                favorite_console,
                accent_color,
                ra_username,
                auth.id
            ],
        ) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }

        if req.clear_ra_api_key == Some(true) {
            if let Err(e) = conn.execute(
                "UPDATE users SET ra_api_key_enc = NULL WHERE id = ?1",
                params![auth.id],
            ) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response();
            }
        } else if let Some(ref key) = ra_api_key_new {
            let enc = encrypt_secret(key, &state.config.jwt_secret);
            if let Err(e) = conn.execute(
                "UPDATE users SET ra_api_key_enc = ?1 WHERE id = ?2",
                params![enc, auth.id],
            ) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response();
            }
        }

        let media_dir = state.config.media_dir();
        if let Some(ref ap) = req.avatar_preset {
            let next_avatar = if ap.trim().is_empty() {
                None
            } else {
                Some(ap.trim().to_string())
            };
            cleanup_local_profile_media(&media_dir, existing_avatar.as_deref(), "avatars", None);
            let _ = conn.execute(
                "UPDATE users SET avatar_url = ?1 WHERE id = ?2",
                params![next_avatar, auth.id],
            );
        }

        if let Some(ref bp) = req.banner_preset {
            let next_banner = if bp.trim().is_empty() {
                None
            } else {
                Some(bp.trim().to_string())
            };
            cleanup_local_profile_media(&media_dir, existing_banner.as_deref(), "banners", None);
            let _ = conn.execute(
                "UPDATE users SET banner_url = ?1 WHERE id = ?2",
                params![next_banner, auth.id],
            );
        }

        ra_username_changed
    };

    let ra_changed =
        req.clear_ra_api_key == Some(true) || ra_api_key_new.is_some() || ra_username_changed;

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "profile_updated",
        "security",
        Some("user"),
        Some(&auth.id.to_string()),
        Some(&auth.username),
        Some("Profil et personnalisation mis à jour"),
    );

    match build_full_user_profile(&state, auth.id, ra_changed).await {
        Ok(profile) => Json(profile).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn save_profile_media_bytes(
    auth: AuthUser,
    state: Arc<AppState>,
    bytes: &[u8],
    subdir: &'static str,
    column: &'static str,
    action_name: &'static str,
    log_detail: &'static str,
) -> axum::response::Response {
    if bytes.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Fichier image vide" })),
        )
            .into_response();
    }

    let Some(ext) = detect_image_magic(bytes) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Format d'image non pris en charge (PNG, JPEG, WebP ou GIF uniquement)"
            })),
        )
            .into_response();
    };

    let media_dir = state.config.media_dir();
    let target_dir = media_dir.join(subdir);
    if let Err(e) = std::fs::create_dir_all(&target_dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("Impossible de créer le dossier média : {}", e) })),
        )
            .into_response();
    }

    let filename = format!("user_{}.{}", auth.id, ext);
    let dest_path = target_dir.join(&filename);
    if let Err(e) = std::fs::write(&dest_path, bytes) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("Impossible d'enregistrer l'image : {}", e) })),
        )
            .into_response();
    }

    let version = Utc::now().timestamp();
    let public_url = format!("/media/{}/{}?v={}", subdir, filename, version);

    {
        let conn = match state.db.get() {
            Ok(c) => c,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response()
            }
        };

        let existing_sql = format!("SELECT {} FROM users WHERE id = ?1", column);
        let existing: Option<String> = conn
            .query_row(&existing_sql, params![auth.id], |r| r.get(0))
            .ok()
            .flatten();

        let update_sql = format!("UPDATE users SET {} = ?1 WHERE id = ?2", column);
        if let Err(e) = conn.execute(&update_sql, params![public_url, auth.id]) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }

        cleanup_local_profile_media(&media_dir, existing.as_deref(), subdir, Some(&filename));
    }

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        action_name,
        "security",
        Some("user"),
        Some(&auth.id.to_string()),
        Some(&auth.username),
        Some(log_detail),
    );

    match build_full_user_profile(&state, auth.id, false).await {
        Ok(profile) => Json(profile).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn handle_profile_media_upload(
    auth: AuthUser,
    state: Arc<AppState>,
    mut multipart: Multipart,
    subdir: &'static str,
    column: &'static str,
    max_bytes: usize,
    action_name: &'static str,
    log_detail: &'static str,
) -> impl IntoResponse {
    let mut file_bytes: Option<Vec<u8>> = None;
    while let Ok(Some(field)) = multipart.next_field().await {
        let is_file = field.file_name().is_some()
            || matches!(field.name(), Some("file") | Some("avatar") | Some("banner"));
        if !is_file {
            continue;
        }
        match field.bytes().await {
            Ok(b) => {
                if b.len() > max_bytes {
                    return (
                        StatusCode::PAYLOAD_TOO_LARGE,
                        Json(serde_json::json!({
                            "error": format!("Image trop volumineuse (max {} Mo)", max_bytes / (1024 * 1024))
                        })),
                    )
                        .into_response();
                }
                file_bytes = Some(b.to_vec());
                break;
            }
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": format!("Lecture du fichier impossible : {}", e) })),
                )
                    .into_response();
            }
        }
    }

    let Some(bytes) = file_bytes else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Aucun fichier image reçu" })),
        )
            .into_response();
    };

    save_profile_media_bytes(auth, state, &bytes, subdir, column, action_name, log_detail).await
}

pub async fn upload_profile_avatar(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    multipart: Multipart,
) -> impl IntoResponse {
    handle_profile_media_upload(
        auth,
        state,
        multipart,
        "avatars",
        "avatar_url",
        8 * 1024 * 1024,
        "profile_avatar_updated",
        "Avatar personnalisé mis à jour",
    )
    .await
}

pub async fn delete_profile_avatar(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    {
        let conn = match state.db.get() {
            Ok(c) => c,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response()
            }
        };
        let existing: Option<String> = conn
            .query_row(
                "SELECT avatar_url FROM users WHERE id = ?1",
                params![auth.id],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        cleanup_local_profile_media(
            &state.config.media_dir(),
            existing.as_deref(),
            "avatars",
            None,
        );
        if let Err(e) = conn.execute(
            "UPDATE users SET avatar_url = NULL WHERE id = ?1",
            params![auth.id],
        ) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    }

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "profile_avatar_deleted",
        "security",
        Some("user"),
        Some(&auth.id.to_string()),
        Some(&auth.username),
        Some("Avatar personnalisé supprimé"),
    );

    match build_full_user_profile(&state, auth.id, false).await {
        Ok(profile) => Json(profile).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn upload_profile_banner(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    multipart: Multipart,
) -> impl IntoResponse {
    handle_profile_media_upload(
        auth,
        state,
        multipart,
        "banners",
        "banner_url",
        12 * 1024 * 1024,
        "profile_banner_updated",
        "Bannière de profil personnalisée mise à jour",
    )
    .await
}

pub async fn delete_profile_banner(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    {
        let conn = match state.db.get() {
            Ok(c) => c,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response()
            }
        };
        let existing: Option<String> = conn
            .query_row(
                "SELECT banner_url FROM users WHERE id = ?1",
                params![auth.id],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        cleanup_local_profile_media(
            &state.config.media_dir(),
            existing.as_deref(),
            "banners",
            None,
        );
        if let Err(e) = conn.execute(
            "UPDATE users SET banner_url = NULL WHERE id = ?1",
            params![auth.id],
        ) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    }

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "profile_banner_deleted",
        "security",
        Some("user"),
        Some(&auth.id.to_string()),
        Some(&auth.username),
        Some("Bannière de profil supprimée"),
    );

    match build_full_user_profile(&state, auth.id, false).await {
        Ok(profile) => Json(profile).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

// ---------------------------------------------------------------------------
// Profile Multi-Source Media Library, Online Search & URL Application
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileMediaItem {
    pub url: String,
    pub label: String,
    pub source: String,
    pub kind: String, // "avatar" | "banner"
    pub game_title: Option<String>,
    pub system_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileMediaLibraryResponse {
    pub banners: Vec<ProfileMediaItem>,
    pub avatars: Vec<ProfileMediaItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileMediaSearchResponse {
    pub items: Vec<ProfileMediaItem>,
    pub suggestions: Vec<String>,
}

#[derive(Deserialize)]
pub struct ProfileMediaSearchQuery {
    pub kind: Option<String>,
    pub query: Option<String>,
}

#[derive(Deserialize)]
pub struct SetProfileMediaUrlRequest {
    pub url: String,
}

const CURATED_BANNER_SUGGESTIONS: &[&str] = &[
    "Zelda",
    "Metroid",
    "Mario",
    "Pokémon",
    "Final Fantasy",
    "Cyberpunk",
    "Hollow Knight",
    "Sonic",
];

const DICEBEAR_STYLES: &[(&str, &str)] = &[
    ("pixel-art", "Pixel Art"),
    ("bottts", "Robots"),
    ("adventurer", "Adventurer"),
    ("lorelei", "Lorelei"),
    ("fun-emoji", "Fun Emoji"),
    ("thumbs", "Thumbs"),
    ("identicon", "Identicon"),
    ("shapes", "Shapes"),
];

pub fn generate_dicebear_avatar_candidates(seed_input: &str) -> Vec<ProfileMediaItem> {
    let trimmed = seed_input.trim();
    let base_seed = if trimmed.is_empty() {
        "RomVault"
    } else {
        trimmed
    };

    let mut out = Vec::with_capacity(DICEBEAR_STYLES.len() * 2);
    for (style, style_label) in DICEBEAR_STYLES {
        let enc = urlencoding::encode(base_seed);
        out.push(ProfileMediaItem {
            url: format!(
                "https://api.dicebear.com/9.x/{}/png?seed={}&size=256",
                style, enc
            ),
            label: (*style_label).to_string(),
            source: "DiceBear".to_string(),
            kind: "avatar".to_string(),
            game_title: None,
            system_id: None,
        });
    }
    for (style, style_label) in DICEBEAR_STYLES {
        let alt_seed = format!("{}-retro", base_seed);
        let enc = urlencoding::encode(&alt_seed);
        out.push(ProfileMediaItem {
            url: format!(
                "https://api.dicebear.com/9.x/{}/png?seed={}&size=256",
                style, enc
            ),
            label: format!("{} #2", style_label),
            source: "DiceBear".to_string(),
            kind: "avatar".to_string(),
            game_title: None,
            system_id: None,
        });
    }
    out
}

pub fn resolve_local_media_path(media_dir: &FsPath, url: &str) -> Result<PathBuf, String> {
    let clean_url = url.trim().split('?').next().unwrap_or("").trim();
    let Some(rel) = clean_url.strip_prefix("/media/") else {
        return Err("Le chemin média local doit commencer par /media/".to_string());
    };
    if rel.is_empty() || rel.contains("..") || rel.contains('\\') || rel.starts_with('/') {
        return Err("Chemin média local invalide".to_string());
    }
    let rel_path = FsPath::new(rel);
    if !rel_path
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err("Chemin média local non autorisé".to_string());
    }

    let candidate = media_dir.join(rel_path);
    if !candidate.is_file() {
        return Err("Fichier média local introuvable".to_string());
    }

    if let (Ok(canon_root), Ok(canon_file)) = (
        std::fs::canonicalize(media_dir),
        std::fs::canonicalize(&candidate),
    ) {
        if !canon_file.starts_with(&canon_root) {
            return Err("Accès média hors du répertoire autorisé".to_string());
        }
        return Ok(canon_file);
    }

    Ok(candidate)
}

fn load_library_banner_items(
    conn: &rusqlite::Connection,
    limit: usize,
) -> Vec<ProfileMediaItem> {
    let mut banners = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    if let Ok(mut stmt) = conn.prepare(
        "SELECT title, system_id, fanart_url
         FROM games
         WHERE fanart_url IS NOT NULL AND TRIM(fanart_url) != ''
         ORDER BY rating DESC NULLS LAST, updated_at DESC
         LIMIT ?1",
    ) {
        if let Ok(rows) = stmt.query_map(params![limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }) {
            for (title, system_id, url) in rows.flatten() {
                if seen.insert(url.clone()) {
                    banners.push(ProfileMediaItem {
                        url,
                        label: format!("{} — Fanart", title),
                        source: "Bibliothèque".to_string(),
                        kind: "banner".to_string(),
                        game_title: Some(title),
                        system_id: Some(system_id),
                    });
                    if banners.len() >= limit {
                        return banners;
                    }
                }
            }
        }
    }

    let remaining = limit.saturating_sub(banners.len());
    if remaining > 0 {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT title, system_id, screenshot_url
             FROM games
             WHERE screenshot_url IS NOT NULL AND TRIM(screenshot_url) != ''
             ORDER BY rating DESC NULLS LAST, updated_at DESC
             LIMIT ?1",
        ) {
            if let Ok(rows) = stmt.query_map(params![(remaining * 2) as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (title, system_id, url) in rows.flatten() {
                    if seen.insert(url.clone()) {
                        banners.push(ProfileMediaItem {
                            url,
                            label: format!("{} — Capture", title),
                            source: "Bibliothèque".to_string(),
                            kind: "banner".to_string(),
                            game_title: Some(title),
                            system_id: Some(system_id),
                        });
                        if banners.len() >= limit {
                            break;
                        }
                    }
                }
            }
        }
    }

    banners
}

fn load_library_avatar_items(
    conn: &rusqlite::Connection,
    limit: usize,
) -> Vec<ProfileMediaItem> {
    let mut avatars = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    if let Ok(mut stmt) = conn.prepare(
        "SELECT title, system_id, box_art_url
         FROM games
         WHERE box_art_url IS NOT NULL AND TRIM(box_art_url) != ''
         ORDER BY rating DESC NULLS LAST, updated_at DESC
         LIMIT ?1",
    ) {
        if let Ok(rows) = stmt.query_map(params![limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }) {
            for (title, system_id, url) in rows.flatten() {
                if seen.insert(url.clone()) {
                    avatars.push(ProfileMediaItem {
                        url,
                        label: format!("{} — Jaquette", title),
                        source: "Bibliothèque".to_string(),
                        kind: "avatar".to_string(),
                        game_title: Some(title),
                        system_id: Some(system_id),
                    });
                    if avatars.len() >= limit {
                        return avatars;
                    }
                }
            }
        }
    }

    let remaining = limit.saturating_sub(avatars.len());
    if remaining > 0 {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT title, system_id, wheel_url
             FROM games
             WHERE wheel_url IS NOT NULL AND TRIM(wheel_url) != ''
             ORDER BY rating DESC NULLS LAST, updated_at DESC
             LIMIT ?1",
        ) {
            if let Ok(rows) = stmt.query_map(params![(remaining * 2) as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (title, system_id, url) in rows.flatten() {
                    if seen.insert(url.clone()) {
                        avatars.push(ProfileMediaItem {
                            url,
                            label: format!("{} — Logo", title),
                            source: "Bibliothèque".to_string(),
                            kind: "avatar".to_string(),
                            game_title: Some(title),
                            system_id: Some(system_id),
                        });
                        if avatars.len() >= limit {
                            break;
                        }
                    }
                }
            }
        }
    }

    avatars
}

pub async fn get_profile_media_library(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let banners = load_library_banner_items(&conn, 40);
    let avatars = load_library_avatar_items(&conn, 40);

    Json(ProfileMediaLibraryResponse { banners, avatars }).into_response()
}

pub async fn search_profile_media(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Query(q): Query<ProfileMediaSearchQuery>,
) -> impl IntoResponse {
    let kind = if q.kind.as_deref().map(|s| s.eq_ignore_ascii_case("banner")).unwrap_or(false) {
        "banner"
    } else {
        "avatar"
    };
    let query_str = q.query.as_deref().unwrap_or("").trim();
    let suggestions: Vec<String> = CURATED_BANNER_SUGGESTIONS
        .iter()
        .map(|s| (*s).to_string())
        .collect();

    if kind == "avatar" {
        let seed = if query_str.is_empty() {
            auth.username.as_str()
        } else {
            query_str
        };
        let mut items = generate_dicebear_avatar_candidates(seed);
        let mut seen: HashSet<String> = items.iter().map(|i| i.url.clone()).collect();

        if query_str.chars().count() >= 2 {
            if let Ok(settings) = crate::db::get_settings(&state.db, &state.config.jwt_secret) {
                let mut candidates = crate::scraper::search_media_candidates(
                    &state.http,
                    &settings,
                    "",
                    "",
                    query_str,
                )
                .await;
                candidates.sort_by_key(|c| match c.suggested_kind.as_str() {
                    "box" => 0,
                    "fanart" => 1,
                    _ => 2,
                });
                for c in candidates {
                    if seen.insert(c.url.clone()) {
                        items.push(ProfileMediaItem {
                            url: c.url,
                            label: c.label,
                            source: c.source,
                            kind: "avatar".to_string(),
                            game_title: None,
                            system_id: None,
                        });
                    }
                }
            }
        }

        return Json(ProfileMediaSearchResponse { items, suggestions }).into_response();
    }

    // Banner search
    if query_str.chars().count() < 2 {
        let items = state
            .db
            .get()
            .map(|conn| load_library_banner_items(&conn, 16))
            .unwrap_or_default();
        return Json(ProfileMediaSearchResponse { items, suggestions }).into_response();
    }

    let settings = match crate::db::get_settings(&state.db, &state.config.jwt_secret) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let mut candidates =
        crate::scraper::search_media_candidates(&state.http, &settings, "", "", query_str).await;
    candidates.sort_by_key(|c| match c.suggested_kind.as_str() {
        "fanart" => 0,
        "ss" => 1,
        _ => 2,
    });

    let mut seen: HashSet<String> = HashSet::new();
    let mut items = Vec::new();
    for c in candidates {
        if seen.insert(c.url.clone()) {
            items.push(ProfileMediaItem {
                url: c.url,
                label: c.label,
                source: c.source,
                kind: "banner".to_string(),
                game_title: None,
                system_id: None,
            });
        }
    }

    Json(ProfileMediaSearchResponse { items, suggestions }).into_response()
}

async fn handle_profile_media_from_url(
    auth: AuthUser,
    state: Arc<AppState>,
    raw_url: &str,
    subdir: &'static str,
    column: &'static str,
    max_bytes: usize,
    action_name: &'static str,
    log_detail: &'static str,
) -> axum::response::Response {
    let url = raw_url.trim();
    if url.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "URL d'image manquante" })),
        )
            .into_response();
    }

    let bytes: Vec<u8> = if url.starts_with("/media/") {
        let src_path = match resolve_local_media_path(&state.config.media_dir(), url) {
            Ok(p) => p,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response()
            }
        };
        if let Ok(meta) = std::fs::metadata(&src_path) {
            if meta.len() > max_bytes as u64 {
                return (
                    StatusCode::PAYLOAD_TOO_LARGE,
                    Json(serde_json::json!({
                        "error": format!("Image trop volumineuse (max {} Mo)", max_bytes / (1024 * 1024))
                    })),
                )
                    .into_response();
            }
        }
        match std::fs::read(&src_path) {
            Ok(b) => b,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": format!("Impossible de lire le média local : {}", e) })),
                )
                    .into_response()
            }
        }
    } else if url.starts_with("https://") || url.starts_with("http://") {
        match download_public_image_bytes(url, max_bytes).await {
            Ok((b, _ct)) => b,
            Err((status, msg)) => {
                return (status, Json(serde_json::json!({ "error": msg }))).into_response();
            }
        }
    } else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "URL non prise en charge (utilisez https://, http:// ou un média /media/...)"
            })),
        )
            .into_response();
    };

    save_profile_media_bytes(auth, state, &bytes, subdir, column, action_name, log_detail).await
}

pub async fn set_profile_avatar_from_url(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetProfileMediaUrlRequest>,
) -> impl IntoResponse {
    handle_profile_media_from_url(
        auth,
        state,
        &req.url,
        "avatars",
        "avatar_url",
        8 * 1024 * 1024,
        "profile_avatar_updated",
        "Avatar personnalisé appliqué depuis une source externe ou la bibliothèque",
    )
    .await
}

pub async fn set_profile_banner_from_url(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetProfileMediaUrlRequest>,
) -> impl IntoResponse {
    handle_profile_media_from_url(
        auth,
        state,
        &req.url,
        "banners",
        "banner_url",
        12 * 1024 * 1024,
        "profile_banner_updated",
        "Bannière personnalisée appliquée depuis une source externe ou la bibliothèque",
    )
    .await
}

pub async fn refresh_profile_ra(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let user_ra_username: Option<String> = state
        .db
        .get()
        .ok()
        .and_then(|conn| {
            conn.query_row(
                "SELECT ra_username FROM users WHERE id = ?1",
                params![auth.id],
                |r| r.get(0),
            )
            .ok()
            .flatten()
        });
    let user_ra_api_key = resolve_user_ra_api_key(&state.db, &state.config.jwt_secret, auth.id);

    let summary: ProfileRaSummary = build_profile_ra_summary(
        &state.http,
        &state.db,
        &state.config.jwt_secret,
        user_ra_username.as_deref(),
        user_ra_api_key.as_deref(),
        true,
    )
    .await;

    Json(summary).into_response()
}

#[derive(Deserialize)]
pub struct ChangeOwnPasswordRequest {
    #[serde(default)]
    pub current_password: String,
    pub new_password: String,
}

pub async fn change_own_password(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<ChangeOwnPasswordRequest>,
) -> impl IntoResponse {
    if req.new_password.len() < 6 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Le nouveau mot de passe doit contenir au moins 6 caractères" })),
        )
            .into_response();
    }

    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let current_hash: String = match conn.query_row(
        "SELECT password_hash FROM users WHERE id = ?1",
        params![auth.id],
        |r| r.get(0),
    ) {
        Ok(h) => h,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Utilisateur introuvable" })),
            )
                .into_response()
        }
    };

    // Allow SSO-only users (password_hash == "!oidc") to define their initial local password without a current password
    let has_local_pw = !current_hash.is_empty() && current_hash != "!oidc";
    if has_local_pw && !verify_password(&req.current_password, &current_hash) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Mot de passe actuel incorrect" })),
        )
            .into_response();
    }

    let new_hash = match hash_password(&req.new_password) {
        Ok(h) => h,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    if let Err(e) = conn.execute(
        "UPDATE users SET password_hash = ?1 WHERE id = ?2",
        params![new_hash, auth.id],
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "password_changed",
        "security",
        Some("user"),
        Some(&auth.id.to_string()),
        Some(&auth.username),
        Some("Mot de passe modifié depuis l'espace profil"),
    );

    Json(serde_json::json!({ "ok": true })).into_response()
}

// ---------------------------------------------------------------------------
// TOTP Endpoints
// ---------------------------------------------------------------------------

pub async fn totp_setup(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let enabled: i64 = conn
        .query_row(
            "SELECT totp_enabled FROM users WHERE id = ?1",
            params![auth.id],
            |r| r.get(0),
        )
        .unwrap_or(0);

    if enabled != 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "La double authentification (TOTP) est déjà activée" })),
        )
            .into_response();
    }

    let secret = generate_totp_secret();
    let otpauth_uri = build_otpauth_uri(&auth.username, &secret);
    let qr_svg = match generate_qr_svg(&otpauth_uri) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    // Store pending secret encrypted while totp_enabled remains 0
    let enc_secret = encrypt_secret(&secret, &state.config.jwt_secret);
    if let Err(e) = conn.execute(
        "UPDATE users SET totp_secret_enc = ?1 WHERE id = ?2 AND totp_enabled = 0",
        params![enc_secret, auth.id],
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    Json(serde_json::json!({
        "secret": secret,
        "otpauth_uri": otpauth_uri,
        "qr_svg": qr_svg,
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct TotpVerifyRequest {
    pub code: String,
}

pub async fn totp_verify(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<TotpVerifyRequest>,
) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let (enabled, secret_enc): (i64, Option<String>) = match conn.query_row(
        "SELECT totp_enabled, totp_secret_enc FROM users WHERE id = ?1",
        params![auth.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    ) {
        Ok(v) => v,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Utilisateur introuvable" })),
            )
                .into_response()
        }
    };

    if enabled != 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "La double authentification est déjà activée" })),
        )
            .into_response();
    }

    let Some(enc) = secret_enc.filter(|s| !s.is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Aucune configuration TOTP en attente. Relancez l'activation." })),
        )
            .into_response();
    };

    let secret = decrypt_secret(&enc, &state.config.jwt_secret);
    if !verify_totp_code(&secret, &req.code) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Code TOTP invalide. Vérifiez l'heure de votre appareil et réessayez." })),
        )
            .into_response();
    }

    let recovery_codes = generate_recovery_codes();
    let codes_json = serde_json::to_string(&recovery_codes).unwrap_or_else(|_| "[]".to_string());
    let codes_enc = encrypt_secret(&codes_json, &state.config.jwt_secret);

    if let Err(e) = conn.execute(
        "UPDATE users SET totp_enabled = 1, totp_recovery_codes_enc = ?1 WHERE id = ?2",
        params![codes_enc, auth.id],
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "totp_enabled",
        "security",
        Some("user"),
        Some(&auth.id.to_string()),
        Some(&auth.username),
        Some("Double authentification (TOTP) activée avec 8 codes de secours"),
    );

    Json(serde_json::json!({
        "ok": true,
        "recovery_codes": recovery_codes,
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct TotpDisableRequest {
    pub password: String,
    pub code: String,
}

pub async fn totp_disable(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<TotpDisableRequest>,
) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let (pw_hash, enabled, secret_enc, codes_enc): (String, i64, Option<String>, Option<String>) =
        match conn.query_row(
            "SELECT password_hash, totp_enabled, totp_secret_enc, totp_recovery_codes_enc FROM users WHERE id = ?1",
            params![auth.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        ) {
            Ok(v) => v,
            Err(_) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({ "error": "Utilisateur introuvable" })),
                )
                    .into_response()
            }
        };

    if enabled == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "La double authentification n'est pas activée" })),
        )
            .into_response();
    }

    let has_local_pw = !pw_hash.is_empty() && pw_hash != "!oidc";
    if has_local_pw && !verify_password(&req.password, &pw_hash) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Mot de passe actuel incorrect" })),
        )
            .into_response();
    }

    let secret = secret_enc
        .as_deref()
        .map(|s| decrypt_secret(s, &state.config.jwt_secret))
        .unwrap_or_default();

    let valid_totp = !secret.is_empty() && verify_totp_code(&secret, &req.code);
    let valid_recovery = if !valid_totp {
        try_consume_recovery_code(
            &conn,
            auth.id,
            codes_enc.as_deref(),
            &req.code,
            &state.config.jwt_secret,
        )
    } else {
        false
    };

    if !valid_totp && !valid_recovery {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Code TOTP ou code de secours invalide" })),
        )
            .into_response();
    }

    if let Err(e) = conn.execute(
        "UPDATE users SET totp_enabled = 0, totp_secret_enc = NULL, totp_recovery_codes_enc = NULL WHERE id = ?1",
        params![auth.id],
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "totp_disabled",
        "security",
        Some("user"),
        Some(&auth.id.to_string()),
        Some(&auth.username),
        Some("Double authentification (TOTP) désactivée"),
    );

    Json(serde_json::json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
pub struct LoginTotpRequest {
    pub challenge_token: String,
    pub code: String,
}

pub async fn login_totp(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LoginTotpRequest>,
) -> impl IntoResponse {
    let Some(claims) = verify_totp_challenge_token(&req.challenge_token, &state.config.jwt_secret)
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Session de vérification expirée. Veuillez vous reconnecter." })),
        )
            .into_response();
    };

    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let sql = format!(
        "SELECT {}, totp_secret_enc, totp_recovery_codes_enc FROM users WHERE id = ?1",
        USER_SELECT_COLS
    );
    let (mut user, secret_enc, codes_enc): (User, Option<String>, Option<String>) =
        match conn.query_row(&sql, params![claims.sub], |r| {
            Ok((row_to_user(r)?, r.get(18)?, r.get(19)?))
        }) {
            Ok(v) => v,
            Err(_) => {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "error": "Utilisateur introuvable" })),
                )
                    .into_response()
            }
        };

    if is_user_blocked(user.blocked_until.as_deref()) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Ce compte est bloqué." })),
        )
            .into_response();
    }

    let secret = secret_enc
        .as_deref()
        .map(|s| decrypt_secret(s, &state.config.jwt_secret))
        .unwrap_or_default();

    let mut used_recovery = false;
    let valid = if !secret.is_empty() && verify_totp_code(&secret, &req.code) {
        true
    } else if try_consume_recovery_code(
        &conn,
        user.id,
        codes_enc.as_deref(),
        &req.code,
        &state.config.jwt_secret,
    ) {
        used_recovery = true;
        true
    } else {
        false
    };

    if !valid {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Code TOTP ou code de secours invalide" })),
        )
            .into_response();
    }

    let now = Utc::now().to_rfc3339();
    let _ = conn.execute(
        "UPDATE users SET last_login_at = ?1 WHERE id = ?2",
        params![now, user.id],
    );
    user.last_login_at = Some(now);

    log_event(
        &state.db,
        Some(user.id),
        &user.username,
        if used_recovery {
            "login_recovery_code"
        } else {
            "login_totp"
        },
        "auth",
        Some("user"),
        Some(&user.id.to_string()),
        Some(&user.username),
        Some(if used_recovery {
            "Connexion réussie via code de secours 2FA"
        } else {
            "Connexion réussie avec double authentification (TOTP)"
        }),
    );

    let token = match create_token(&user, &state.config.jwt_secret) {
        Ok(t) => t,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    let mut headers = HeaderMap::new();
    headers.insert(header::SET_COOKIE, build_session_cookie(&token));

    (
        StatusCode::OK,
        headers,
        Json(serde_json::json!({ "user": user, "token": token })),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// WebAuthn / Passkey Endpoints
// ---------------------------------------------------------------------------

pub async fn list_passkeys(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let mut stmt = match conn.prepare(
        "SELECT id, label, created_at, last_used_at
         FROM webauthn_credentials
         WHERE user_id = ?1
         ORDER BY id DESC",
    ) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let keys: Vec<PasskeyInfo> = stmt
        .query_map(params![auth.id], |r| {
            Ok(PasskeyInfo {
                id: r.get(0)?,
                label: r.get(1)?,
                created_at: r.get(2)?,
                last_used_at: r.get(3)?,
            })
        })
        .map(|it| it.filter_map(|x| x.ok()).collect())
        .unwrap_or_default();

    Json(keys).into_response()
}

pub async fn delete_passkey(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(key_id): Path<i64>,
) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let label: String = match conn.query_row(
        "SELECT label FROM webauthn_credentials WHERE id = ?1 AND user_id = ?2",
        params![key_id, auth.id],
        |r| r.get(0),
    ) {
        Ok(l) => l,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Clé d'authentification introuvable" })),
            )
                .into_response()
        }
    };

    let _ = conn.execute(
        "DELETE FROM webauthn_credentials WHERE id = ?1 AND user_id = ?2",
        params![key_id, auth.id],
    );

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "passkey_deleted",
        "security",
        Some("passkey"),
        Some(&key_id.to_string()),
        Some(&label),
        Some("Clé d'authentification (Passkey) révoquée"),
    );

    Json(serde_json::json!({ "ok": true })).into_response()
}

pub async fn passkey_register_start(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let (rp_id, rp_origin) = match resolve_rp(&headers) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    let webauthn = match build_webauthn(&rp_id, &rp_origin) {
        Ok(w) => w,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let display_name: String = conn
        .query_row(
            "SELECT COALESCE(NULLIF(display_name, ''), username) FROM users WHERE id = ?1",
            params![auth.id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| auth.username.clone());

    let existing_creds: Vec<webauthn_rs::prelude::CredentialID> = conn
        .prepare("SELECT passkey_json FROM webauthn_credentials WHERE user_id = ?1")
        .ok()
        .and_then(|mut s| {
            s.query_map(params![auth.id], |r| r.get::<_, String>(0))
                .ok()
                .map(|it| {
                    it.filter_map(|x| x.ok())
                        .filter_map(|enc| {
                            let plain = decrypt_secret(&enc, &state.config.jwt_secret);
                            serde_json::from_str::<Passkey>(&plain)
                                .ok()
                                .map(|pk| pk.cred_id().clone())
                        })
                        .collect()
                })
        })
        .unwrap_or_default();

    let exclude = if existing_creds.is_empty() {
        None
    } else {
        Some(existing_creds)
    };

    let user_uuid = user_webauthn_uuid(auth.id);
    let (ccr, reg_state) = match webauthn.start_passkey_registration(
        user_uuid,
        &auth.username,
        &display_name,
        exclude,
    ) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("Erreur WebAuthn : {}", e) })),
            )
                .into_response()
        }
    };

    let challenge_id = Uuid::new_v4().to_string();
    if let Ok(mut map) = reg_store().lock() {
        let now = Instant::now();
        map.retain(|_, v| now.duration_since(v.created_at) < CHALLENGE_TTL);
        map.insert(
            challenge_id.clone(),
            PendingReg {
                user_id: auth.id,
                state: reg_state,
                rp_id,
                rp_origin,
                created_at: now,
            },
        );
    }

    Json(serde_json::json!({
        "challenge_id": challenge_id,
        "options": ccr,
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct PasskeyRegisterFinishRequest {
    pub challenge_id: String,
    pub label: Option<String>,
    pub credential: RegisterPublicKeyCredential,
}

pub async fn passkey_register_finish(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<PasskeyRegisterFinishRequest>,
) -> impl IntoResponse {
    let pending = {
        let Ok(mut map) = reg_store().lock() else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Verrou de challenge indisponible" })),
            )
                .into_response();
        };
        map.remove(&req.challenge_id)
    };

    let Some(pending) = pending else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Challenge d'enregistrement expiré ou inconnu" })),
        )
            .into_response();
    };

    if pending.user_id != auth.id || Instant::now().duration_since(pending.created_at) >= CHALLENGE_TTL {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Challenge d'enregistrement expiré" })),
        )
            .into_response();
    }

    let webauthn = match build_webauthn(&pending.rp_id, &pending.rp_origin) {
        Ok(w) => w,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    let passkey = match webauthn.finish_passkey_registration(&req.credential, &pending.state) {
        Ok(pk) => pk,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("Validation Passkey échouée : {}", e) })),
            )
                .into_response()
        }
    };

    let cred_id_b64 = URL_SAFE_NO_PAD.encode(passkey.cred_id().as_ref());
    let passkey_json = match serde_json::to_string(&passkey) {
        Ok(j) => j,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };
    let passkey_enc = encrypt_secret(&passkey_json, &state.config.jwt_secret);

    let label = req
        .label
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Clé d'authentification")
        .chars()
        .take(64)
        .collect::<String>();

    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let now = Utc::now().to_rfc3339();
    if let Err(e) = conn.execute(
        "INSERT INTO webauthn_credentials (user_id, credential_id, label, passkey_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![auth.id, cred_id_b64, label, passkey_enc, now],
    ) {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": format!("Cette clé est déjà enregistrée ({})", e) })),
        )
            .into_response();
    }

    let id = conn.last_insert_rowid();
    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "passkey_added",
        "security",
        Some("passkey"),
        Some(&id.to_string()),
        Some(&label),
        Some("Nouvelle clé d'authentification (Passkey) ajoutée"),
    );

    (
        StatusCode::CREATED,
        Json(PasskeyInfo {
            id,
            label,
            created_at: now,
            last_used_at: None,
        }),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct PasskeyLoginStartRequest {
    pub username: Option<String>,
}

pub async fn passkey_login_start(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<PasskeyLoginStartRequest>,
) -> impl IntoResponse {
    let (rp_id, rp_origin) = match resolve_rp(&headers) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    let webauthn = match build_webauthn(&rp_id, &rp_origin) {
        Ok(w) => w,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let username_opt = req
        .username
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    let (expected_user_id, passkeys): (Option<i64>, Vec<Passkey>) =
        if let Some(username) = username_opt {
            let user_id: i64 = match conn.query_row(
                "SELECT id FROM users WHERE username = ?1 COLLATE NOCASE",
                params![username],
                |r| r.get(0),
            ) {
                Ok(id) => id,
                Err(_) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({ "error": "Aucune clé d'authentification trouvée pour cet utilisateur" })),
                    )
                        .into_response()
                }
            };

            let pks: Vec<Passkey> = conn
                .prepare("SELECT passkey_json FROM webauthn_credentials WHERE user_id = ?1")
                .ok()
                .and_then(|mut s| {
                    s.query_map(params![user_id], |r| r.get::<_, String>(0))
                        .ok()
                        .map(|it| {
                            it.filter_map(|x| x.ok())
                                .filter_map(|enc| {
                                    let plain = decrypt_secret(&enc, &state.config.jwt_secret);
                                    serde_json::from_str::<Passkey>(&plain).ok()
                                })
                                .collect()
                        })
                })
                .unwrap_or_default();

            (Some(user_id), pks)
        } else {
            let pks: Vec<Passkey> = conn
                .prepare("SELECT passkey_json FROM webauthn_credentials")
                .ok()
                .and_then(|mut s| {
                    s.query_map([], |r| r.get::<_, String>(0))
                        .ok()
                        .map(|it| {
                            it.filter_map(|x| x.ok())
                                .filter_map(|enc| {
                                    let plain = decrypt_secret(&enc, &state.config.jwt_secret);
                                    serde_json::from_str::<Passkey>(&plain).ok()
                                })
                                .collect()
                        })
                })
                .unwrap_or_default();

            (None, pks)
        };

    if passkeys.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Aucune clé d'authentification enregistrée sur ce serveur" })),
        )
            .into_response();
    }

    let (rcr, auth_state) = match webauthn.start_passkey_authentication(&passkeys) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("Erreur WebAuthn : {}", e) })),
            )
                .into_response()
        }
    };

    let challenge_id = Uuid::new_v4().to_string();
    if let Ok(mut map) = auth_store().lock() {
        let now = Instant::now();
        map.retain(|_, v| now.duration_since(v.created_at) < CHALLENGE_TTL);
        map.insert(
            challenge_id.clone(),
            PendingAuth {
                expected_user_id,
                state: auth_state,
                rp_id,
                rp_origin,
                created_at: now,
            },
        );
    }

    Json(serde_json::json!({
        "challenge_id": challenge_id,
        "options": rcr,
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct PasskeyLoginFinishRequest {
    pub challenge_id: String,
    pub credential: PublicKeyCredential,
}

pub async fn passkey_login_finish(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PasskeyLoginFinishRequest>,
) -> impl IntoResponse {
    let pending = {
        let Ok(mut map) = auth_store().lock() else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Verrou de challenge indisponible" })),
            )
                .into_response();
        };
        map.remove(&req.challenge_id)
    };

    let Some(pending) = pending else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Challenge d'authentification expiré ou inconnu" })),
        )
            .into_response();
    };

    if Instant::now().duration_since(pending.created_at) >= CHALLENGE_TTL {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Challenge d'authentification expiré" })),
        )
            .into_response();
    }

    let webauthn = match build_webauthn(&pending.rp_id, &pending.rp_origin) {
        Ok(w) => w,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    let auth_result =
        match webauthn.finish_passkey_authentication(&req.credential, &pending.state) {
            Ok(r) => r,
            Err(e) => {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "error": format!("Authentification Passkey refusée : {}", e) })),
                )
                    .into_response()
            }
        };

    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let cred_id_b64 = URL_SAFE_NO_PAD.encode(auth_result.cred_id().as_ref());
    let row: Result<(i64, i64, String, String), _> = conn.query_row(
        "SELECT id, user_id, label, passkey_json FROM webauthn_credentials WHERE credential_id = ?1",
        params![cred_id_b64],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    );
    let Ok((cred_row_id, user_id, cred_label, pk_enc)) = row else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Clé d'authentification introuvable" })),
        )
            .into_response();
    };

    if let Some(exp_uid) = pending.expected_user_id {
        if exp_uid != user_id {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "Cette clé ne correspond pas à l'utilisateur indiqué" })),
            )
                .into_response();
        }
    }

    let plain = decrypt_secret(&pk_enc, &state.config.jwt_secret);
    let Ok(mut passkey) = serde_json::from_str::<Passkey>(&plain) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Données de clé corrompues" })),
        )
            .into_response();
    };

    // Load user & check blocked status
    let sql = format!("SELECT {} FROM users WHERE id = ?1", USER_SELECT_COLS);
    let mut user: User = match conn.query_row(&sql, params![user_id], row_to_user) {
        Ok(u) => u,
        Err(_) => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "Utilisateur introuvable" })),
            )
                .into_response()
        }
    };

    if is_user_blocked(user.blocked_until.as_deref()) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Ce compte est bloqué." })),
        )
            .into_response();
    }

    // Update passkey counter and last_used_at
    let now = Utc::now().to_rfc3339();
    if passkey.update_credential(&auth_result) == Some(true) {
        if let Ok(updated_json) = serde_json::to_string(&passkey) {
            let updated_enc = encrypt_secret(&updated_json, &state.config.jwt_secret);
            let _ = conn.execute(
                "UPDATE webauthn_credentials SET passkey_json = ?1, last_used_at = ?2 WHERE id = ?3",
                params![updated_enc, now, cred_row_id],
            );
        }
    } else {
        let _ = conn.execute(
            "UPDATE webauthn_credentials SET last_used_at = ?1 WHERE id = ?2",
            params![now, cred_row_id],
        );
    }

    let _ = conn.execute(
        "UPDATE users SET last_login_at = ?1 WHERE id = ?2",
        params![now, user.id],
    );
    user.last_login_at = Some(now);

    log_event(
        &state.db,
        Some(user.id),
        &user.username,
        "login_passkey",
        "auth",
        Some("passkey"),
        Some(&cred_row_id.to_string()),
        Some(&cred_label),
        Some(&format!("Connexion réussie via Passkey ({})", cred_label)),
    );

    let token = match create_token(&user, &state.config.jwt_secret) {
        Ok(t) => t,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    let mut headers = HeaderMap::new();
    headers.insert(header::SET_COOKIE, build_session_cookie(&token));

    (
        StatusCode::OK,
        headers,
        Json(serde_json::json!({ "user": user, "token": token })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_pool;

    #[test]
    fn test_compute_profile_stats_and_badges_progression() {
        // Fresh novice user
        let novice = compute_profile_stats_and_badges(0, 0, 0, 0, 0, false, 0, 0, 0, 0);
        assert_eq!(novice.xp, 0);
        assert_eq!(novice.rank_level, 1);
        assert_eq!(novice.rank_title, "Novice Rétro");
        assert_eq!(novice.next_rank_xp, 200);
        assert_eq!(novice.badges.len(), 7);
        assert!(novice.badges.iter().all(|b| !b.unlocked));

        // Mid-tier active collector with 2FA + Passkey + RA
        let active = compute_profile_stats_and_badges(20, 12, 15, 2, 55, true, 1, 1500, 10, 45);
        assert!(active.xp >= 1400);
        assert!(active.rank_level >= 4);
        let shield = active.badges.iter().find(|b| b.id == "shield_2fa").unwrap();
        assert!(shield.unlocked);
        assert_eq!(shield.tier, "gold");
        let hw = active.badges.iter().find(|b| b.id == "hardware_key").unwrap();
        assert!(hw.unlocked);
        assert_eq!(hw.tier, "gold");
        let arch = active.badges.iter().find(|b| b.id == "archivist").unwrap();
        assert!(arch.unlocked);
        assert_eq!(arch.tier, "silver");
        let exp = active.badges.iter().find(|b| b.id == "explorer").unwrap();
        assert!(exp.unlocked);
        assert_eq!(exp.tier, "silver");
        let ra = active.badges.iter().find(|b| b.id == "ra_hunter").unwrap();
        assert!(ra.unlocked);
        assert_eq!(ra.tier, "silver");

        // Legend 16-Bit with Platinum badges
        let legend = compute_profile_stats_and_badges(200, 160, 130, 10, 500, true, 2, 12000, 80, 400);
        assert_eq!(legend.rank_level, 6);
        assert_eq!(legend.rank_title, "Légende 16-Bit");
        assert!(legend.badges.iter().all(|b| b.unlocked));
        let hw_plat = legend.badges.iter().find(|b| b.id == "hardware_key").unwrap();
        assert_eq!(hw_plat.tier, "platinum");
        let vet_plat = legend.badges.iter().find(|b| b.id == "veteran").unwrap();
        assert_eq!(vet_plat.tier, "platinum");
    }

    #[test]
    fn test_detect_image_magic_valid_and_invalid() {
        let png = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00];
        let jpg = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        let gif89 = b"GIF89a\x01\x00\x01\x00";
        let gif87 = b"GIF87a\x01\x00\x01\x00";
        let webp = b"RIFF\x24\x00\x00\x00WEBPVP8 ";

        assert_eq!(detect_image_magic(&png), Some("png"));
        assert_eq!(detect_image_magic(&jpg), Some("jpg"));
        assert_eq!(detect_image_magic(gif89), Some("gif"));
        assert_eq!(detect_image_magic(gif87), Some("gif"));
        assert_eq!(detect_image_magic(webp), Some("webp"));

        // Non-images or truncated files must be rejected
        assert_eq!(detect_image_magic(b""), None);
        assert_eq!(detect_image_magic(b"<svg></svg>"), None);
        assert_eq!(detect_image_magic(b"<html>not an image</html>"), None);
        assert_eq!(detect_image_magic(b"RIFF\x00\x00\x00\x00WAVE"), None);
        assert_eq!(detect_image_magic(&[0x89, 0x50, 0x4E]), None);
    }

    #[test]
    fn test_presets_validation_and_sqlite_profile_persistence() {
        // Preset & accent color validation
        assert!(is_valid_avatar_preset("preset:gameboy"));
        assert!(is_valid_avatar_preset("preset:crown"));
        assert!(!is_valid_avatar_preset("preset:unknown"));
        assert!(!is_valid_avatar_preset("/media/avatars/evil.png"));

        assert!(is_valid_banner_preset("preset:synthwave"));
        assert!(is_valid_banner_preset("preset:nebula_violet"));
        assert!(!is_valid_banner_preset("preset:invalid_theme"));

        assert!(is_valid_accent_color("#7c3aed"));
        assert!(is_valid_accent_color("#06B6D4"));
        assert!(!is_valid_accent_color("7c3aed"));
        assert!(!is_valid_accent_color("#12345"));
        assert!(!is_valid_accent_color("#zzzzzz"));

        // SQLite persistence & round-trip via load_raw_profile
        let tmp_dir = std::env::temp_dir().join(format!("romvault_profile_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db_path = tmp_dir.join("test.db");

        let pool = init_pool(&db_path, "/tmp/roms").expect("init_pool should succeed");
        let conn = pool.get().unwrap();
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO users (username, password_hash, role, created_at, avatar_url, banner_url, bio, favorite_console, accent_color, ra_username)
             VALUES (?1, 'hash', 'admin', ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                "retroplayer",
                now,
                "preset:snes",
                "preset:synthwave",
                "Fan de RPG 16-bit",
                "snes",
                "#7c3aed",
                "RetroPlayerRA"
            ],
        )
        .expect("insert user with profile customization");

        let uid = conn.last_insert_rowid();
        let raw = load_raw_profile(&conn, uid, "test-master-secret-key-1234567890")
            .expect("load_raw_profile should succeed");

        assert_eq!(raw.user.username, "retroplayer");
        assert_eq!(raw.user.avatar_url.as_deref(), Some("preset:snes"));
        assert_eq!(raw.user.accent_color.as_deref(), Some("#7c3aed"));
        assert_eq!(raw.banner_url.as_deref(), Some("preset:synthwave"));
        assert_eq!(raw.bio.as_deref(), Some("Fan de RPG 16-bit"));
        assert_eq!(raw.favorite_console.as_deref(), Some("snes"));
        assert_eq!(raw.ra_username.as_deref(), Some("RetroPlayerRA"));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_generate_dicebear_avatar_candidates() {
        let items = generate_dicebear_avatar_candidates("Link Hero");
        assert_eq!(items.len(), DICEBEAR_STYLES.len() * 2);
        assert!(items.iter().all(|i| i.kind == "avatar" && i.source == "DiceBear"));
        assert!(items[0].url.starts_with("https://api.dicebear.com/9.x/pixel-art/png?seed=Link%20Hero&size=256"));
        assert!(items.iter().any(|i| i.url.contains("/bottts/png?seed=Link%20Hero-retro&size=256")));

        // Empty seed falls back to "RomVault"
        let fallback = generate_dicebear_avatar_candidates("   ");
        assert!(fallback[0].url.contains("seed=RomVault&size=256"));
    }

    #[test]
    fn test_resolve_local_media_path_security() {
        let tmp_dir = std::env::temp_dir().join(format!("romvault_media_sec_{}", Uuid::new_v4()));
        let snes_dir = tmp_dir.join("snes");
        std::fs::create_dir_all(&snes_dir).unwrap();
        let valid_file = snes_dir.join("42_fanart.jpg");
        std::fs::write(&valid_file, b"\xFF\xD8\xFF\xE0test").unwrap();

        // Valid /media/... path with cache-busting query string succeeds
        let resolved = resolve_local_media_path(&tmp_dir, "/media/snes/42_fanart.jpg?v=1700000")
            .expect("valid local media path should resolve");
        assert_eq!(
            std::fs::canonicalize(&resolved).unwrap(),
            std::fs::canonicalize(&valid_file).unwrap()
        );

        // Path traversal & invalid prefixes must be rejected
        assert!(resolve_local_media_path(&tmp_dir, "/media/../etc/passwd").is_err());
        assert!(resolve_local_media_path(&tmp_dir, "/media/snes/../../secret.txt").is_err());
        assert!(resolve_local_media_path(&tmp_dir, "/media/snes\\42_fanart.jpg").is_err());
        assert!(resolve_local_media_path(&tmp_dir, "/etc/passwd").is_err());
        assert!(resolve_local_media_path(&tmp_dir, "https://example.com/a.png").is_err());
        assert!(resolve_local_media_path(&tmp_dir, "/media/snes/does_not_exist.jpg").is_err());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_ssrf_ip_and_url_validation() {
        use std::net::IpAddr;

        // Private / loopback / link-local / ULA / CGNAT / IPv4-mapped private IPs MUST be rejected
        for blocked_ip in [
            "127.0.0.1",
            "169.254.169.254",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.15",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:10.0.0.5",
        ] {
            let ip: IpAddr = blocked_ip.parse().unwrap();
            assert!(!is_public_ip(ip), "expected IP {} to be rejected", blocked_ip);
        }

        // Public IPs MUST be accepted
        for allowed_ip in ["93.184.216.34", "1.1.1.1", "8.8.8.8", "2606:2800:220:1:248:1893:25c8:1946"] {
            let ip: IpAddr = allowed_ip.parse().unwrap();
            assert!(is_public_ip(ip), "expected IP {} to be accepted", allowed_ip);
        }

        // Blocked URLs
        for blocked_url in [
            "file:///etc/passwd",
            "ftp://example.com/img.png",
            "http://user:pass@example.com/img.png",
            "http://127.0.0.1/admin",
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.1/secret.png",
            "http://192.168.1.15/img.png",
            "http://[::1]/img.png",
            "http://[fc00::1]/img.png",
            "http://localhost:8080/img.png",
        ] {
            assert!(
                validate_public_url(blocked_url).is_err(),
                "expected URL {} to be rejected",
                blocked_url
            );
        }

        // Allowed URLs
        for allowed_url in [
            "https://93.184.216.34/cover.png",
            "https://example.com/art.jpg",
            "http://cdn.example.org/box.webp",
        ] {
            assert!(
                validate_public_url(allowed_url).is_ok(),
                "expected URL {} to be accepted",
                allowed_url
            );
        }
    }

    #[test]
    fn test_per_user_ra_api_key_encryption_clear_and_isolation() {
        let tmp_dir =
            std::env::temp_dir().join(format!("romvault_ra_user_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db_path = tmp_dir.join("test.db");

        let pool = init_pool(&db_path, "/tmp/roms").expect("init_pool should succeed");
        let master_secret = "test-master-secret-key-1234567890-abcdef";
        let now = Utc::now().to_rfc3339();

        let (alice_id, bob_id) = {
            let conn = pool.get().unwrap();
            conn.execute(
                "INSERT INTO users (username, password_hash, role, created_at) VALUES ('alice', 'hash', 'user', ?1)",
                params![now],
            )
            .unwrap();
            let a = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO users (username, password_hash, role, created_at) VALUES ('bob', 'hash', 'user', ?1)",
                params![now],
            )
            .unwrap();
            let b = conn.last_insert_rowid();
            (a, b)
        };

        // Initially neither user has a RA key set
        assert_eq!(resolve_user_ra_api_key(&pool, master_secret, alice_id), None);
        assert_eq!(resolve_user_ra_api_key(&pool, master_secret, bob_id), None);
        assert_eq!(resolve_any_ra_api_key(&pool, master_secret), None);

        {
            let conn = pool.get().unwrap();
            let raw_alice = load_raw_profile(&conn, alice_id, master_secret).unwrap();
            assert!(raw_alice.ra_api_key.is_none());
            let raw_bob = load_raw_profile(&conn, bob_id, master_secret).unwrap();
            assert!(raw_bob.ra_api_key.is_none());
        }

        // Store distinct encrypted RA credentials for Alice and Bob
        let alice_plain_key = "RA_ALICE_SECRET_KEY_1111111111";
        let bob_plain_key = "RA_BOB_SECRET_KEY_2222222222";
        {
            let conn = pool.get().unwrap();
            let alice_enc = encrypt_secret(alice_plain_key, master_secret);
            let bob_enc = encrypt_secret(bob_plain_key, master_secret);
            conn.execute(
                "UPDATE users SET ra_username = ?1, ra_api_key_enc = ?2 WHERE id = ?3",
                params!["AliceRA", alice_enc, alice_id],
            )
            .unwrap();
            conn.execute(
                "UPDATE users SET ra_username = ?1, ra_api_key_enc = ?2 WHERE id = ?3",
                params!["BobRA", bob_enc, bob_id],
            )
            .unwrap();

            // Verify raw SQLite values are encrypted (never plaintext)
            let stored_alice: String = conn
                .query_row(
                    "SELECT ra_api_key_enc FROM users WHERE id = ?1",
                    params![alice_id],
                    |r| r.get(0),
                )
                .unwrap();
            let stored_bob: String = conn
                .query_row(
                    "SELECT ra_api_key_enc FROM users WHERE id = ?1",
                    params![bob_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_ne!(stored_alice, alice_plain_key);
            assert!(!stored_alice.contains(alice_plain_key));
            assert_ne!(stored_bob, bob_plain_key);
            assert!(!stored_bob.contains(bob_plain_key));
            assert_ne!(stored_alice, stored_bob);
        }

        // Verify per-user resolution and complete isolation between Alice and Bob
        assert_eq!(
            resolve_user_ra_api_key(&pool, master_secret, alice_id).as_deref(),
            Some(alice_plain_key)
        );
        assert_eq!(
            resolve_user_ra_api_key(&pool, master_secret, bob_id).as_deref(),
            Some(bob_plain_key)
        );
        assert_eq!(
            resolve_any_ra_api_key(&pool, master_secret).as_deref(),
            Some(alice_plain_key)
        );

        {
            let conn = pool.get().unwrap();
            let raw_alice = load_raw_profile(&conn, alice_id, master_secret).unwrap();
            let raw_bob = load_raw_profile(&conn, bob_id, master_secret).unwrap();
            assert_eq!(raw_alice.ra_username.as_deref(), Some("AliceRA"));
            assert_eq!(raw_alice.ra_api_key.as_deref(), Some(alice_plain_key));
            assert_eq!(raw_bob.ra_username.as_deref(), Some("BobRA"));
            assert_eq!(raw_bob.ra_api_key.as_deref(), Some(bob_plain_key));
        }

        // Clearing Alice's key (simulating clear_ra_api_key = true) must NOT affect Bob
        {
            let conn = pool.get().unwrap();
            conn.execute(
                "UPDATE users SET ra_api_key_enc = NULL WHERE id = ?1",
                params![alice_id],
            )
            .unwrap();
        }
        assert_eq!(resolve_user_ra_api_key(&pool, master_secret, alice_id), None);
        assert_eq!(
            resolve_user_ra_api_key(&pool, master_secret, bob_id).as_deref(),
            Some(bob_plain_key)
        );
        // resolve_any_ra_api_key should now fall back to Bob's key
        assert_eq!(
            resolve_any_ra_api_key(&pool, master_secret).as_deref(),
            Some(bob_plain_key)
        );

        {
            let conn = pool.get().unwrap();
            let raw_alice = load_raw_profile(&conn, alice_id, master_secret).unwrap();
            let ra_api_key_set_alice = raw_alice
                .ra_api_key
                .as_deref()
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            assert!(!ra_api_key_set_alice);

            let raw_bob = load_raw_profile(&conn, bob_id, master_secret).unwrap();
            let ra_api_key_set_bob = raw_bob
                .ra_api_key
                .as_deref()
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            assert!(ra_api_key_set_bob);
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
