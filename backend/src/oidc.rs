use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Redirect, Response},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::Utc;
use jsonwebtoken::{decode, decode_header, jwk::JwkSet, Algorithm, DecodingKey, Validation};
use rand::RngCore;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration as StdDuration, Instant},
};
use tracing::{info, warn};
use url::Url;

use crate::audit::log_event;
use crate::auth::{
    build_session_cookie, create_token, extract_token_from_headers, is_user_blocked, row_to_user,
    AdminUser, AuthUser, Claims, USER_SELECT_COLS,
};
use crate::crypto::encrypt_secret;
use crate::db::{get_settings, save_oidc_creds, DbPool};
use crate::models::{AppSettings, OidcPublicStatus, OidcTestResult, User};
use crate::security::{compute_email_hash, is_public_ip};
use crate::AppState;

const OIDC_FLOW_TTL: StdDuration = StdDuration::from_secs(600);
const DISCOVERY_CACHE_TTL: StdDuration = StdDuration::from_secs(600);
const MAX_PENDING_FLOWS: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OidcFlowMode {
    Login,
    LinkAccount { user_id: i64 },
}

#[derive(Debug, Clone)]
struct PendingOidcFlow {
    nonce: String,
    code_verifier: String,
    redirect_uri: String,
    mode: OidcFlowMode,
    created_at: Instant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcDiscoveryDoc {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default)]
    pub userinfo_endpoint: Option<String>,
    pub jwks_uri: String,
    #[serde(default)]
    pub end_session_endpoint: Option<String>,
}

#[derive(Debug, Clone)]
struct CachedDiscovery {
    doc: OidcDiscoveryDoc,
    jwks: JwkSet,
    fetched_at: Instant,
}

static PENDING_OIDC_FLOWS: OnceLock<Mutex<HashMap<String, PendingOidcFlow>>> = OnceLock::new();
static DISCOVERY_CACHE: OnceLock<Mutex<HashMap<String, CachedDiscovery>>> = OnceLock::new();

fn flows_store() -> &'static Mutex<HashMap<String, PendingOidcFlow>> {
    PENDING_OIDC_FLOWS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn discovery_cache() -> &'static Mutex<HashMap<String, CachedDiscovery>> {
    DISCOVERY_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn invalidate_discovery_cache() {
    if let Ok(mut guard) = discovery_cache().lock() {
        guard.clear();
    }
}

pub fn build_public_oidc_status(pool: &DbPool, master_secret: &str) -> OidcPublicStatus {
    match get_settings(pool, master_secret) {
        Ok(s) => {
            let ready = s.oidc_enabled
                && !s.oidc_issuer_url.trim().is_empty()
                && !s.oidc_client_id.trim().is_empty();
            let provider_name = if s.oidc_provider_name.trim().is_empty() {
                "Authentik".to_string()
            } else {
                s.oidc_provider_name.trim().to_string()
            };
            OidcPublicStatus {
                enabled: ready,
                provider_name,
                auto_redirect: ready && s.oidc_auto_redirect,
                disable_local_login: ready && s.oidc_disable_local_login,
            }
        }
        Err(_) => OidcPublicStatus {
            enabled: false,
            provider_name: "Authentik".to_string(),
            auto_redirect: false,
            disable_local_login: false,
        },
    }
}

// ---------------------------------------------------------------------------
// Cryptographic Helpers: State, Nonce & PKCE S256 (RFC 7636)
// ---------------------------------------------------------------------------

pub fn generate_random_url_token(byte_len: usize) -> String {
    let mut buf = vec![0u8; byte_len];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(&buf)
}

pub fn compute_pkce_s256_challenge(verifier: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(hasher.finalize())
}

// ---------------------------------------------------------------------------
// Issuer Normalization, Endpoint Validation & Discovery (.well-known)
// ---------------------------------------------------------------------------

pub fn build_discovery_url(raw_issuer: &str) -> Result<String, String> {
    let trimmed = raw_issuer.trim();
    if trimmed.is_empty() {
        return Err("L'URL de l'Issuer OIDC (Authentik) est vide".to_string());
    }
    let parsed = Url::parse(trimmed)
        .map_err(|e| format!("URL Issuer OIDC invalide ({}) : {}", trimmed, e))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("L'Issuer OIDC doit utiliser http:// ou https://".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("L'URL de l'Issuer OIDC ne doit pas contenir d'identifiants intégrés".to_string());
    }
    if parsed.host_str().unwrap_or("").is_empty() {
        return Err("Hôte manquant dans l'URL de l'Issuer OIDC".to_string());
    }

    let clean = trimmed.trim_end_matches('/');
    if clean.ends_with("/.well-known/openid-configuration") {
        Ok(clean.to_string())
    } else {
        Ok(format!("{}/.well-known/openid-configuration", clean))
    }
}

pub fn normalize_issuer(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_wk = trimmed
        .strip_suffix("/.well-known/openid-configuration")
        .unwrap_or(trimmed);
    without_wk.trim_end_matches('/').to_string()
}

fn validate_oidc_endpoint_url(raw_url: &str, allow_private_ips: bool) -> Result<Url, String> {
    let parsed = Url::parse(raw_url.trim())
        .map_err(|e| format!("URL d'endpoint OIDC invalide ({}) : {}", raw_url, e))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Protocole non supporté sur l'endpoint OIDC (http/https requis)".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Identifiants intégrés interdits dans l'URL OIDC".to_string());
    }
    let Some(host) = parsed.host() else {
        return Err("Hôte manquant dans l'URL OIDC".to_string());
    };

    if !allow_private_ips {
        match host {
            url::Host::Ipv4(v4) => {
                if !is_public_ip(std::net::IpAddr::V4(v4)) {
                    return Err(
                        "Adresse IP privée refusée pour l'endpoint OIDC (activez 'Autoriser réseau local / privé' pour un Authentik auto-hébergé en LAN)".to_string(),
                    );
                }
            }
            url::Host::Ipv6(v6) => {
                if !is_public_ip(std::net::IpAddr::V6(v6)) {
                    return Err("Adresse IPv6 privée refusée pour l'endpoint OIDC".to_string());
                }
            }
            url::Host::Domain(domain) => {
                let lower = domain.trim_end_matches('.').to_ascii_lowercase();
                if lower == "localhost"
                    || lower.ends_with(".localhost")
                    || lower.ends_with(".local")
                    || lower.ends_with(".internal")
                {
                    return Err("Domaine local refusé lorsque 'Autoriser réseau local / privé' est désactivé".to_string());
                }
            }
        }
    } else {
        // Even on LAN mode, always block cloud metadata link-local 169.254.169.254
        if let url::Host::Ipv4(v4) = host {
            if v4.is_link_local() || v4.is_unspecified() {
                return Err("Adresse link-local / non spécifiée interdite".to_string());
            }
        }
    }

    Ok(parsed)
}

async fn resolve_and_validate_endpoint(
    raw_url: &str,
    allow_private_ips: bool,
) -> Result<Url, String> {
    let parsed = validate_oidc_endpoint_url(raw_url, allow_private_ips)?;
    let port = parsed.port_or_known_default().unwrap_or(443);
    let host_str = parsed
        .host_str()
        .ok_or_else(|| "Hôte manquant dans l'URL OIDC".to_string())?;

    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host_str, port))
        .await
        .map_err(|e| format!("Résolution DNS impossible pour '{}' : {}", host_str, e))?
        .collect();

    if addrs.is_empty() {
        return Err(format!("Aucune adresse IP trouvée pour '{}'", host_str));
    }

    for addr in &addrs {
        match addr.ip() {
            std::net::IpAddr::V4(v4) if v4.is_link_local() || v4.is_unspecified() => {
                return Err("L'hôte OIDC résout vers une adresse link-local interdite".to_string());
            }
            ip if !allow_private_ips && !is_public_ip(ip) => {
                return Err(format!(
                    "L'hôte '{}' résout vers une adresse privée ({}). Activez l'option LAN/privé si Authentik est auto-hébergé localement.",
                    host_str, ip
                ));
            }
            _ => {}
        }
    }

    Ok(parsed)
}

