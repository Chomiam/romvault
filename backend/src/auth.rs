use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::{FromRequestParts, Path, Query, State},
    http::{header, request::Parts, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::audit::log_event;
use crate::models::{
    AdminOverview, AuditLogEntry, AuthStatus, DailyActivityPoint, User, UserActivityStat,
};
use crate::AppState;

const COOKIE_NAME: &str = "romvault_session";

pub(crate) const USER_SELECT_COLS: &str = "id, username, display_name, role, can_download, can_import, can_edit_metadata, can_delete, totp_enabled, blocked_until, block_reason, last_login_at, created_at, avatar_url, accent_color, oidc_sub, oidc_provider, password_hash";

pub(crate) fn row_to_user(r: &rusqlite::Row) -> rusqlite::Result<User> {
    let role: String = r.get(3)?;
    let is_admin = role == "admin";
    let oidc_sub: Option<String> = r.get(15).ok().flatten();
    let oidc_provider: Option<String> = r.get(16).ok().flatten();
    let pw_hash: String = r.get(17).unwrap_or_default();
    let oidc_linked = oidc_sub.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false);
    let has_local_password = !pw_hash.is_empty() && pw_hash != "!oidc";
    Ok(User {
        id: r.get(0)?,
        username: r.get(1)?,
        display_name: r.get(2)?,
        avatar_url: r.get(13)?,
        accent_color: r.get(14)?,
        role,
        can_download: is_admin || r.get::<_, i64>(4).unwrap_or(1) != 0,
        can_import: is_admin || r.get::<_, i64>(5).unwrap_or(0) != 0,
        can_edit_metadata: is_admin || r.get::<_, i64>(6).unwrap_or(0) != 0,
        can_delete: is_admin || r.get::<_, i64>(7).unwrap_or(0) != 0,
        totp_enabled: r.get::<_, i64>(8).unwrap_or(0) != 0,
        oidc_linked,
        oidc_provider: if oidc_linked {
            Some(oidc_provider.unwrap_or_else(|| "Authentik".to_string()))
        } else {
            None
        },
        has_local_password,
        blocked_until: r.get(9)?,
        block_reason: r.get(10)?,
        last_login_at: r.get(11)?,
        created_at: r.get(12)?,
    })
}

pub fn is_user_blocked(blocked_until: Option<&str>) -> bool {
    let Some(bu) = blocked_until else {
        return false;
    };
    if bu.eq_ignore_ascii_case("permanent") {
        return true;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(bu) {
        return dt.with_timezone(&Utc) > Utc::now();
    }
    false
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: i64,
    pub username: String,
    pub role: String,
    pub exp: usize,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: i64,
    pub username: String,
    pub role: String,
    pub can_download: bool,
    pub can_import: bool,
    pub can_edit_metadata: bool,
    pub can_delete: bool,
}

impl AuthUser {
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }
}

#[derive(Debug, Clone)]
pub struct AdminUser(pub AuthUser);

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let parsed = match PasswordHash::new(hash) {
        Ok(p) => p,
        Err(_) => return false,
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn create_token(user: &User, secret: &str) -> Result<String, String> {
    let exp = (Utc::now() + Duration::days(30)).timestamp() as usize;
    let claims = Claims {
        sub: user.id,
        username: user.username.clone(),
        role: user.role.clone(),
        exp,
        scope: Some("session".to_string()),
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| e.to_string())
}

pub fn create_totp_challenge_token(user: &User, secret: &str) -> Result<String, String> {
    let exp = (Utc::now() + Duration::minutes(5)).timestamp() as usize;
    let claims = Claims {
        sub: user.id,
        username: user.username.clone(),
        role: user.role.clone(),
        exp,
        scope: Some("totp_challenge".to_string()),
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| e.to_string())
}

pub fn verify_totp_challenge_token(token: &str, secret: &str) -> Option<Claims> {
    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )
    .ok()?;
    if data.claims.scope.as_deref() == Some("totp_challenge") {
        Some(data.claims)
    } else {
        None
    }
}

