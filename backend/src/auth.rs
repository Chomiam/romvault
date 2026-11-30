use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::{FromRequestParts, Path, State},
    http::{header, request::Parts, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::models::{AuthStatus, User};
use crate::AppState;

const COOKIE_NAME: &str = "romvault_session";

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: i64,
    pub username: String,
    pub role: String,
    pub exp: usize,
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: i64,
    pub username: String,
    pub role: String,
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
    let exp = (Utc::now() + chrono::Duration::days(30)).timestamp() as usize;
    let claims = Claims {
        sub: user.id,
        username: user.username.clone(),
        role: user.role.clone(),
        exp,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| e.to_string())
}

fn extract_token_from_headers(headers: &HeaderMap) -> Option<String> {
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

fn decode_user(headers: &HeaderMap, state: &AppState) -> Option<AuthUser> {
    let token = extract_token_from_headers(headers)?;
    let data = decode::<Claims>(
        &token,
        &DecodingKey::from_secret(state.config.jwt_secret.as_bytes()),
        &Validation::default(),
    )
    .ok()?;

    // Verify user still exists in DB
    let conn = state.db.get().ok()?;
    let user: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT id, username, role FROM users WHERE id = ?1",
            params![data.claims.sub],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();

    user.map(|(id, username, role)| AuthUser { id, username, role })
}

impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = (StatusCode, Json<serde_json::Value>);

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        decode_user(&parts.headers, state).ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "Authentification requise" })),
            )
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

fn build_session_cookie(token: &str) -> HeaderValue {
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

    let needs_setup = count == 0;
    let user = if !needs_setup {
        decode_user(&headers, &state).and_then(|au| {
            conn.query_row(
                "SELECT id, username, role, created_at FROM users WHERE id = ?1",
                params![au.id],
                |r| {
                    Ok(User {
                        id: r.get(0)?,
                        username: r.get(1)?,
                        role: r.get(2)?,
                        created_at: r.get(3)?,
                    })
                },
            )
            .ok()
        })
    } else {
        None
    };

    Json(AuthStatus {
        needs_setup,
        authenticated: user.is_some(),
        user,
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
        "INSERT INTO users (username, password_hash, role, created_at) VALUES (?1, ?2, 'admin', ?3)",
        params![username, pw_hash, now],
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
        username,
        role: "admin".to_string(),
        created_at: now,
    };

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
}

pub async fn login(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LoginRequest>,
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

    let row: Result<(i64, String, String, String, String), _> = conn.query_row(
        "SELECT id, username, password_hash, role, created_at FROM users WHERE username = ?1 COLLATE NOCASE",
        params![req.username.trim()],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    );

    let (id, username, pw_hash, role, created_at) = match row {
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

    let user = User {
        id,
        username,
        role,
        created_at,
    };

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

pub async fn logout() -> impl IntoResponse {
    let mut headers = HeaderMap::new();
    headers.insert(header::SET_COOKIE, clear_session_cookie());
    (StatusCode::OK, headers, Json(serde_json::json!({ "ok": true })))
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

    let mut stmt = match conn.prepare("SELECT id, username, role, created_at FROM users ORDER BY id ASC") {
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
        .query_map([], |r| {
            Ok(User {
                id: r.get(0)?,
                username: r.get(1)?,
                role: r.get(2)?,
                created_at: r.get(3)?,
            })
        })
        .map(|iter| iter.filter_map(|x| x.ok()).collect())
        .unwrap_or_default();

    Json(users).into_response()
}

#[derive(Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub password: String,
    pub role: Option<String>,
}

pub async fn create_user(
    _admin: AdminUser,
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
        "INSERT INTO users (username, password_hash, role, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![username, pw_hash, role, now],
    ) {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": format!("Impossible de créer l'utilisateur : {}", e) })),
        )
            .into_response();
    }

    let id = conn.last_insert_rowid();
    (
        StatusCode::CREATED,
        Json(User {
            id,
            username,
            role: role.to_string(),
            created_at: now,
        }),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct UpdatePasswordRequest {
    pub password: String,
}

pub async fn update_password(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(target_id): Path<i64>,
    Json(req): Json<UpdatePasswordRequest>,
) -> impl IntoResponse {
    if auth.role != "admin" && auth.id != target_id {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Non autorisé" })),
        )
            .into_response();
    }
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

    Json(serde_json::json!({ "ok": true })).into_response()
}