async fn fetch_discovery_and_jwks(
    http: &reqwest::Client,
    raw_issuer: &str,
    allow_private_ips: bool,
    force_refresh: bool,
) -> Result<(OidcDiscoveryDoc, JwkSet), String> {
    let cache_key = format!("{}|{}", normalize_issuer(raw_issuer), allow_private_ips);
    if !force_refresh {
        if let Ok(guard) = discovery_cache().lock() {
            if let Some(cached) = guard.get(&cache_key) {
                if Instant::now().duration_since(cached.fetched_at) < DISCOVERY_CACHE_TTL {
                    return Ok((cached.doc.clone(), cached.jwks.clone()));
                }
            }
        }
    }

    let discovery_url_str = build_discovery_url(raw_issuer)?;
    let discovery_url =
        resolve_and_validate_endpoint(&discovery_url_str, allow_private_ips).await?;

    let resp = http
        .get(discovery_url)
        .timeout(StdDuration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("Impossible de joindre Authentik (.well-known) : {}", e))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Le document OIDC (.well-known) a répondu HTTP {} — vérifiez le slug d'application Authentik (ex: https://auth.exemple.fr/application/o/romvault/)",
            resp.status().as_u16()
        ));
    }

    let doc: OidcDiscoveryDoc = resp
        .json()
        .await
        .map_err(|e| format!("Réponse .well-known JSON invalide : {}", e))?;

    // Validate discovered server-to-server endpoints
    let _ = validate_oidc_endpoint_url(&doc.authorization_endpoint, true)?;
    let _ = resolve_and_validate_endpoint(&doc.token_endpoint, allow_private_ips).await?;
    let jwks_url = resolve_and_validate_endpoint(&doc.jwks_uri, allow_private_ips).await?;
    if let Some(ref ui) = doc.userinfo_endpoint {
        let _ = resolve_and_validate_endpoint(ui, allow_private_ips).await?;
    }

    let jwks_resp = http
        .get(jwks_url)
        .timeout(StdDuration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("Impossible de récupérer les clés JWKS Authentik : {}", e))?;

    if !jwks_resp.status().is_success() {
        return Err(format!(
            "L'endpoint JWKS Authentik a répondu HTTP {}",
            jwks_resp.status().as_u16()
        ));
    }

    let jwks: JwkSet = jwks_resp
        .json()
        .await
        .map_err(|e| format!("Clés JWKS Authentik invalides : {}", e))?;

    if let Ok(mut guard) = discovery_cache().lock() {
        guard.insert(
            cache_key,
            CachedDiscovery {
                doc: doc.clone(),
                jwks: jwks.clone(),
                fetched_at: Instant::now(),
            },
        );
    }

    Ok((doc, jwks))
}

// ---------------------------------------------------------------------------
// Origin & Callback URL Resolution (behind Reverse Proxy / Traefik / Caddy / Nginx)
// ---------------------------------------------------------------------------