pub(crate) fn extract_token_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(auth) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(tok) = auth.strip_prefix("Bearer ") {
            return Some(tok.trim().to_string());
        }
    }
    if let Some(cookie_hdr) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        for part in cookie_hdr.split(';') {
            let trimmed = part.trim();
            if let Some(val) = trimmed.strip_prefix(&format!("{}=", COOKIE_NAME)) {
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn decode_user(headers: &HeaderMap, state: &AppState) -> Result<AuthUser, Option<String>> {
    let Some(token) = extract_token_from_headers(headers) else {
        return Err(None);
    };
    let Ok(data) = decode::<Claims>(
        &token,
        &DecodingKey::from_secret(state.config.jwt_secret.as_bytes()),
        &Validation::default(),
    ) else {
        return Err(None);
    };

    // Never allow a short-lived TOTP challenge token to act as a session token
    if matches!(data.claims.scope.as_deref(), Some(s) if s != "session") {
        return Err(None);
    }

    let Ok(conn) = state.db.get() else {
        return Err(None);
    };
    let sql = format!("SELECT {} FROM users WHERE id = ?1", USER_SELECT_COLS);
    let Ok(user) = conn.query_row(&sql, params![data.claims.sub], row_to_user) else {
        return Err(None);
    };

    if is_user_blocked(user.blocked_until.as_deref()) {
        let msg = if user.blocked_until.as_deref() == Some("permanent") {
            "Ce compte a été bloqué par un administrateur.".to_string()
        } else {
            format!(
                "Ce compte est temporairement suspendu{}",
                user.block_reason
                    .as_deref()
                    .map(|r| format!(" ({})", r))
                    .unwrap_or_default()
            )
        };
        return Err(Some(msg));
    }

    Ok(AuthUser {
        id: user.id,
        username: user.username,
        role: user.role,
        can_download: user.can_download,
        can_import: user.can_import,
        can_edit_metadata: user.can_edit_metadata,
        can_delete: user.can_delete,
    })
}

impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = (StatusCode, Json<serde_json::Value>);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        decode_user(&parts.headers, state).map_err(|blocked_msg| {
            if let Some(msg) = blocked_msg {
                (StatusCode::FORBIDDEN, Json(serde_json::json!({ "error": msg })))
            } else {
                (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "error": "Authentification requise" })),
                )
            }
        })
    }
}

impl FromRequestParts<Arc<AppState>> for AdminUser {
    type Rejection = (StatusCode, Json<serde_json::Value>);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if user.role != "admin" {
            return Err((
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "error": "Accès administrateur requis" })),
            ));
        }
        Ok(AdminUser(user))
    }
}

pub(crate) fn build_session_cookie(token: &str) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{}={}; HttpOnly; Path=/; SameSite=Lax; Max-Age={}",
        COOKIE_NAME,
        token,
        30 * 24 * 3600
    ))
    .unwrap()
}

fn clear_session_cookie() -> HeaderValue {
    HeaderValue::from_static("romvault_session=; HttpOnly; Path=/; SameSite=Lax; Max-Age=0")
}

pub async fn auth_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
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

    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap_or(0);

    let oidc = crate::oidc::build_public_oidc_status(&state.db, &state.config.jwt_secret);
    // If OIDC is already enabled via .env on a brand-new instance, let users log in directly with Authentik
    let needs_setup = count == 0 && !oidc.enabled;
    let user = if count > 0 {
        decode_user(&headers, &state).ok().and_then(|au| {
            let sql = format!("SELECT {} FROM users WHERE id = ?1", USER_SELECT_COLS);
            conn.query_row(&sql, params![au.id], row_to_user).ok()
        })
    } else {
        None
    };

    Json(AuthStatus {
        needs_setup,
        authenticated: user.is_some(),
        user,
        oidc,
    })
    .into_response()
}

#[derive(Deserialize)]
pub struct SetupRequest {
    pub username: String,
    pub password: String,
}

