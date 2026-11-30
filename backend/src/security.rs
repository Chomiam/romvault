use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::Utc;
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use qrcode::{render::svg, QrCode};
use rand::RngCore;
use rusqlite::params;
use serde::Deserialize;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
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
use crate::models::{AuditLogEntry, PasskeyInfo, User, UserProfile};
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
// Profile Endpoints
// ---------------------------------------------------------------------------

fn load_user_profile(
    conn: &rusqlite::Connection,
    user_id: i64,
    master_secret: &str,
) -> Result<UserProfile, String> {
    let sql = format!(
        "SELECT {}, email_enc, totp_recovery_codes_enc FROM users WHERE id = ?1",
        USER_SELECT_COLS
    );
    let (user, email_enc, codes_enc): (User, Option<String>, Option<String>) = conn
        .query_row(&sql, params![user_id], |r| {
            Ok((row_to_user(r)?, r.get(13)?, r.get(14)?))
        })
        .map_err(|e| e.to_string())?;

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

    let recent_activity: Vec<AuditLogEntry> = conn
        .prepare(
            "SELECT id, user_id, username, action, category, target_type, target_id, target_name, details, created_at
             FROM audit_logs
             WHERE user_id = ?1 OR username = ?2 COLLATE NOCASE
             ORDER BY id DESC
             LIMIT 20",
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

    Ok(UserProfile {
        id: user.id,
        username: user.username,
        display_name: user.display_name,
        email,
        role: user.role,
        can_download: user.can_download,
        can_import: user.can_import,
        can_edit_metadata: user.can_edit_metadata,
        can_delete: user.can_delete,
        totp_enabled: user.totp_enabled,
        recovery_codes_remaining,
        passkeys_count,
        created_at: user.created_at,
        last_login_at: user.last_login_at,
        recent_activity,
    })
}

pub async fn get_profile(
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

    match load_user_profile(&conn, auth.id, &state.config.jwt_secret) {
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

    let email_enc = email_plain
        .as_deref()
        .map(|em| encrypt_secret(em, &state.config.jwt_secret));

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

    if let Err(e) = conn.execute(
        "UPDATE users SET display_name = ?1, email_enc = ?2 WHERE id = ?3",
        params![display_name, email_enc, auth.id],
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
        "profile_updated",
        "security",
        Some("user"),
        Some(&auth.id.to_string()),
        Some(&auth.username),
        Some("Informations personnelles mises à jour (e-mail chiffré AES-256-GCM)"),
    );

    match load_user_profile(&conn, auth.id, &state.config.jwt_secret) {
        Ok(profile) => Json(profile).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct ChangeOwnPasswordRequest {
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

    if !verify_password(&req.current_password, &current_hash) {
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

    if !verify_password(&req.password, &pw_hash) {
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
            Ok((row_to_user(r)?, r.get(13)?, r.get(14)?))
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