pub fn resolve_external_origin(headers: &HeaderMap) -> Result<String, String> {
    if let Some(origin_hdr) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if let Ok(url) = Url::parse(origin_hdr.trim()) {
            if let Some(host) = url.host_str() {
                if !host.is_empty() {
                    let mut base = format!("{}://{}", url.scheme(), host);
                    if let Some(port) = url.port() {
                        base.push_str(&format!(":{}", port));
                    }
                    return Ok(base);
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
        .ok_or_else(|| "En-tête Host manquant pour construire le Redirect URI OIDC".to_string())?;

    Ok(format!("{}://{}", proto, host_hdr))
}

pub fn resolve_redirect_uri(settings: &AppSettings, headers: &HeaderMap) -> Result<String, String> {
    let configured = settings.oidc_redirect_uri.trim();
    if !configured.is_empty() {
        let parsed = Url::parse(configured)
            .map_err(|e| format!("Redirect URI OIDC configuré invalide : {}", e))?;
        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err("Le Redirect URI OIDC doit commencer par http:// ou https://".to_string());
        }
        return Ok(configured.to_string());
    }
    let origin = resolve_external_origin(headers)?;
    Ok(format!("{}/api/auth/oidc/callback", origin.trim_end_matches('/')))
}

// ---------------------------------------------------------------------------
// ID Token Verification & Claims / Group Mapping
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum AudienceClaim {
    Single(String),
    Multiple(Vec<String>),
}

impl AudienceClaim {
    fn contains(&self, expected: &str) -> bool {
        match self {
            AudienceClaim::Single(s) => s == expected,
            AudienceClaim::Multiple(list) => list.iter().any(|s| s == expected),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct IdTokenClaims {
    iss: String,
    sub: String,
    aud: AudienceClaim,
    #[allow(dead_code)]
    exp: usize,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    preferred_username: Option<String>,
    #[serde(default)]
    nickname: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_verified: Option<bool>,
    #[serde(default)]
    picture: Option<String>,
    #[serde(default)]
    groups: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct UserInfoClaims {
    #[serde(default)]
    sub: Option<String>,
    #[serde(default)]
    preferred_username: Option<String>,
    #[serde(default)]
    nickname: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_verified: Option<bool>,
    #[serde(default)]
    picture: Option<String>,
    #[serde(default)]
    groups: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct VerifiedOidcIdentity {
    pub issuer: String,
    pub sub: String,
    pub preferred_username: Option<String>,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub email_verified: bool,
    pub picture: Option<String>,
    pub groups: Vec<String>,
}

fn verify_id_token(
    id_token: &str,
    jwks: &JwkSet,
    client_id: &str,
    client_secret: &str,
    expected_issuer: &str,
    expected_nonce: &str,
) -> Result<IdTokenClaims, String> {
    let header = decode_header(id_token)
        .map_err(|e| format!("En-tête JWT id_token invalide : {}", e))?;

    let alg = header.alg;
    let mut validation = Validation::new(alg);
    validation.validate_aud = false; // Validated explicitly below (supports string or array + azp)
    validation.leeway = 60;

    let token_data = match alg {
        Algorithm::RS256
        | Algorithm::RS384
        | Algorithm::RS512
        | Algorithm::PS256
        | Algorithm::PS384
        | Algorithm::PS512
        | Algorithm::ES256
        | Algorithm::ES384
        | Algorithm::EdDSA => {
            let jwk = if let Some(ref kid) = header.kid {
                jwks.find(kid).or_else(|| {
                    if jwks.keys.len() == 1 {
                        jwks.keys.first()
                    } else {
                        None
                    }
                })
            } else {
                jwks.keys.first()
            }
            .ok_or_else(|| {
                "Aucune clé publique JWKS correspondante trouvée pour vérifier la signature Authentik"
                    .to_string()
            })?;

            let decoding_key = DecodingKey::from_jwk(jwk)
                .map_err(|e| format!("Clé publique JWK Authentik non supportée : {}", e))?;
            decode::<IdTokenClaims>(id_token, &decoding_key, &validation)
                .map_err(|e| format!("Signature ou expiration de l'id_token invalide : {}", e))?
        }
        Algorithm::HS256 | Algorithm::HS384 | Algorithm::HS512 => {
            if client_secret.trim().is_empty() {
                return Err(
                    "L'id_token utilise HMAC (HS256) mais aucun Client Secret n'est configuré"
                        .to_string(),
                );
            }
            let decoding_key = DecodingKey::from_secret(client_secret.as_bytes());
            decode::<IdTokenClaims>(id_token, &decoding_key, &validation)
                .map_err(|e| format!("Signature HMAC de l'id_token invalide : {}", e))?
        }
    };

    let claims = token_data.claims;

    if normalize_issuer(&claims.iss) != normalize_issuer(expected_issuer) {
        return Err(format!(
            "Issuer de l'id_token inattendu ('{}' reçu, '{}' attendu)",
            claims.iss, expected_issuer
        ));
    }

    if !claims.aud.contains(client_id) {
        return Err("Audience (aud) de l'id_token ne correspond pas au Client ID RomVault".to_string());
    }

    match claims.nonce.as_deref() {
        Some(n) if n == expected_nonce => {}
        Some(_) => return Err("Nonce OIDC invalide (protection anti-rejeu)".to_string()),
        None => return Err("Nonce OIDC manquant dans l'id_token".to_string()),
    }

    if claims.sub.trim().is_empty() {
        return Err("Identifiant 'sub' vide dans l'id_token".to_string());
    }

    Ok(claims)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedPermissions {
    pub role: String,
    pub can_download: bool,
    pub can_import: bool,
    pub can_edit_metadata: bool,
    pub can_delete: bool,
}

fn parse_group_list(csv: &str) -> HashSet<String> {
    csv.split([',', ';', '\n'])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn evaluate_group_permissions(settings: &AppSettings, user_groups: &[String]) -> MappedPermissions {
    let normalized_user_groups: HashSet<String> = user_groups
        .iter()
        .map(|g| g.trim().to_lowercase())
        .filter(|g| !g.is_empty())
        .collect();

    let admin_set = parse_group_list(&settings.oidc_admin_groups);
    let import_set = parse_group_list(&settings.oidc_import_groups);
    let edit_set = parse_group_list(&settings.oidc_edit_groups);
    let delete_set = parse_group_list(&settings.oidc_delete_groups);

    let intersects = |target: &HashSet<String>| -> bool {
        !target.is_empty() && normalized_user_groups.iter().any(|g| target.contains(g))
    };

    if intersects(&admin_set) {
        return MappedPermissions {
            role: "admin".to_string(),
            can_download: true,
            can_import: true,
            can_edit_metadata: true,
            can_delete: true,
        };
    }

    MappedPermissions {
        role: "user".to_string(),
        can_download: settings.oidc_default_can_download
            || intersects(&import_set)
            || intersects(&edit_set)
            || intersects(&delete_set),
        can_import: settings.oidc_default_can_import || intersects(&import_set),
        can_edit_metadata: settings.oidc_default_can_edit || intersects(&edit_set),
        can_delete: settings.oidc_default_can_delete || intersects(&delete_set),
    }
}

pub fn sanitize_oidc_username(
    preferred: Option<&str>,
    email: Option<&str>,
    display_name: Option<&str>,
    sub: &str,
) -> String {
    let raw_candidate = preferred
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            email
                .and_then(|e| e.split('@').next())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .or_else(|| display_name.map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or(sub);

    let mut cleaned = String::with_capacity(32);
    let mut prev_sep = false;
    for ch in raw_candidate.chars() {
        if ch.is_ascii_alphanumeric() {
            cleaned.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if matches!(ch, '_' | '-' | '.') && !cleaned.is_empty() && !prev_sep {
            cleaned.push(ch);
            prev_sep = true;
        }
        if cleaned.len() >= 28 {
            break;
        }
    }
    while cleaned.ends_with(['_', '-', '.']) {
        cleaned.pop();
    }

    if cleaned.len() < 3 {
        let short_hash = &hex::encode(Sha256::digest(sub.as_bytes()))[..6];
        cleaned = format!("user_{}", short_hash);
    }
    cleaned
}

fn find_unique_username(conn: &rusqlite::Connection, base: &str) -> String {
    let exists = |candidate: &str| -> bool {
        conn.query_row(
            "SELECT 1 FROM users WHERE username = ?1 COLLATE NOCASE",
            params![candidate],
            |_| Ok(()),
        )
        .is_ok()
    };

    if !exists(base) {
        return base.to_string();
    }
    for suffix in 2..=999 {
        let candidate = format!("{}_{}", base, suffix);
        if !exists(&candidate) {
            return candidate;
        }
    }
    format!("{}_{}", base, &generate_random_url_token(4))
}

// ---------------------------------------------------------------------------
// Account Provisioning, Linking & Synchronization
// ---------------------------------------------------------------------------

pub fn provision_or_sync_oidc_user(
    conn: &rusqlite::Connection,
    settings: &AppSettings,
    master_secret: &str,
    identity: &VerifiedOidcIdentity,
) -> Result<(User, &'static str), (StatusCode, String)> {
    let provider_label = if settings.oidc_provider_name.trim().is_empty() {
        "Authentik".to_string()
    } else {
        settings.oidc_provider_name.trim().to_string()
    };
    let norm_issuer = normalize_issuer(&identity.issuer);
    let now = Utc::now().to_rfc3339();

    // 1. Exact match by (oidc_issuer, oidc_sub) or legacy oidc_sub
    let existing_by_sub: Option<i64> = conn
        .query_row(
            "SELECT id FROM users WHERE oidc_sub = ?1 AND (oidc_issuer = ?2 OR oidc_issuer IS NULL OR oidc_issuer = '')",
            params![identity.sub, norm_issuer],
            |r| r.get(0),
        )
        .ok();

    let email_clean = identity
        .email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty() && e.contains('@'));
    let email_hash = email_clean.map(compute_email_hash);

    if let Some(uid) = existing_by_sub {
        // Check if blocked before updating
        let sql = format!("SELECT {} FROM users WHERE id = ?1", USER_SELECT_COLS);
        let current_user = conn.query_row(&sql, params![uid], row_to_user).map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Erreur lecture compte SSO : {}", e),
            )
        })?;

        if is_user_blocked(current_user.blocked_until.as_deref()) {
            return Err((
                StatusCode::FORBIDDEN,
                "Ce compte RomVault a été suspendu par un administrateur.".to_string(),
            ));
        }

        // Sync groups/roles if enabled (never demote the sole remaining admin!)
        if settings.oidc_sync_groups {
            let mapped = evaluate_group_permissions(settings, &identity.groups);
            let other_admins: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM users WHERE role = 'admin' AND id != ?1",
                    params![uid],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let effective_role = if current_user.role == "admin" && mapped.role != "admin" && other_admins == 0 {
                "admin"
            } else {
                mapped.role.as_str()
            };
            let is_adm = effective_role == "admin";
            let _ = conn.execute(
                "UPDATE users SET
                    role = ?1,
                    can_download = ?2,
                    can_import = ?3,
                    can_edit_metadata = ?4,
                    can_delete = ?5
                 WHERE id = ?6",
                params![
                    effective_role,
                    (is_adm || mapped.can_download) as i64,
                    (is_adm || mapped.can_import) as i64,
                    (is_adm || mapped.can_edit_metadata) as i64,
                    (is_adm || mapped.can_delete) as i64,
                    uid,
                ],
            );
        }

        // Refresh last_login_at, issuer/provider metadata, and empty display_name/email
        let _ = conn.execute(
            "UPDATE users SET
                oidc_issuer = ?1,
                oidc_provider = ?2,
                last_login_at = ?3,
                display_name = COALESCE(NULLIF(display_name, ''), ?4)
             WHERE id = ?5",
            params![
                norm_issuer,
                provider_label,
                now,
                identity.display_name,
                uid
            ],
        );

        if let (Some(em), Some(eh)) = (email_clean, email_hash.as_deref()) {
            let enc = encrypt_secret(em, master_secret);
            let _ = conn.execute(
                "UPDATE users SET
                    email_enc = COALESCE(NULLIF(email_enc, ''), ?1),
                    email_hash = COALESCE(NULLIF(email_hash, ''), ?2)
                 WHERE id = ?3",
                params![enc, eh, uid],
            );
        }

        let refreshed = conn.query_row(&sql, params![uid], row_to_user).map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Erreur relecture utilisateur SSO : {}", e),
            )
        })?;
        return Ok((refreshed, "login_oidc"));
    }

    // 2. Optional automatic account linking by verified email
    if settings.oidc_link_by_email && identity.email_verified {
        if let (Some(em), Some(ref eh)) = (email_clean, &email_hash) {
            // Try fast lookup via email_hash, or fallback scan on encrypted email_enc for pre-OIDC accounts
            let mut matched_uid: Option<i64> = conn
                .query_row(
                    "SELECT id FROM users WHERE email_hash = ?1 AND (oidc_sub IS NULL OR oidc_sub = '')",
                    params![eh],
                    |r| r.get(0),
                )
                .ok();

            if matched_uid.is_none() {
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT id, email_enc FROM users WHERE (oidc_sub IS NULL OR oidc_sub = '') AND email_enc IS NOT NULL AND email_enc != ''",
                ) {
                    if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                        for (cand_id, enc_val) in rows.flatten() {
                            let dec = crate::crypto::decrypt_secret(&enc_val, master_secret);
                            if dec.trim().eq_ignore_ascii_case(em) {
                                matched_uid = Some(cand_id);
                                break;
                            }
                        }
                    }
                }
            }

            if let Some(uid) = matched_uid {
                let sql = format!("SELECT {} FROM users WHERE id = ?1", USER_SELECT_COLS);
                let current_user = conn.query_row(&sql, params![uid], row_to_user).map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Erreur lecture compte à lier : {}", e),
                    )
                })?;

                if is_user_blocked(current_user.blocked_until.as_deref()) {
                    return Err((
                        StatusCode::FORBIDDEN,
                        "Ce compte RomVault est suspendu.".to_string(),
                    ));
                }

                conn.execute(
                    "UPDATE users SET
                        oidc_sub = ?1,
                        oidc_issuer = ?2,
                        oidc_provider = ?3,
                        email_hash = ?4,
                        last_login_at = ?5,
                        display_name = COALESCE(NULLIF(display_name, ''), ?6)
                     WHERE id = ?7",
                    params![
                        identity.sub,
                        norm_issuer,
                        provider_label,
                        eh,
                        now,
                        identity.display_name,
                        uid
                    ],
                )
                .map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Impossible de lier le compte existant : {}", e),
                    )
                })?;

                if settings.oidc_sync_groups {
                    let mapped = evaluate_group_permissions(settings, &identity.groups);
                    let other_admins: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM users WHERE role = 'admin' AND id != ?1",
                            params![uid],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    let effective_role =
                        if current_user.role == "admin" && mapped.role != "admin" && other_admins == 0 {
                            "admin"
                        } else {
                            mapped.role.as_str()
                        };
                    let is_adm = effective_role == "admin";
                    let _ = conn.execute(
                        "UPDATE users SET role = ?1, can_download = ?2, can_import = ?3, can_edit_metadata = ?4, can_delete = ?5 WHERE id = ?6",
                        params![
                            effective_role,
                            (is_adm || mapped.can_download) as i64,
                            (is_adm || mapped.can_import) as i64,
                            (is_adm || mapped.can_edit_metadata) as i64,
                            (is_adm || mapped.can_delete) as i64,
                            uid,
                        ],
                    );
                }

                let refreshed = conn.query_row(&sql, params![uid], row_to_user).map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Erreur relecture compte lié : {}", e),
                    )
                })?;
                return Ok((refreshed, "oidc_auto_linked"));
            }
        }
    }

    // 3. Just-in-Time (JIT) User Creation
    let total_users: i64 = conn
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap_or(0);

    // Always allow first-ever user creation on a fresh instance when OIDC is pre-configured via .env
    if !settings.oidc_auto_register && total_users > 0 {
        return Err((
            StatusCode::FORBIDDEN,
            format!(
                "Aucun compte RomVault n'est associé à votre identité {} et l'inscription automatique est désactivée.",
                provider_label
            ),
        ));
    }

    let base_username = sanitize_oidc_username(
        identity.preferred_username.as_deref(),
        email_clean,
        identity.display_name.as_deref(),
        &identity.sub,
    );
    let username = find_unique_username(conn, &base_username);

    let mut perms = evaluate_group_permissions(settings, &identity.groups);
    if total_users == 0 {
        // Bootstrap rule: very first user on an empty instance becomes admin automatically
        perms = MappedPermissions {
            role: "admin".to_string(),
            can_download: true,
            can_import: true,
            can_edit_metadata: true,
            can_delete: true,
        };
    }

    let email_enc = email_clean.map(|em| encrypt_secret(em, master_secret));
    let picture_clean = identity
        .picture
        .as_deref()
        .map(str::trim)
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .map(str::to_string);

    conn.execute(
        "INSERT INTO users (
            username,
            password_hash,
            role,
            can_download,
            can_import,
            can_edit_metadata,
            can_delete,
            display_name,
            email_enc,
            email_hash,
            avatar_url,
            oidc_sub,
            oidc_issuer,
            oidc_provider,
            last_login_at,
            created_at
        ) VALUES (?1, '!oidc', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            username,
            perms.role,
            perms.can_download as i64,
            perms.can_import as i64,
            perms.can_edit_metadata as i64,
            perms.can_delete as i64,
            identity.display_name,
            email_enc,
            email_hash,
            picture_clean,
            identity.sub,
            norm_issuer,
            provider_label,
            now,
            now,
        ],
    )
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Impossible de provisionner le compte SSO : {}", e),
        )
    })?;

    let new_id = conn.last_insert_rowid();
    let sql = format!("SELECT {} FROM users WHERE id = ?1", USER_SELECT_COLS);
    let created = conn.query_row(&sql, params![new_id], row_to_user).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Erreur lecture nouveau compte SSO : {}", e),
        )
    })?;

    Ok((created, "oidc_registered"))
}