pub async fn setup_admin(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetupRequest>,
) -> impl IntoResponse {
    let username = req.username.trim().to_string();
    if username.len() < 3 || req.password.len() < 6 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Nom d'utilisateur (min 3 car.) et mot de passe (min 6 car.) requis"
            })),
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

    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap_or(1);

    if count > 0 {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Un compte administrateur existe déjà" })),
        )
            .into_response();
    }

    let pw_hash = match hash_password(&req.password) {
        Ok(h) => h,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };

    let now = Utc::now().to_rfc3339();
    if let Err(e) = conn.execute(
        "INSERT INTO users (username, password_hash, role, can_download, can_import, can_edit_metadata, can_delete, last_login_at, created_at)
         VALUES (?1, ?2, 'admin', 1, 1, 1, 1, ?3, ?4)",
        params![username, pw_hash, now, now],
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    let id = conn.last_insert_rowid();
    let user = User {
        id,
        username: username.clone(),
        display_name: None,
        avatar_url: None,
        accent_color: None,
        role: "admin".to_string(),
        can_download: true,
        can_import: true,
        can_edit_metadata: true,
        can_delete: true,
        totp_enabled: false,
        oidc_linked: false,
        oidc_provider: None,
        has_local_password: true,
        blocked_until: None,
        block_reason: None,
        last_login_at: Some(now.clone()),
        created_at: now,
    };

    log_event(
        &state.db,
        Some(id),
        &username,
        "setup_admin",
        "admin",
        Some("user"),
        Some(&id.to_string()),
        Some(&username),
        Some("Initialisation du premier compte administrateur"),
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
        StatusCode::CREATED,
        headers,
        Json(serde_json::json!({ "user": user, "token": token })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub force_local: Option<bool>,
}

pub async fn login(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LoginRequest>,
) -> impl IntoResponse {
    if let Ok(settings) = crate::db::get_settings(&state.db, &state.config.jwt_secret) {
        let oidc_ready = settings.oidc_enabled
            && !settings.oidc_issuer_url.trim().is_empty()
            && !settings.oidc_client_id.trim().is_empty();
        if oidc_ready && settings.oidc_disable_local_login && req.force_local != Some(true) {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": format!(
                        "La connexion par mot de passe local est désactivée. Utilisez {}.",
                        settings.oidc_provider_name
                    )
                })),
            )
                .into_response();
        }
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

    let sql = format!(
        "SELECT {}, password_hash FROM users WHERE username = ?1 COLLATE NOCASE",
        USER_SELECT_COLS
    );
    let row: Result<(User, String), _> = conn.query_row(&sql, params![req.username.trim()], |r| {
        Ok((row_to_user(r)?, r.get::<_, String>(18)?))
    });

    let (mut user, pw_hash) = match row {
        Ok(r) => r,
        Err(_) => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "Identifiants invalides" })),
            )
                .into_response()
        }
    };

    if !verify_password(&req.password, &pw_hash) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Identifiants invalides" })),
        )
            .into_response();
    }

    if is_user_blocked(user.blocked_until.as_deref()) {
        let msg = if user.blocked_until.as_deref() == Some("permanent") {
            format!(
                "Ce compte est bloqué{}.",
                user.block_reason
                    .as_deref()
                    .map(|r| format!(" : {}", r))
                    .unwrap_or_default()
            )
        } else {
            format!(
                "Ce compte est temporairement suspendu jusqu'au {}{}.",
                user.blocked_until.as_deref().unwrap_or(""),
                user.block_reason
                    .as_deref()
                    .map(|r| format!(" ({})", r))
                    .unwrap_or_default()
            )
        };
        return (StatusCode::FORBIDDEN, Json(serde_json::json!({ "error": msg }))).into_response();
    }

    // If TOTP 2FA is enabled, return a short-lived challenge token without setting the session cookie yet
    if user.totp_enabled {
        let challenge_token = match create_totp_challenge_token(&user, &state.config.jwt_secret) {
            Ok(t) => t,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response()
            }
        };
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "requires_totp": true,
                "challenge_token": challenge_token,
                "username": user.username
            })),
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
        "login",
        "auth",
        Some("user"),
        Some(&user.id.to_string()),
        Some(&user.username),
        Some("Connexion réussie"),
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