pub fn link_oidc_to_existing_user(
    conn: &rusqlite::Connection,
    user_id: i64,
    provider_name: &str,
    identity: &VerifiedOidcIdentity,
) -> Result<User, (StatusCode, String)> {
    let norm_issuer = normalize_issuer(&identity.issuer);

    // Ensure this OIDC subject isn't already linked to a DIFFERENT user
    let conflict: Option<(i64, String)> = conn
        .query_row(
            "SELECT id, username FROM users WHERE oidc_sub = ?1 AND (oidc_issuer = ?2 OR oidc_issuer IS NULL OR oidc_issuer = '')",
            params![identity.sub, norm_issuer],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();

    if let Some((other_id, other_name)) = conflict {
        if other_id != user_id {
            return Err((
                StatusCode::CONFLICT,
                format!(
                    "Ce compte {} est déjà associé à l'utilisateur RomVault « {} ».",
                    provider_name, other_name
                ),
            ));
        }
    }

    let provider_label = if provider_name.trim().is_empty() {
        "Authentik"
    } else {
        provider_name.trim()
    };

    conn.execute(
        "UPDATE users SET oidc_sub = ?1, oidc_issuer = ?2, oidc_provider = ?3 WHERE id = ?4",
        params![identity.sub, norm_issuer, provider_label, user_id],
    )
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Impossible d'associer le compte SSO : {}", e),
        )
    })?;

    let sql = format!("SELECT {} FROM users WHERE id = ?1", USER_SELECT_COLS);
    conn.query_row(&sql, params![user_id], row_to_user).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Utilisateur introuvable après liaison SSO : {}", e),
        )
    })
}

// ---------------------------------------------------------------------------
// HTTP Handlers: Login Redirect, Link Redirect, Callback, Unlink, Test & Logout
// ---------------------------------------------------------------------------

fn redirect_with_query(path: &str, key: &str, val: &str) -> Response {
    let target = format!("{}?{}={}", path, key, urlencoding::encode(val));
    Redirect::to(&target).into_response()
}

async fn build_authorization_redirect(
    state: &AppState,
    headers: &HeaderMap,
    mode: OidcFlowMode,
) -> Result<String, (StatusCode, String)> {
    let settings = get_settings(&state.db, &state.config.jwt_secret).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Erreur chargement configuration : {}", e),
        )
    })?;

    if !settings.oidc_enabled
        || settings.oidc_issuer_url.trim().is_empty()
        || settings.oidc_client_id.trim().is_empty()
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "La connexion SSO (Authentik / OIDC) n'est pas activée.".to_string(),
        ));
    }

    let redirect_uri = resolve_redirect_uri(&settings, headers)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    let (doc, _jwks) = fetch_discovery_and_jwks(
        &state.http,
        &settings.oidc_issuer_url,
        settings.oidc_allow_private_ips,
        false,
    )
    .await
    .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;

    let state_token = generate_random_url_token(32);
    let nonce = generate_random_url_token(32);
    let code_verifier = generate_random_url_token(48);
    let code_challenge = compute_pkce_s256_challenge(&code_verifier);

    let scopes = if settings.oidc_scopes.trim().is_empty() {
        "openid profile email groups"
    } else {
        settings.oidc_scopes.trim()
    };
    let final_scopes = if scopes.split_whitespace().any(|s| s == "openid") {
        scopes.to_string()
    } else {
        format!("openid {}", scopes)
    };

    let mut auth_url = Url::parse(&doc.authorization_endpoint).map_err(|e| {
        (
            StatusCode::BAD_GATEWAY,
            format!("Endpoint d'autorisation Authentik invalide : {}", e),
        )
    })?;

    {
        let mut qp = auth_url.query_pairs_mut();
        qp.append_pair("response_type", "code");
        qp.append_pair("client_id", settings.oidc_client_id.trim());
        qp.append_pair("redirect_uri", &redirect_uri);
        qp.append_pair("scope", &final_scopes);
        qp.append_pair("state", &state_token);
        qp.append_pair("nonce", &nonce);
        qp.append_pair("code_challenge", &code_challenge);
        qp.append_pair("code_challenge_method", "S256");
    }

    if let Ok(mut map) = flows_store().lock() {
        let now = Instant::now();
        map.retain(|_, v| now.duration_since(v.created_at) < OIDC_FLOW_TTL);
        if map.len() >= MAX_PENDING_FLOWS {
            if let Some(oldest_key) = map
                .iter()
                .min_by_key(|(_, v)| v.created_at)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_key);
            }
        }
        map.insert(
            state_token,
            PendingOidcFlow {
                nonce,
                code_verifier,
                redirect_uri,
                mode,
                created_at: now,
            },
        );
    }

    Ok(auth_url.to_string())
}

/// `GET /api/auth/oidc/login` — Redirects the browser to Authentik Authorization Endpoint
pub async fn oidc_login_start(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    match build_authorization_redirect(&state, &headers, OidcFlowMode::Login).await {
        Ok(auth_url) => Redirect::to(&auth_url).into_response(),
        Err((_, msg)) => redirect_with_query("/", "sso_error", &msg),
    }
}