pub async fn logout(
    State(state): State<Arc<AppState>>,
    req_headers: HeaderMap,
) -> impl IntoResponse {
    let oidc_logout_url = crate::oidc::resolve_end_session_logout_url(&state, &req_headers).await;
    let mut headers = HeaderMap::new();
    headers.insert(header::SET_COOKIE, clear_session_cookie());
    (
        StatusCode::OK,
        headers,
        Json(serde_json::json!({
            "ok": true,
            "oidc_logout_url": oidc_logout_url,
        })),
    )
}

pub async fn list_users(
    _admin: AdminUser,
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

    let sql = format!("SELECT {} FROM users ORDER BY id ASC", USER_SELECT_COLS);
    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let users: Vec<User> = stmt
        .query_map([], row_to_user)
        .map(|iter| iter.filter_map(|x| x.ok()).collect())
        .unwrap_or_default();

    Json(users).into_response()
}

#[derive(Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub password: String,
    pub role: Option<String>,
    pub can_download: Option<bool>,
    pub can_import: Option<bool>,
    pub can_edit_metadata: Option<bool>,
    pub can_delete: Option<bool>,
}

pub async fn create_user(
    AdminUser(admin): AdminUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateUserRequest>,
) -> impl IntoResponse {
    let username = req.username.trim().to_string();
    if username.len() < 3 || req.password.len() < 6 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Nom d'utilisateur (min 3 car.) et mot de passe (min 6 car.) requis" })),
        )
            .into_response();
    }

    let role = match req.role.as_deref() {
        Some("admin") => "admin",
        _ => "user",
    };
    let is_adm = role == "admin";
    let can_download = is_adm || req.can_download.unwrap_or(true);
    let can_import = is_adm || req.can_import.unwrap_or(false);
    let can_edit_metadata = is_adm || req.can_edit_metadata.unwrap_or(false);
    let can_delete = is_adm || req.can_delete.unwrap_or(false);

    let pw_hash = match hash_password(&req.password) {
        Ok(h) => h,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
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

    let now = Utc::now().to_rfc3339();
    if let Err(e) = conn.execute(
        "INSERT INTO users (username, password_hash, role, can_download, can_import, can_edit_metadata, can_delete, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            username,
            pw_hash,
            role,
            can_download as i64,
            can_import as i64,
            can_edit_metadata as i64,
            can_delete as i64,
            now
        ],
    ) {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": format!("Impossible de créer l'utilisateur : {}", e) })),
        )
            .into_response();
    }

    let id = conn.last_insert_rowid();
    log_event(
        &state.db,
        Some(admin.id),
        &admin.username,
        "user_created",
        "admin",
        Some("user"),
        Some(&id.to_string()),
        Some(&username),
        Some(&format!(
            "Rôle: {} (DL:{} / Imp:{} / Edit:{} / Del:{})",
            role, can_download, can_import, can_edit_metadata, can_delete
        )),
    );

    (
        StatusCode::CREATED,
        Json(User {
            id,
            username,
            display_name: None,
            avatar_url: None,
            accent_color: None,
            role: role.to_string(),
            can_download,
            can_import,
            can_edit_metadata,
            can_delete,
            totp_enabled: false,
            oidc_linked: false,
            oidc_provider: None,
            has_local_password: true,
            blocked_until: None,
            block_reason: None,
            last_login_at: None,
            created_at: now,
        }),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct UpdatePermissionsRequest {
    pub role: Option<String>,
    pub can_download: bool,
    pub can_import: bool,
    pub can_edit_metadata: bool,
    pub can_delete: bool,
}

pub async fn update_user_permissions(
    AdminUser(admin): AdminUser,
    State(state): State<Arc<AppState>>,
    Path(target_id): Path<i64>,
    Json(req): Json<UpdatePermissionsRequest>,
) -> impl IntoResponse {
    if admin.id == target_id && req.role.as_deref() == Some("user") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Vous ne pouvez pas retirer vos propres droits administrateur" })),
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

    let target_name: String = match conn.query_row(
        "SELECT username FROM users WHERE id = ?1",
        params![target_id],
        |r| r.get(0),
    ) {
        Ok(u) => u,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Utilisateur introuvable" })),
            )
                .into_response()
        }
    };

    let new_role = match req.role.as_deref() {
        Some("admin") => Some("admin"),
        Some("user") => Some("user"),
        _ => None,
    };
    let is_adm = new_role == Some("admin");
    let dl = is_adm || req.can_download;
    let imp = is_adm || req.can_import;
    let edit = is_adm || req.can_edit_metadata;
    let del = is_adm || req.can_delete;

    let _ = conn.execute(
        "UPDATE users SET
            role = COALESCE(?1, role),
            can_download = ?2,
            can_import = ?3,
            can_edit_metadata = ?4,
            can_delete = ?5
         WHERE id = ?6",
        params![new_role, dl as i64, imp as i64, edit as i64, del as i64, target_id],
    );

    log_event(
        &state.db,
        Some(admin.id),
        &admin.username,
        "user_perms_updated",
        "admin",
        Some("user"),
        Some(&target_id.to_string()),
        Some(&target_name),
        Some(&format!(
            "Permissions MAJ → Télécharger: {}, Importer: {}, Éditer: {}, Supprimer: {}",
            if dl { "OUI" } else { "NON" },
            if imp { "OUI" } else { "NON" },
            if edit { "OUI" } else { "NON" },
            if del { "OUI" } else { "NON" },
        )),
    );

    let sql = format!("SELECT {} FROM users WHERE id = ?1", USER_SELECT_COLS);
    match conn.query_row(&sql, params![target_id], row_to_user) {
        Ok(u) => Json(u).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
pub struct BlockUserRequest {
    pub unblock: Option<bool>,
    pub permanent: Option<bool>,
    pub duration_minutes: Option<i64>,
    pub reason: Option<String>,
}

pub async fn block_user(
    AdminUser(admin): AdminUser,
    State(state): State<Arc<AppState>>,
    Path(target_id): Path<i64>,
    Json(req): Json<BlockUserRequest>,
) -> impl IntoResponse {
    if admin.id == target_id {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Vous ne pouvez pas bloquer votre propre compte" })),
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

    let target_name: String = match conn.query_row(
        "SELECT username FROM users WHERE id = ?1",
        params![target_id],
        |r| r.get(0),
    ) {
        Ok(u) => u,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "Utilisateur introuvable" })),
            )
                .into_response()
        }
    };

    if req.unblock == Some(true) {
        let _ = conn.execute(
            "UPDATE users SET blocked_until = NULL, block_reason = NULL WHERE id = ?1",
            params![target_id],
        );
        log_event(
            &state.db,
            Some(admin.id),
            &admin.username,
            "user_unblocked",
            "admin",
            Some("user"),
            Some(&target_id.to_string()),
            Some(&target_name),
            Some("Compte débloqué"),
        );
    } else {
        let blocked_until = if req.permanent == Some(true) {
            "permanent".to_string()
        } else {
            let mins = req.duration_minutes.unwrap_or(60).max(1);
            (Utc::now() + Duration::minutes(mins)).to_rfc3339()
        };
        let reason = req
            .reason
            .as_deref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let _ = conn.execute(
            "UPDATE users SET blocked_until = ?1, block_reason = ?2 WHERE id = ?3",
            params![blocked_until, reason, target_id],
        );

        let desc = if blocked_until == "permanent" {
            format!(
                "Blocage permanent{}",
                reason.as_deref().map(|r| format!(" ({})", r)).unwrap_or_default()
            )
        } else {
            format!(
                "Suspendu {} min{}",
                req.duration_minutes.unwrap_or(60),
                reason.as_deref().map(|r| format!(" ({})", r)).unwrap_or_default()
            )
        };
        log_event(
            &state.db,
            Some(admin.id),
            &admin.username,
            "user_blocked",
            "admin",
            Some("user"),
            Some(&target_id.to_string()),
            Some(&target_name),
            Some(&desc),
        );
    }

    let sql = format!("SELECT {} FROM users WHERE id = ?1", USER_SELECT_COLS);
    match conn.query_row(&sql, params![target_id], row_to_user) {
        Ok(u) => Json(u).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
pub struct UpdatePasswordRequest {
    pub password: String,
}

pub async fn update_password(
    AdminUser(auth): AdminUser,
    State(state): State<Arc<AppState>>,
    Path(target_id): Path<i64>,
    Json(req): Json<UpdatePasswordRequest>,
) -> impl IntoResponse {
    if req.password.len() < 6 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Le mot de passe doit contenir au moins 6 caractères" })),
        )
            .into_response();
    }

    let pw_hash = match hash_password(&req.password) {
        Ok(h) => h,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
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

    let target_name: String = conn
        .query_row(
            "SELECT username FROM users WHERE id = ?1",
            params![target_id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| format!("#{}", target_id));

    let updated = conn
        .execute(
            "UPDATE users SET password_hash = ?1 WHERE id = ?2",
            params![pw_hash, target_id],
        )
        .unwrap_or(0);

    if updated == 0 {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Utilisateur introuvable" })),
        )
            .into_response();
    }

    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "password_changed",
        "admin",
        Some("user"),
        Some(&target_id.to_string()),
        Some(&target_name),
        Some("Mot de passe modifié"),
    );

    Json(serde_json::json!({ "ok": true })).into_response()
}