/// `POST /api/profile/oidc/link/start` — Returns the Authentik authorization URL to link the current user's account
pub async fn oidc_link_start(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    match build_authorization_redirect(
        &state,
        &headers,
        OidcFlowMode::LinkAccount { user_id: auth.id },
    )
    .await
    {
        Ok(url) => Json(serde_json::json!({ "url": url })).into_response(),
        Err((code, msg)) => (code, Json(serde_json::json!({ "error": msg }))).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct OidcCallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenEndpointResponse {
    access_token: String,
    id_token: Option<String>,
}

/// `GET /api/auth/oidc/callback` — Exchanges authorization code + PKCE verifier, verifies ID token & UserInfo, creates session
pub async fn oidc_callback(
    State(state): State<Arc<AppState>>,
    Query(q): Query<OidcCallbackQuery>,
) -> impl IntoResponse {
    if let Some(err_code) = q.error.as_deref() {
        let desc = q
            .error_description
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(err_code);
        return redirect_with_query("/", "sso_error", &format!("Authentification refusée : {}", desc));
    }

    let Some(state_param) = q.state.as_deref().filter(|s| !s.is_empty()) else {
        return redirect_with_query("/", "sso_error", "Paramètre state OIDC manquant.");
    };

    let pending = {
        let Ok(mut map) = flows_store().lock() else {
            return redirect_with_query("/", "sso_error", "Erreur interne de session SSO.");
        };
        let now = Instant::now();
        map.retain(|_, v| now.duration_since(v.created_at) < OIDC_FLOW_TTL);
        map.remove(state_param)
    };

    let Some(flow) = pending else {
        return redirect_with_query(
            "/",
            "sso_error",
            "La session de connexion SSO a expiré (10 min). Veuillez réessayer.",
        );
    };

    let is_link_mode = matches!(flow.mode, OidcFlowMode::LinkAccount { .. });
    let error_param_key = if is_link_mode {
        "oidc_link_error"
    } else {
        "sso_error"
    };

    let Some(code) = q.code.as_deref().filter(|s| !s.is_empty()) else {
        return redirect_with_query("/", error_param_key, "Code d'autorisation OIDC manquant.");
    };

    let settings = match get_settings(&state.db, &state.config.jwt_secret) {
        Ok(s) => s,
        Err(e) => {
            return redirect_with_query(
                "/",
                error_param_key,
                &format!("Erreur configuration OIDC : {}", e),
            );
        }
    };

    let (doc, mut jwks) = match fetch_discovery_and_jwks(
        &state.http,
        &settings.oidc_issuer_url,
        settings.oidc_allow_private_ips,
        false,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => return redirect_with_query("/", error_param_key, &e),
    };

    // Exchange authorization code for tokens (with PKCE code_verifier)
    let token_url = match resolve_and_validate_endpoint(
        &doc.token_endpoint,
        settings.oidc_allow_private_ips,
    )
    .await
    {
        Ok(u) => u,
        Err(e) => return redirect_with_query("/", error_param_key, &e),
    };

    let mut form_params: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", &flow.redirect_uri),
        ("client_id", settings.oidc_client_id.trim()),
        ("code_verifier", &flow.code_verifier),
    ];
    let secret_trimmed = settings.oidc_client_secret.trim();
    if !secret_trimmed.is_empty() {
        form_params.push(("client_secret", secret_trimmed));
    }

    let token_resp = match state
        .http
        .post(token_url)
        .form(&form_params)
        .timeout(StdDuration::from_secs(15))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return redirect_with_query(
                "/",
                error_param_key,
                &format!("Échec de l'échange du code OIDC avec Authentik : {}", e),
            );
        }
    };

    if !token_resp.status().is_success() {
        let status = token_resp.status().as_u16();
        let body_preview = token_resp.text().await.unwrap_or_default();
        warn!("OIDC token endpoint returned HTTP {}: {}", status, body_preview);
        return redirect_with_query(
            "/",
            error_param_key,
            &format!("Authentik a rejeté l'échange du jeton (HTTP {}). Vérifiez le Client Secret et le Redirect URI.", status),
        );
    }

    let tokens: TokenEndpointResponse = match token_resp.json().await {
        Ok(t) => t,
        Err(e) => {
            return redirect_with_query(
                "/",
                error_param_key,
                &format!("Réponse token Authentik invalide : {}", e),
            );
        }
    };

    let Some(ref raw_id_token) = tokens.id_token else {
        return redirect_with_query(
            "/",
            error_param_key,
            "Aucun id_token retourné par Authentik (vérifiez que le scope 'openid' est présent).",
        );
    };

    // Verify ID token signature; if key rotation occurred on Authentik, refresh JWKS once
    let id_claims = match verify_id_token(
        raw_id_token,
        &jwks,
        settings.oidc_client_id.trim(),
        secret_trimmed,
        &doc.issuer,
        &flow.nonce,
    ) {
        Ok(c) => c,
        Err(_) => {
            if let Ok((fresh_doc, fresh_jwks)) = fetch_discovery_and_jwks(
                &state.http,
                &settings.oidc_issuer_url,
                settings.oidc_allow_private_ips,
                true,
            )
            .await
            {
                jwks = fresh_jwks;
                match verify_id_token(
                    raw_id_token,
                    &jwks,
                    settings.oidc_client_id.trim(),
                    secret_trimmed,
                    &fresh_doc.issuer,
                    &flow.nonce,
                ) {
                    Ok(c) => c,
                    Err(e) => return redirect_with_query("/", error_param_key, &e),
                }
            } else {
                return redirect_with_query(
                    "/",
                    error_param_key,
                    "Signature JWT Authentik invalide.",
                );
            }
        }
    };

    // Enrich claims via UserInfo endpoint (Authentik frequently includes full `groups` and `picture` in userinfo)
    let mut userinfo = UserInfoClaims::default();
    if let Some(ref ui_endpoint) = doc.userinfo_endpoint {
        if let Ok(ui_url) =
            resolve_and_validate_endpoint(ui_endpoint, settings.oidc_allow_private_ips).await
        {
            if let Ok(resp) = state
                .http
                .get(ui_url)
                .bearer_auth(&tokens.access_token)
                .timeout(StdDuration::from_secs(10))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(parsed_ui) = resp.json::<UserInfoClaims>().await {
                        // OIDC Core §5.3.2: UserInfo sub MUST match ID Token sub
                        if parsed_ui
                            .sub
                            .as_deref()
                            .map(|s| s == id_claims.sub)
                            .unwrap_or(true)
                        {
                            userinfo = parsed_ui;
                        } else {
                            warn!("UserInfo sub mismatch ignored for safety");
                        }
                    }
                }
            }
        }
    }

    // Merge groups from ID token + UserInfo
    let mut merged_groups: Vec<String> = Vec::new();
    for g in id_claims
        .groups
        .unwrap_or_default()
        .into_iter()
        .chain(userinfo.groups.unwrap_or_default())
    {
        let trimmed = g.trim().to_string();
        if !trimmed.is_empty() && !merged_groups.iter().any(|x| x.eq_ignore_ascii_case(&trimmed)) {
            merged_groups.push(trimmed);
        }
    }

    let preferred_username = id_claims
        .preferred_username
        .or(userinfo.preferred_username)
        .or(id_claims.nickname)
        .or(userinfo.nickname);
    let display_name = id_claims.name.or(userinfo.name);
    let email = id_claims.email.or(userinfo.email);
    // Authentik self-hosted emails are authoritative; default to true if email is present and email_verified isn't explicitly false
    let email_verified = match (id_claims.email_verified, userinfo.email_verified) {
        (Some(false), _) | (_, Some(false)) => false,
        (Some(true), _) | (_, Some(true)) => true,
        (None, None) => email.is_some(),
    };
    let picture = id_claims.picture.or(userinfo.picture);

    let verified_identity = VerifiedOidcIdentity {
        issuer: doc.issuer.clone(),
        sub: id_claims.sub,
        preferred_username,
        display_name,
        email,
        email_verified,
        picture,
        groups: merged_groups,
    };

    let conn = match state.db.get() {
        Ok(c) => c,
        Err(e) => {
            return redirect_with_query(
                "/",
                error_param_key,
                &format!("Base de données indisponible : {}", e),
            );
        }
    };

    match flow.mode {
        OidcFlowMode::LinkAccount { user_id } => {
            match link_oidc_to_existing_user(
                &conn,
                user_id,
                &settings.oidc_provider_name,
                &verified_identity,
            ) {
                Ok(user) => {
                    log_event(
                        &state.db,
                        Some(user.id),
                        &user.username,
                        "oidc_linked",
                        "security",
                        Some("oidc"),
                        Some(&verified_identity.sub),
                        Some(&settings.oidc_provider_name),
                        Some(&format!(
                            "Compte associé à {} (sub: {})",
                            settings.oidc_provider_name, verified_identity.sub
                        )),
                    );
                    redirect_with_query("/", "oidc_linked", "1")
                }
                Err((_, msg)) => redirect_with_query("/", "oidc_link_error", &msg),
            }
        }
        OidcFlowMode::Login => {
            let (user, audit_action) = match provision_or_sync_oidc_user(
                &conn,
                &settings,
                &state.config.jwt_secret,
                &verified_identity,
            ) {
                Ok(res) => res,
                Err((_, msg)) => return redirect_with_query("/", "sso_error", &msg),
            };

            info!(
                "SSO login succeeded for user '{}' (id={}, action={}) via {}",
                user.username, user.id, audit_action, settings.oidc_provider_name
            );

            let detail_msg = match audit_action {
                "oidc_registered" => format!(
                    "Création automatique du compte via SSO {} (rôle: {})",
                    settings.oidc_provider_name, user.role
                ),
                "oidc_auto_linked" => format!(
                    "Liaison automatique par e-mail et connexion via SSO {}",
                    settings.oidc_provider_name
                ),
                _ => format!("Connexion réussie via SSO {}", settings.oidc_provider_name),
            };

            log_event(
                &state.db,
                Some(user.id),
                &user.username,
                audit_action,
                "auth",
                Some("user"),
                Some(&user.id.to_string()),
                Some(&user.username),
                Some(&detail_msg),
            );

            let session_jwt = match create_token(&user, &state.config.jwt_secret) {
                Ok(t) => t,
                Err(e) => {
                    return redirect_with_query(
                        "/",
                        "sso_error",
                        &format!("Impossible de créer la session : {}", e),
                    );
                }
            };

            let mut resp_headers = HeaderMap::new();
            resp_headers.insert(header::SET_COOKIE, build_session_cookie(&session_jwt));
            resp_headers.insert(header::LOCATION, HeaderValue::from_static("/"));

            (StatusCode::FOUND, resp_headers).into_response()
        }
    }
}

/// `DELETE /api/profile/oidc/link` — Unlinks Authentik from the user's account (requires a local password first to prevent lockout)
pub async fn oidc_unlink(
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

    let row: Result<(String, Option<String>, Option<String>), _> = conn.query_row(
        "SELECT password_hash, oidc_sub, oidc_provider FROM users WHERE id = ?1",
        params![auth.id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    );

    let Ok((pw_hash, oidc_sub, oidc_provider)) = row else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Utilisateur introuvable" })),
        )
            .into_response();
    };

    if oidc_sub.as_deref().map(|s| s.is_empty()).unwrap_or(true) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Aucun compte SSO n'est associé à ce profil" })),
        )
            .into_response();
    }

    let passkeys_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM webauthn_credentials WHERE user_id = ?1",
            params![auth.id],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let has_local_pw = !pw_hash.is_empty() && pw_hash != "!oidc";
    if !has_local_pw && passkeys_count == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Définissez d'abord un mot de passe local (ou ajoutez une Passkey) avant de dissocier Authentik, afin de ne pas perdre l'accès à votre compte."
            })),
        )
            .into_response();
    }

    if let Err(e) = conn.execute(
        "UPDATE users SET oidc_sub = NULL, oidc_issuer = NULL, oidc_provider = NULL WHERE id = ?1",
        params![auth.id],
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    let provider_name = oidc_provider.unwrap_or_else(|| "Authentik".to_string());
    log_event(
        &state.db,
        Some(auth.id),
        &auth.username,
        "oidc_unlinked",
        "security",
        Some("user"),
        Some(&auth.id.to_string()),
        Some(&auth.username),
        Some(&format!("Compte SSO {} dissocié", provider_name)),
    );

    Json(serde_json::json!({ "ok": true })).into_response()
}