pub async fn delete_user(
    AdminUser(admin): AdminUser,
    State(state): State<Arc<AppState>>,
    Path(target_id): Path<i64>,
) -> impl IntoResponse {
    if admin.id == target_id {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Vous ne pouvez pas supprimer votre propre compte" })),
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

    let target_name: String = conn
        .query_row(
            "SELECT username FROM users WHERE id = ?1",
            params![target_id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| format!("#{}", target_id));

    let deleted = conn
        .execute("DELETE FROM users WHERE id = ?1", params![target_id])
        .unwrap_or(0);

    if deleted == 0 {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Utilisateur introuvable" })),
        )
            .into_response();
    }

    log_event(
        &state.db,
        Some(admin.id),
        &admin.username,
        "user_deleted",
        "admin",
        Some("user"),
        Some(&target_id.to_string()),
        Some(&target_name),
        Some("Compte supprimé"),
    );

    Json(serde_json::json!({ "ok": true })).into_response()
}

pub async fn admin_overview(
    _admin: AdminUser,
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

    let sql = format!("SELECT {} FROM users", USER_SELECT_COLS);
    let users: Vec<User> = conn
        .prepare(&sql)
        .ok()
        .and_then(|mut s| {
            s.query_map([], row_to_user)
                .ok()
                .map(|it| it.filter_map(|x| x.ok()).collect())
        })
        .unwrap_or_default();

    let total_users = users.len() as i64;
    let blocked_users = users
        .iter()
        .filter(|u| is_user_blocked(u.blocked_until.as_deref()))
        .count() as i64;
    let active_users = total_users - blocked_users;
    let admin_users = users.iter().filter(|u| u.role == "admin").count() as i64;

    let since_24h = (Utc::now() - Duration::hours(24)).to_rfc3339();
    let (total_events, events_24h, total_downloads, total_imports, total_edits, total_deletes): (
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = conn
        .query_row(
            "SELECT
                COUNT(*),
                COALESCE(SUM(CASE WHEN created_at >= ?1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN action IN ('download_rom', 'download_extra') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN action = 'import_rom' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN action IN ('edit_metadata', 'edit_media', 'scrape_game') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN action IN ('delete_rom', 'delete_extra') THEN 1 ELSE 0 END), 0)
             FROM audit_logs",
            params![since_24h],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .unwrap_or((0, 0, 0, 0, 0, 0));

    // Build 7-day daily activity chart
    let mut daily_activity: Vec<DailyActivityPoint> = Vec::new();
    for days_ago in (0..7).rev() {
        let day = (Utc::now() - Duration::days(days_ago))
            .format("%Y-%m-%d")
            .to_string();
        let prefix = format!("{}%", day);
        let (dl, imp, ed, tot): (i64, i64, i64, i64) = conn
            .query_row(
                "SELECT
                    COALESCE(SUM(CASE WHEN action IN ('download_rom', 'download_extra') THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN action = 'import_rom' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN action IN ('edit_metadata', 'edit_media', 'scrape_game') THEN 1 ELSE 0 END), 0),
                    COUNT(*)
                 FROM audit_logs WHERE created_at LIKE ?1",
                params![prefix],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap_or((0, 0, 0, 0));
        daily_activity.push(DailyActivityPoint {
            date: day,
            downloads: dl,
            imports: imp,
            edits: ed,
            total: tot,
        });
    }

    // Top active users
    let top_users: Vec<UserActivityStat> = conn
        .prepare(
            "SELECT
                a.username,
                COALESCE(u.role, 'user'),
                COUNT(*) AS cnt,
                COALESCE(SUM(CASE WHEN a.action IN ('download_rom', 'download_extra') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN a.action = 'import_rom' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN a.action IN ('edit_metadata', 'edit_media', 'scrape_game') THEN 1 ELSE 0 END), 0)
             FROM audit_logs a
             LEFT JOIN users u ON u.username = a.username COLLATE NOCASE
             GROUP BY a.username
             ORDER BY cnt DESC
             LIMIT 8",
        )
        .ok()
        .and_then(|mut s| {
            s.query_map([], |r| {
                Ok(UserActivityStat {
                    username: r.get(0)?,
                    role: r.get(1)?,
                    actions_count: r.get(2)?,
                    downloads_count: r.get(3)?,
                    imports_count: r.get(4)?,
                    edits_count: r.get(5)?,
                })
            })
            .ok()
            .map(|it| it.filter_map(|x| x.ok()).collect())
        })
        .unwrap_or_default();

    Json(AdminOverview {
        total_users,
        active_users,
        blocked_users,
        admin_users,
        total_events,
        events_24h,
        total_downloads,
        total_imports,
        total_edits,
        total_deletes,
        daily_activity,
        top_users,
    })
    .into_response()
}

#[derive(Deserialize)]
pub struct AuditQuery {
    pub username: Option<String>,
    pub category: Option<String>,
    pub search: Option<String>,
    pub limit: Option<i64>,
}

pub async fn list_audit_logs(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuditQuery>,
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

    let mut sql = "SELECT id, user_id, username, action, category, target_type, target_id, target_name, details, created_at FROM audit_logs WHERE 1=1".to_string();
    let mut binds: Vec<String> = Vec::new();

    if let Some(ref u) = q.username {
        if !u.trim().is_empty() && u != "all" {
            binds.push(u.trim().to_string());
            sql.push_str(&format!(" AND username = ?{} COLLATE NOCASE", binds.len()));
        }
    }
    if let Some(ref cat) = q.category {
        if !cat.trim().is_empty() && cat != "all" {
            binds.push(cat.trim().to_string());
            sql.push_str(&format!(" AND category = ?{}", binds.len()));
        }
    }
    if let Some(ref s) = q.search {
        let t = s.trim();
        if !t.is_empty() {
            binds.push(format!("%{}%", t));
            let idx = binds.len();
            sql.push_str(&format!(
                " AND (username LIKE ?{0} OR target_name LIKE ?{0} OR details LIKE ?{0} OR action LIKE ?{0})",
                idx
            ));
        }
    }

    let lim = q.limit.unwrap_or(150).clamp(1, 500);
    sql.push_str(&format!(" ORDER BY id DESC LIMIT {}", lim));

    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };

    let refs: Vec<&dyn rusqlite::ToSql> = binds.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
    let entries: Vec<AuditLogEntry> = stmt
        .query_map(refs.as_slice(), |r| {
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
        .map(|it| it.filter_map(|x| x.ok()).collect())
        .unwrap_or_default();

    Json(entries).into_response()
}