/// Resolves the Authentik `end_session_endpoint` URL if the logging-out user is linked to OIDC.
pub async fn resolve_end_session_logout_url(state: &AppState, headers: &HeaderMap) -> Option<String> {
    let token = extract_token_from_headers(headers)?;
    let claims = decode::<Claims>(
        &token,
        &DecodingKey::from_secret(state.config.jwt_secret.as_bytes()),
        &Validation::default(),
    )
    .ok()?
    .claims;

    let is_oidc_user = {
        let conn = state.db.get().ok()?;
        let sub: Option<String> = conn
            .query_row(
                "SELECT oidc_sub FROM users WHERE id = ?1",
                params![claims.sub],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        sub.map(|s| !s.trim().is_empty()).unwrap_or(false)
    };

    if !is_oidc_user {
        return None;
    }

    let settings = get_settings(&state.db, &state.config.jwt_secret).ok()?;
    if !settings.oidc_enabled || settings.oidc_issuer_url.trim().is_empty() {
        return None;
    }

    let (doc, _) = fetch_discovery_and_jwks(
        &state.http,
        &settings.oidc_issuer_url,
        settings.oidc_allow_private_ips,
        false,
    )
    .await
    .ok()?;

    let end_session = doc.end_session_endpoint?;
    let mut url = Url::parse(&end_session).ok()?;

    // Add client_id and post_logout_redirect_uri when origin is known
    if let Ok(origin) = resolve_external_origin(headers) {
        let post_logout = format!("{}/?local=1", origin.trim_end_matches('/'));
        let mut qp = url.query_pairs_mut();
        if !settings.oidc_client_id.trim().is_empty() {
            qp.append_pair("client_id", settings.oidc_client_id.trim());
        }
        qp.append_pair("post_logout_redirect_uri", &post_logout);
    }

    Some(url.to_string())
}

#[derive(Debug, Deserialize)]
pub struct TestOidcRequest {
    pub oidc_issuer_url: String,
    pub oidc_client_id: String,
    #[serde(default)]
    pub oidc_client_secret: Option<String>,
    #[serde(default)]
    pub oidc_allow_private_ips: Option<bool>,
}

/// `POST /api/config/test-oidc` — Admin connection tester for Authentik Discovery + JWKS
pub async fn test_oidc_handler(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<TestOidcRequest>,
) -> impl IntoResponse {
    if req.oidc_issuer_url.trim().is_empty() || req.oidc_client_id.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(OidcTestResult {
                ok: false,
                message: "Veuillez renseigner l'URL Issuer Authentik et le Client ID.".to_string(),
                issuer: None,
                authorization_endpoint: None,
                token_endpoint: None,
                userinfo_endpoint: None,
                end_session_endpoint: None,
                jwks_keys_count: None,
            }),
        )
            .into_response();
    }

    if !crate::db::is_oidc_from_env() {
        if let Err(e) = save_oidc_creds(
            &state.db,
            &req.oidc_issuer_url,
            &req.oidc_client_id,
            req.oidc_client_secret.as_deref(),
            req.oidc_allow_private_ips,
            &state.config.jwt_secret,
        ) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(OidcTestResult {
                    ok: false,
                    message: format!("Erreur de sauvegarde : {}", e),
                    issuer: None,
                    authorization_endpoint: None,
                    token_endpoint: None,
                    userinfo_endpoint: None,
                    end_session_endpoint: None,
                    jwks_keys_count: None,
                }),
            )
                .into_response();
        }
    }

    let allow_priv = req.oidc_allow_private_ips.unwrap_or(true);
    match fetch_discovery_and_jwks(&state.http, &req.oidc_issuer_url, allow_priv, true).await {
        Ok((doc, jwks)) => Json(OidcTestResult {
            ok: true,
            message: format!(
                "Découverte OpenID Connect réussie ! ({} clé(s) publique(s) JWKS chargée(s))",
                jwks.keys.len()
            ),
            issuer: Some(doc.issuer),
            authorization_endpoint: Some(doc.authorization_endpoint),
            token_endpoint: Some(doc.token_endpoint),
            userinfo_endpoint: doc.userinfo_endpoint,
            end_session_endpoint: doc.end_session_endpoint,
            jwks_keys_count: Some(jwks.keys.len()),
        })
        .into_response(),
        Err(err_msg) => Json(OidcTestResult {
            ok: false,
            message: err_msg,
            issuer: None,
            authorization_endpoint: None,
            token_endpoint: None,
            userinfo_endpoint: None,
            end_session_endpoint: None,
            jwks_keys_count: None,
        })
        .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_pool;

    fn sample_settings() -> AppSettings {
        AppSettings {
            roms_dir: "/tmp/roms".to_string(),
            ss_dev_id: String::new(),
            ss_dev_password: String::new(),
            ss_user: String::new(),
            ss_password: String::new(),
            ss_language: "fr".to_string(),
            ss_region: "eu".to_string(),
            igdb_client_id: String::new(),
            igdb_client_secret: String::new(),
            ra_username: String::new(),
            ra_api_key: String::new(),
            auto_scrape_on_import: true,
            auto_ra_on_import: true,
            oidc_enabled: true,
            oidc_provider_name: "Authentik".to_string(),
            oidc_issuer_url: "https://auth.chomiam.ovh/application/o/romvault/".to_string(),
            oidc_client_id: "romvault-client-id".to_string(),
            oidc_client_secret: "super-secret-hs256-key-for-tests".to_string(),
            oidc_redirect_uri: String::new(),
            oidc_scopes: "openid profile email groups".to_string(),
            oidc_auto_register: true,
            oidc_link_by_email: true,
            oidc_auto_redirect: false,
            oidc_disable_local_login: false,
            oidc_sync_groups: true,
            oidc_admin_groups: "romvault-admins, authentik Admins".to_string(),
            oidc_import_groups: "romvault-importers".to_string(),
            oidc_edit_groups: "romvault-editors".to_string(),
            oidc_delete_groups: "romvault-deleters".to_string(),
            oidc_default_can_download: true,
            oidc_default_can_import: false,
            oidc_default_can_edit: false,
            oidc_default_can_delete: false,
            oidc_allow_private_ips: true,
        }
    }

    #[test]
    fn test_pkce_s256_rfc7636_vector() {
        // Official RFC 7636 Appendix B test vector
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = compute_pkce_s256_challenge(verifier);
        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn test_discovery_url_normalization_authentik_variants() {
        assert_eq!(
            build_discovery_url("https://auth.example.com/application/o/romvault/").unwrap(),
            "https://auth.example.com/application/o/romvault/.well-known/openid-configuration"
        );
        assert_eq!(
            build_discovery_url("https://auth.example.com/application/o/romvault").unwrap(),
            "https://auth.example.com/application/o/romvault/.well-known/openid-configuration"
        );
        assert_eq!(
            build_discovery_url(
                "https://auth.example.com/application/o/romvault/.well-known/openid-configuration"
            )
            .unwrap(),
            "https://auth.example.com/application/o/romvault/.well-known/openid-configuration"
        );
        assert_eq!(
            normalize_issuer("https://auth.example.com/application/o/romvault/"),
            "https://auth.example.com/application/o/romvault"
        );
        assert!(build_discovery_url("").is_err());
        assert!(build_discovery_url("ftp://auth.example.com").is_err());
    }

    #[test]
    fn test_group_role_and_permission_mapping() {
        let s = sample_settings();

        // Admin group match (case-insensitive)
        let adm = evaluate_group_permissions(&s, &["Authentik Admins".to_string()]);
        assert_eq!(adm.role, "admin");
        assert!(adm.can_download && adm.can_import && adm.can_edit_metadata && adm.can_delete);

        // Granular importer + editor groups
        let contributor = evaluate_group_permissions(
            &s,
            &["romvault-importers".to_string(), "ROMVAULT-EDITORS".to_string()],
        );
        assert_eq!(contributor.role, "user");
        assert!(contributor.can_download);
        assert!(contributor.can_import);
        assert!(contributor.can_edit_metadata);
        assert!(!contributor.can_delete);

        // Default member with no matching group
        let standard = evaluate_group_permissions(&s, &["family".to_string()]);
        assert_eq!(standard.role, "user");
        assert!(standard.can_download);
        assert!(!standard.can_import);
        assert!(!standard.can_edit_metadata);
        assert!(!standard.can_delete);
    }

    #[test]
    fn test_id_token_hs256_verification_nonce_aud_iss() {
        #[derive(Serialize)]
        struct TestClaims {
            iss: String,
            sub: String,
            aud: Vec<String>,
            exp: usize,
            nonce: String,
            preferred_username: String,
        }

        let secret = "my-authentik-client-secret-32bytes";
        let claims = TestClaims {
            iss: "https://auth.example.com/application/o/romvault/".to_string(),
            sub: "authentik-uid-999".to_string(),
            aud: vec!["romvault-client".to_string()],
            exp: (Utc::now().timestamp() + 300) as usize,
            nonce: "expected-nonce-123".to_string(),
            preferred_username: "chomiam".to_string(),
        };

        let token = jsonwebtoken::encode(
            &jsonwebtoken::Header::new(Algorithm::HS256),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()),
        )
        .unwrap();

        let empty_jwks = JwkSet { keys: vec![] };

        // Valid verification (even with trailing slash differences on issuer)
        let verified = verify_id_token(
            &token,
            &empty_jwks,
            "romvault-client",
            secret,
            "https://auth.example.com/application/o/romvault",
            "expected-nonce-123",
        )
        .expect("ID token should verify");
        assert_eq!(verified.sub, "authentik-uid-999");

        // Wrong nonce must fail
        assert!(verify_id_token(
            &token,
            &empty_jwks,
            "romvault-client",
            secret,
            "https://auth.example.com/application/o/romvault/",
            "wrong-nonce"
        )
        .is_err());

        // Wrong client_id audience must fail
        assert!(verify_id_token(
            &token,
            &empty_jwks,
            "other-client",
            secret,
            "https://auth.example.com/application/o/romvault/",
            "expected-nonce-123"
        )
        .is_err());
    }

    #[test]
    fn test_jit_provisioning_email_linking_group_sync_and_sole_admin_protection() {
        let dir = std::env::temp_dir().join(format!(
            "romvault_oidc_test_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("oidc.db");
        let pool = init_pool(&db_path, "/tmp/roms").unwrap();
        let conn = pool.get().unwrap();
        let master_secret = "unit-test-master-secret-key-0123456789";
        let settings = sample_settings();

        // 1. First user on an empty database becomes Admin automatically (bootstrap protection)
        let first_id = VerifiedOidcIdentity {
            issuer: "https://auth.chomiam.ovh/application/o/romvault/".to_string(),
            sub: "sub-first-user".to_string(),
            preferred_username: Some("Chomiam".to_string()),
            display_name: Some("Chomiam Admin".to_string()),
            email: Some("chomiam@example.com".to_string()),
            email_verified: true,
            picture: None,
            groups: vec![], // Even without admin group, first user is bootstrapped as admin
        };

        let (u1, act1) =
            provision_or_sync_oidc_user(&conn, &settings, master_secret, &first_id).unwrap();
        assert_eq!(act1, "oidc_registered");
        assert_eq!(u1.username, "chomiam");
        assert_eq!(u1.role, "admin");
        assert!(u1.oidc_linked);
        assert!(!u1.has_local_password);

        // 2. Subsequent login of sole admin without admin group MUST NOT demote sole admin
        let (u1_again, act1_again) =
            provision_or_sync_oidc_user(&conn, &settings, master_secret, &first_id).unwrap();
        assert_eq!(act1_again, "login_oidc");
        assert_eq!(u1_again.id, u1.id);
        assert_eq!(u1_again.role, "admin");

        // 3. Pre-existing local account with matching encrypted email gets auto-linked on verified OIDC login
        let bob_email = "bob@retro.local";
        let bob_enc = encrypt_secret(bob_email, master_secret);
        let bob_hash = compute_email_hash(bob_email);
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO users (username, password_hash, role, email_enc, email_hash, created_at)
             VALUES ('bob', 'argon2hash', 'user', ?1, ?2, ?3)",
            params![bob_enc, bob_hash, now],
        )
        .unwrap();
        let bob_db_id = conn.last_insert_rowid();

        let bob_oidc = VerifiedOidcIdentity {
            issuer: "https://auth.chomiam.ovh/application/o/romvault/".to_string(),
            sub: "sub-bob-authentik".to_string(),
            preferred_username: Some("bob".to_string()),
            display_name: Some("Bob Retro".to_string()),
            email: Some("BOB@retro.local".to_string()),
            email_verified: true,
            picture: None,
            groups: vec!["romvault-importers".to_string()],
        };

        let (linked_bob, act_bob) =
            provision_or_sync_oidc_user(&conn, &settings, master_secret, &bob_oidc).unwrap();
        assert_eq!(act_bob, "oidc_auto_linked");
        assert_eq!(linked_bob.id, bob_db_id);
        assert!(linked_bob.oidc_linked);
        assert!(linked_bob.has_local_password);
        assert!(linked_bob.can_import);
        assert!(!linked_bob.can_delete);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
