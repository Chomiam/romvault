use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use base64::Engine as _;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::RwLock;
use tracing::{error, info, warn};

use crate::audit::log_event;
use crate::auth::AdminUser;
use crate::AppState;

const DEFAULT_UPDATE_IMAGE: &str = "forgejo.chomiam.ovh/chomiam/romvault:latest";
const DEFAULT_FORGEJO_API: &str = "https://forgejo.chomiam.ovh/api/v1/repos/chomiam/romvault";
const DEFAULT_CHECK_INTERVAL_SECS: u64 = 1800;
const MIN_CHECK_INTERVAL_SECS: u64 = 60;
const DEFAULT_CONTAINER_NAME: &str = "romvault";
const DEFAULT_DOCKER_SOCKET: &str = "/var/run/docker.sock";
const MAX_PULL_LOGS: usize = 15;

const OCI_MANIFEST_ACCEPT: &str = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.manifest.v1+json";

#[derive(Debug, Clone)]
pub struct UpdaterConfig {
    pub image: String,
    pub forgejo_api: String,
    pub registry_user: Option<String>,
    pub registry_token: Option<String>,
    pub check_interval_secs: u64,
    pub container_name: String,
    pub docker_socket: String,
    pub current_version: String,
    pub current_git_sha: String,
    pub current_build_time: String,
}

impl UpdaterConfig {
    pub fn from_env() -> Self {
        let image = env_non_empty("UPDATE_IMAGE")
            .unwrap_or_else(|| DEFAULT_UPDATE_IMAGE.to_string());
        let forgejo_api = env_non_empty("UPDATE_FORGEJO_API")
            .unwrap_or_else(|| DEFAULT_FORGEJO_API.to_string())
            .trim_end_matches('/')
            .to_string();
        let registry_user = env_non_empty("UPDATE_REGISTRY_USER");
        let registry_token =
            env_non_empty("UPDATE_REGISTRY_TOKEN").or_else(|| env_non_empty("FORGEJO_TOKEN"));
        let check_interval_secs = std::env::var("UPDATE_CHECK_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_CHECK_INTERVAL_SECS)
            .max(MIN_CHECK_INTERVAL_SECS);
        let container_name = env_non_empty("UPDATE_CONTAINER_NAME")
            .unwrap_or_else(|| DEFAULT_CONTAINER_NAME.to_string());
        let docker_socket = env_non_empty("DOCKER_SOCKET")
            .unwrap_or_else(|| DEFAULT_DOCKER_SOCKET.to_string());
        let current_version = env_non_empty("ROMVAULT_VERSION")
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
        let current_git_sha = env_non_empty("ROMVAULT_GIT_SHA")
            .unwrap_or_else(|| "local".to_string());
        let current_build_time = env_non_empty("ROMVAULT_BUILD_TIME")
            .filter(|v| v != "unknown")
            .unwrap_or_default();

        Self {
            image,
            forgejo_api,
            registry_user,
            registry_token,
            check_interval_secs,
            container_name,
            docker_socket,
            current_version,
            current_git_sha,
            current_build_time,
        }
    }
}

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateState {
    pub status: String, // "idle" | "checking" | "pulling" | "restarting" | "completed" | "error"
    pub update_available: bool,
    pub docker_available: bool,
    pub docker_error: Option<String>,
    pub registry_image_published: bool,
    pub image: String,
    pub current_version: String,
    pub current_git_sha: String,
    pub current_digest: Option<String>,
    pub current_created: Option<String>,
    pub remote_digest: Option<String>,
    pub remote_created: Option<String>,
    pub latest_commit_sha: Option<String>,
    pub latest_commit_message: Option<String>,
    pub latest_commit_date: Option<String>,
    pub last_checked_at: Option<String>,
    pub check_interval_secs: u64,
    pub pull_progress_pct: u8,
    pub pull_layers_done: usize,
    pub pull_layers_total: usize,
    pub pull_bytes_done: u64,
    pub pull_bytes_total: u64,
    pub stage_detail: String,
    pub pull_logs: Vec<String>,
    pub error: Option<String>,
    pub started_at: Option<String>,
}

impl UpdateState {
    fn from_config(cfg: &UpdaterConfig) -> Self {
        Self {
            status: "idle".to_string(),
            update_available: false,
            docker_available: false,
            docker_error: None,
            registry_image_published: false,
            image: cfg.image.clone(),
            current_version: cfg.current_version.clone(),
            current_git_sha: cfg.current_git_sha.clone(),
            current_digest: None,
            current_created: if cfg.current_build_time.is_empty() {
                None
            } else {
                Some(cfg.current_build_time.clone())
            },
            remote_digest: None,
            remote_created: None,
            latest_commit_sha: None,
            latest_commit_message: None,
            latest_commit_date: None,
            last_checked_at: None,
            check_interval_secs: cfg.check_interval_secs,
            pull_progress_pct: 0,
            pull_layers_done: 0,
            pull_layers_total: 0,
            pull_bytes_done: 0,
            pull_bytes_total: 0,
            stage_detail: String::new(),
            pull_logs: Vec::new(),
            error: None,
            started_at: None,
        }
    }
}

static UPDATE_STATE: OnceLock<Arc<RwLock<UpdateState>>> = OnceLock::new();

pub fn get_shared_state() -> Arc<RwLock<UpdateState>> {
    UPDATE_STATE
        .get_or_init(|| {
            let cfg = UpdaterConfig::from_env();
            Arc::new(RwLock::new(UpdateState::from_config(&cfg)))
        })
        .clone()
}

/// Called once on normal RomVault startup to surface any rollback error left by `--self-update-helper`.
pub async fn init_updater_on_startup(data_dir: &Path) {
    let err_path = data_dir.join("last_update_error.txt");
    if let Ok(contents) = std::fs::read_to_string(&err_path) {
        let trimmed = contents.trim().to_string();
        let _ = std::fs::remove_file(&err_path);
        if !trimmed.is_empty() {
            warn!("Previous Docker update rolled back: {}", trimmed);
            let shared = get_shared_state();
            let mut st = shared.write().await;
            st.status = "error".to_string();
            st.error = Some(trimmed);
            st.stage_detail = "Mise à jour annulée (rollback automatique effectué)".to_string();
        }
    }
}

pub fn check_interval_secs() -> u64 {
    UpdaterConfig::from_env().check_interval_secs
}

// ---------------------------------------------------------------------------
// Image reference & WWW-Authenticate parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRef {
    pub registry: String,
    pub repository: String,
    pub tag: String,
    pub from_image: String,
}

pub fn parse_image_ref(raw: &str) -> Result<ImageRef, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Référence d'image Docker vide".to_string());
    }

    // Strip optional @sha256:... suffix before splitting tag
    let without_digest = trimmed.split('@').next().unwrap_or(trimmed);

    // A tag colon must appear AFTER the last '/'
    let last_slash = without_digest.rfind('/');
    let (name_part, tag) = match without_digest.rfind(':') {
        Some(colon_idx) if last_slash.map_or(true, |slash_idx| colon_idx > slash_idx) => {
            let t = &without_digest[colon_idx + 1..];
            if t.is_empty() {
                return Err(format!("Tag d'image invalide dans '{}'", raw));
            }
            (&without_digest[..colon_idx], t.to_string())
        }
        _ => (without_digest, "latest".to_string()),
    };

    if name_part.is_empty() {
        return Err(format!("Nom d'image invalide dans '{}'", raw));
    }

    let parts: Vec<&str> = name_part.splitn(2, '/').collect();
    let (registry, repository, from_image) = if parts.len() == 2
        && (parts[0].contains('.') || parts[0].contains(':') || parts[0] == "localhost")
    {
        let reg = parts[0].to_string();
        let repo = parts[1].to_string();
        let fi = format!("{}/{}", reg, repo);
        (reg, repo, fi)
    } else if parts.len() == 2 {
        (
            "registry-1.docker.io".to_string(),
            name_part.to_string(),
            name_part.to_string(),
        )
    } else {
        (
            "registry-1.docker.io".to_string(),
            format!("library/{}", name_part),
            name_part.to_string(),
        )
    };

    if repository.is_empty() {
        return Err(format!("Dépôt d'image manquant dans '{}'", raw));
    }

    Ok(ImageRef {
        registry,
        repository,
        tag,
        from_image,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BearerChallenge {
    pub realm: String,
    pub service: Option<String>,
    pub scope: Option<String>,
}

pub fn parse_www_authenticate_bearer(header: &str) -> Option<BearerChallenge> {
    let trimmed = header.trim();
    if trimmed.len() < 7 || !trimmed[..6].eq_ignore_ascii_case("bearer") {
        return None;
    }
    let rest = trimmed[6..].trim();
    if rest.is_empty() {
        return None;
    }

    let mut params: HashMap<String, String> = HashMap::new();
    let chars: Vec<char> = rest.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // Skip whitespace and commas
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == ',') {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        // Read key
        let key_start = i;
        while i < chars.len() && chars[i] != '=' && chars[i] != ',' {
            i += 1;
        }
        let key = chars[key_start..i]
            .iter()
            .collect::<String>()
            .trim()
            .to_ascii_lowercase();
        if i >= chars.len() || chars[i] != '=' {
            break;
        }
        i += 1; // skip '='
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '"' {
            i += 1; // skip opening quote
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    value.push(chars[i + 1]);
                    i += 2;
                } else if chars[i] == '"' {
                    i += 1;
                    break;
                } else {
                    value.push(chars[i]);
                    i += 1;
                }
            }
        } else {
            while i < chars.len() && chars[i] != ',' {
                value.push(chars[i]);
                i += 1;
            }
            value = value.trim().to_string();
        }
        if !key.is_empty() {
            params.insert(key, value);
        }
    }

    let realm = params.remove("realm")?;
    if realm.is_empty() {
        return None;
    }
    Some(BearerChallenge {
        realm,
        service: params.remove("service").filter(|s| !s.is_empty()),
        scope: params.remove("scope").filter(|s| !s.is_empty()),
    })
}

// ---------------------------------------------------------------------------
// Lightweight HTTP/1.1 client over Unix Domain Socket (/var/run/docker.sock)
// ---------------------------------------------------------------------------

pub fn decode_chunked_body(raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut pos = 0;
    let mut saw_terminator = false;

    while pos < raw.len() {
        let Some(crlf_rel) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Err("Encodage chunked invalide : fin de taille introuvable".to_string());
        };
        let size_line = std::str::from_utf8(&raw[pos..pos + crlf_rel])
            .map_err(|e| format!("Taille chunk UTF-8 invalide : {}", e))?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_size = usize::from_str_radix(size_hex, 16)
            .map_err(|e| format!("Taille chunk hex invalide '{}': {}", size_hex, e))?;
        pos += crlf_rel + 2;

        if chunk_size == 0 {
            saw_terminator = true;
            break;
        }

        if pos + chunk_size > raw.len() {
            return Err("Encodage chunked tronqué".to_string());
        }
        out.extend_from_slice(&raw[pos..pos + chunk_size]);
        pos += chunk_size;

        if pos + 2 <= raw.len() && &raw[pos..pos + 2] == b"\r\n" {
            pos += 2;
        } else if pos < raw.len() && raw[pos] == b'\n' {
            pos += 1;
        } else {
            return Err("Encodage chunked invalide : CRLF manquant après bloc".to_string());
        }
    }

    if !saw_terminator {
        return Err("Encodage chunked tronqué : bloc terminal manquant".to_string());
    }

    Ok(out)
}

struct ParsedResponseHeaders {
    status: u16,
    chunked: bool,
    content_length: Option<usize>,
}

async fn read_http_response_headers(
    reader: &mut BufReader<UnixStream>,
) -> Result<ParsedResponseHeaders, String> {
    let mut status_line = String::new();
    let n = reader
        .read_line(&mut status_line)
        .await
        .map_err(|e| format!("Erreur lecture statut HTTP Docker : {}", e))?;
    if n == 0 {
        return Err("Connexion fermée par Docker avant la réponse HTTP".to_string());
    }

    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("Ligne de statut HTTP Docker invalide : '{}'", status_line.trim()))?;

    let mut chunked = false;
    let mut content_length: Option<usize> = None;

    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .await
            .map_err(|e| format!("Erreur lecture en-têtes HTTP Docker : {}", e))?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, val)) = trimmed.split_once(':') {
            let k = name.trim().to_ascii_lowercase();
            let v = val.trim();
            if k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            } else if k == "content-length" {
                content_length = v.parse::<usize>().ok();
            }
        }
    }

    Ok(ParsedResponseHeaders {
        status,
        chunked,
        content_length,
    })
}

async fn write_http_request(
    stream: &mut UnixStream,
    method: &str,
    path: &str,
    body: Option<&str>,
    extra_headers: &[(&str, &str)],
) -> Result<(), String> {
    let mut req = format!(
        "{} {} HTTP/1.1\r\nHost: localhost\r\nUser-Agent: RomVault-Updater/1.0\r\nConnection: close\r\n",
        method, path
    );
    let mut has_content_type = false;
    for (k, v) in extra_headers {
        if k.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        req.push_str(k);
        req.push_str(": ");
        req.push_str(v);
        req.push_str("\r\n");
    }
    if let Some(b) = body {
        if !has_content_type {
            req.push_str("Content-Type: application/json\r\n");
        }
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    } else if method == "POST" || method == "PUT" {
        req.push_str("Content-Length: 0\r\n");
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| format!("Erreur envoi requête Docker : {}", e))?;
    if let Some(b) = body {
        stream
            .write_all(b.as_bytes())
            .await
            .map_err(|e| format!("Erreur envoi corps requête Docker : {}", e))?;
    }
    stream
        .flush()
        .await
        .map_err(|e| format!("Erreur flush socket Docker : {}", e))?;
    Ok(())
}

async fn read_body_complete(
    reader: &mut BufReader<UnixStream>,
    hdrs: &ParsedResponseHeaders,
) -> Result<Vec<u8>, String> {
    if hdrs.status == 204 || hdrs.status == 304 {
        return Ok(Vec::new());
    }

    if hdrs.chunked {
        let mut raw = Vec::new();
        let mut saw_terminator = false;
        loop {
            let mut size_line = String::new();
            let n = reader
                .read_line(&mut size_line)
                .await
                .map_err(|e| format!("Erreur lecture taille chunk Docker : {}", e))?;
            if n == 0 {
                break;
            }
            let trimmed = size_line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let size_hex = trimmed.split(';').next().unwrap_or("").trim();
            let chunk_size = usize::from_str_radix(size_hex, 16)
                .map_err(|e| format!("Taille chunk Docker invalide '{}': {}", size_hex, e))?;
            raw.extend_from_slice(trimmed.as_bytes());
            raw.extend_from_slice(b"\r\n");
            if chunk_size == 0 {
                saw_terminator = true;
                raw.extend_from_slice(b"\r\n");
                break;
            }
            let mut buf = vec![0u8; chunk_size];
            reader
                .read_exact(&mut buf)
                .await
                .map_err(|e| format!("Erreur lecture bloc chunk Docker : {}", e))?;
            raw.extend_from_slice(&buf);
            raw.extend_from_slice(b"\r\n");
            // Consume trailing CRLF after chunk payload
            let mut crlf = String::new();
            let _ = reader.read_line(&mut crlf).await;
        }
        if !saw_terminator {
            return Err("Réponse HTTP chunked Docker tronquée avant le bloc terminal".to_string());
        }
        return decode_chunked_body(&raw);
    }

    if let Some(len) = hdrs.content_length {
        let mut buf = vec![0u8; len];
        reader
            .read_exact(&mut buf)
            .await
            .map_err(|e| format!("Erreur lecture corps Docker ({} octets) : {}", len, e))?;
        return Ok(buf);
    }

    let mut out = Vec::new();
    reader
        .read_to_end(&mut out)
        .await
        .map_err(|e| format!("Erreur lecture réponse Docker : {}", e))?;
    Ok(out)
}

pub async fn docker_request(
    socket_path: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
    extra_headers: &[(&str, &str)],
) -> Result<(u16, String), String> {
    let connect_res = tokio::time::timeout(
        Duration::from_secs(10),
        UnixStream::connect(socket_path),
    )
    .await
    .map_err(|_| format!("Délai dépassé lors de la connexion au socket Docker ({})", socket_path))?;

    let mut stream = connect_res.map_err(|e| format_docker_socket_err(socket_path, &e))?;

    tokio::time::timeout(Duration::from_secs(45), async {
        write_http_request(&mut stream, method, path, body, extra_headers).await?;
        let mut reader = BufReader::new(stream);
        let hdrs = read_http_response_headers(&mut reader).await?;
        let body_bytes = read_body_complete(&mut reader, &hdrs).await?;
        let body_str = String::from_utf8_lossy(&body_bytes).to_string();
        Ok((hdrs.status, body_str))
    })
    .await
    .map_err(|_| format!("Délai dépassé sur la requête Docker {} {}", method, path))?
}

fn format_docker_socket_err(socket_path: &str, err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::NotFound => format!(
            "Socket Docker introuvable ({}). Montez /var/run/docker.sock dans docker-compose.yml.",
            socket_path
        ),
        std::io::ErrorKind::PermissionDenied => format!(
            "Accès refusé au socket Docker ({}). Vérifiez group_add / DOCKER_GID dans docker-compose.yml.",
            socket_path
        ),
        _ => format!("Impossible de contacter le socket Docker ({}) : {}", socket_path, err),
    }
}

pub async fn check_docker_socket(socket_path: &str) -> Result<(), String> {
    if !Path::new(socket_path).exists() {
        return Err(format!(
            "Socket Docker introuvable ({}). Montez /var/run/docker.sock dans docker-compose.yml.",
            socket_path
        ));
    }
    let (status, body) = docker_request(socket_path, "GET", "/_ping", None, &[]).await?;
    if status == 200 && body.trim() == "OK" {
        Ok(())
    } else {
        Err(format!(
            "Réponse inattendue de Docker Engine (HTTP {}) : {}",
            status,
            body.trim()
        ))
    }
}

// ---------------------------------------------------------------------------
// Streaming Docker pull & progress tracking
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct LayerProgress {
    pub status: String,
    pub download_current: u64,
    pub download_total: u64,
    pub extract_current: u64,
    pub extract_total: u64,
    pub done: bool,
}

impl LayerProgress {
    fn fraction(&self) -> f64 {
        if self.done {
            return 1.0;
        }
        match self.status.as_str() {
            "Pull complete" | "Already exists" => 1.0,
            "Extracting" => {
                if self.extract_total > 0 {
                    0.68 + 0.30 * (self.extract_current as f64 / self.extract_total as f64).min(1.0)
                } else {
                    0.78
                }
            }
            "Verifying Checksum" | "Download complete" => 0.68,
            "Downloading" => {
                if self.download_total > 0 {
                    0.04 + 0.62 * (self.download_current as f64 / self.download_total as f64).min(1.0)
                } else {
                    0.18
                }
            }
            "Pulling fs layer" | "Waiting" => 0.02,
            _ => 0.05,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PullProgressSnapshot {
    pub progress_pct: u8,
    pub layers_done: usize,
    pub layers_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub stage_detail: String,
    pub logs: Vec<String>,
}

#[derive(Debug, Default)]
pub struct PullProgressTracker {
    layers: HashMap<String, LayerProgress>,
    logs: Vec<String>,
    last_log_key: Option<String>,
    stage_detail: String,
}

#[derive(Debug, Deserialize)]
struct DockerPullEvent {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default, rename = "progressDetail")]
    progress_detail: Option<DockerProgressDetail>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default, rename = "errorDetail")]
    error_detail: Option<DockerErrorDetail>,
}

#[derive(Debug, Deserialize)]
struct DockerProgressDetail {
    #[serde(default)]
    current: Option<u64>,
    #[serde(default)]
    total: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct DockerErrorDetail {
    #[serde(default)]
    message: Option<String>,
}

impl PullProgressTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ingest_json_line(&mut self, line: &str) -> Result<Option<PullProgressSnapshot>, String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }

        let ev: DockerPullEvent = serde_json::from_str(trimmed)
            .map_err(|e| format!("Ligne JSON Docker pull invalide : {}", e))?;

        if let Some(err_msg) = ev
            .error
            .or_else(|| ev.error_detail.and_then(|d| d.message))
        {
            return Err(format!("Erreur Docker pull : {}", err_msg));
        }

        let status = ev.status.unwrap_or_default();
        if status.is_empty() {
            return Ok(None);
        }

        let id = ev.id.unwrap_or_default();
        let cur = ev.progress_detail.as_ref().and_then(|d| d.current);
        let tot = ev.progress_detail.as_ref().and_then(|d| d.total);

        let is_layer_status = matches!(
            status.as_str(),
            "Pulling fs layer"
                | "Waiting"
                | "Downloading"
                | "Verifying Checksum"
                | "Download complete"
                | "Extracting"
                | "Pull complete"
                | "Already exists"
        );

        if !id.is_empty() && is_layer_status {
            let entry = self.layers.entry(id.clone()).or_default();
            entry.status = status.clone();

            match status.as_str() {
                "Downloading" => {
                    if let Some(t) = tot {
                        if t > 0 {
                            entry.download_total = entry.download_total.max(t);
                        }
                    }
                    if let Some(c) = cur {
                        entry.download_current = c.min(entry.download_total.max(c));
                    }
                }
                "Verifying Checksum" | "Download complete" => {
                    if entry.download_total > 0 {
                        entry.download_current = entry.download_total;
                    }
                }
                "Extracting" => {
                    if entry.download_total > 0 {
                        entry.download_current = entry.download_total;
                    }
                    if let Some(t) = tot {
                        if t > 0 {
                            entry.extract_total = entry.extract_total.max(t);
                        }
                    }
                    if let Some(c) = cur {
                        entry.extract_current = c.min(entry.extract_total.max(c));
                    }
                }
                "Pull complete" | "Already exists" => {
                    if entry.download_total > 0 {
                        entry.download_current = entry.download_total;
                    }
                    if entry.extract_total > 0 {
                        entry.extract_current = entry.extract_total;
                    }
                    entry.done = true;
                }
                _ => {}
            }

            let log_key = format!("{}:{}", id, status);
            let log_line = match (status.as_str(), cur, tot) {
                ("Downloading", Some(c), Some(t)) if t > 0 => {
                    let pct = ((c as f64 / t as f64) * 100.0).min(100.0) as u8;
                    format!("{}: Téléchargement ({}%)", id, pct)
                }
                ("Extracting", Some(c), Some(t)) if t > 0 => {
                    let pct = ((c as f64 / t as f64) * 100.0).min(100.0) as u8;
                    format!("{}: Extraction ({}%)", id, pct)
                }
                ("Pull complete", _, _) => format!("{}: Couche prête", id),
                ("Already exists", _, _) => format!("{}: Déjà en cache", id),
                ("Download complete", _, _) => format!("{}: Téléchargement terminé", id),
                ("Verifying Checksum", _, _) => format!("{}: Vérification empreinte", id),
                ("Pulling fs layer", _, _) => format!("{}: Préparation couche", id),
                ("Waiting", _, _) => format!("{}: En attente", id),
                _ => format!("{}: {}", id, status),
            };
            self.push_log(log_key, log_line);
        } else {
            let log_line = if id.is_empty() {
                status.clone()
            } else {
                format!("{}: {}", id, status)
            };
            self.push_log(log_line.clone(), log_line);
        }

        self.stage_detail = match status.as_str() {
            "Downloading" => "Téléchargement des couches Docker...".to_string(),
            "Extracting" => "Extraction des couches Docker...".to_string(),
            "Verifying Checksum" | "Download complete" => {
                "Vérification des empreintes Docker...".to_string()
            }
            "Pull complete" => "Finalisation des couches...".to_string(),
            "Already exists" => "Vérification des couches en cache...".to_string(),
            s if s.starts_with("Status:") => s.to_string(),
            s if s.starts_with("Digest:") => "Image vérifiée sur le registre Forgejo".to_string(),
            s if s.starts_with("Pulling from") => format!("Récupération depuis {}", id),
            _ => {
                if self.stage_detail.is_empty() {
                    status
                } else {
                    self.stage_detail.clone()
                }
            }
        };

        Ok(Some(self.snapshot()))
    }

    fn push_log(&mut self, key: String, line: String) {
        if self.last_log_key.as_deref() == Some(key.as_str()) {
            if let Some(last) = self.logs.last_mut() {
                *last = line;
                return;
            }
        }
        self.last_log_key = Some(key);
        self.logs.push(line);
        if self.logs.len() > MAX_PULL_LOGS {
            let excess = self.logs.len() - MAX_PULL_LOGS;
            self.logs.drain(0..excess);
        }
    }

    pub fn snapshot(&self) -> PullProgressSnapshot {
        let layers_total = self.layers.len();
        let layers_done = self.layers.values().filter(|l| l.done).count();
        let mut bytes_done = 0u64;
        let mut bytes_total = 0u64;

        for l in self.layers.values() {
            if l.download_total > 0 {
                bytes_total = bytes_total.saturating_add(l.download_total);
                bytes_done = bytes_done.saturating_add(l.download_current.min(l.download_total));
            }
        }

        let progress_pct = if layers_total == 0 {
            0
        } else if layers_done == layers_total {
            100
        } else {
            let default_weight = if bytes_total > 0 {
                (bytes_total / layers_total as u64).max(1) as f64
            } else {
                1.0
            };
            let mut weighted_sum = 0.0f64;
            let mut total_weight = 0.0f64;
            for l in self.layers.values() {
                let w = if l.download_total > 0 {
                    l.download_total as f64
                } else {
                    default_weight
                };
                weighted_sum += l.fraction() * w;
                total_weight += w;
            }
            if total_weight > 0.0 {
                ((weighted_sum / total_weight) * 100.0).round().clamp(1.0, 99.0) as u8
            } else {
                0
            }
        };

        PullProgressSnapshot {
            progress_pct,
            layers_done,
            layers_total,
            bytes_done,
            bytes_total,
            stage_detail: self.stage_detail.clone(),
            logs: self.logs.clone(),
        }
    }
}

pub async fn docker_pull_image_streaming<F>(
    socket_path: &str,
    image_ref: &ImageRef,
    auth_header: Option<&str>,
    mut on_progress: F,
) -> Result<PullProgressSnapshot, String>
where
    F: FnMut(PullProgressSnapshot),
{
    let mut stream = tokio::time::timeout(
        Duration::from_secs(10),
        UnixStream::connect(socket_path),
    )
    .await
    .map_err(|_| "Délai dépassé lors de la connexion au socket Docker".to_string())?
    .map_err(|e| format_docker_socket_err(socket_path, &e))?;

    let path = format!(
        "/images/create?fromImage={}&tag={}",
        urlencoding::encode(&image_ref.from_image),
        urlencoding::encode(&image_ref.tag)
    );

    let mut headers: Vec<(&str, &str)> = Vec::new();
    if let Some(auth) = auth_header {
        headers.push(("X-Registry-Auth", auth));
    }

    write_http_request(&mut stream, "POST", &path, None, &headers).await?;

    let mut reader = BufReader::new(stream);
    let hdrs = read_http_response_headers(&mut reader).await?;

    if hdrs.status >= 400 {
        let err_body = read_body_complete(&mut reader, &hdrs).await.unwrap_or_default();
        let err_text = String::from_utf8_lossy(&err_body).trim().to_string();
        return Err(format!(
            "Docker Engine a refusé le téléchargement (HTTP {}) : {}",
            hdrs.status, err_text
        ));
    }

    let mut tracker = PullProgressTracker::new();
    let mut line_buf: Vec<u8> = Vec::new();

    let mut process_buffer = |buf: &mut Vec<u8>, tracker: &mut PullProgressTracker| -> Result<(), String> {
        while let Some(nl_pos) = buf.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = buf.drain(..=nl_pos).collect();
            let line_str = String::from_utf8_lossy(&line_bytes);
            if let Some(snap) = tracker.ingest_json_line(&line_str)? {
                on_progress(snap);
            }
        }
        Ok(())
    };

    if hdrs.chunked {
        let mut saw_terminator = false;
        loop {
            let mut size_line = String::new();
            let n = tokio::time::timeout(
                Duration::from_secs(180),
                reader.read_line(&mut size_line),
            )
            .await
            .map_err(|_| "Délai dépassé pendant le téléchargement de l'image Docker".to_string())?
            .map_err(|e| format!("Erreur lecture flux Docker pull : {}", e))?;

            if n == 0 {
                break;
            }
            let trimmed = size_line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let size_hex = trimmed.split(';').next().unwrap_or("").trim();
            let mut remaining = usize::from_str_radix(size_hex, 16)
                .map_err(|e| format!("Taille chunk Docker pull invalide '{}': {}", size_hex, e))?;
            if remaining == 0 {
                saw_terminator = true;
                break;
            }

            let mut tmp = [0u8; 8192];
            while remaining > 0 {
                let to_read = remaining.min(tmp.len());
                let read = tokio::time::timeout(
                    Duration::from_secs(180),
                    reader.read(&mut tmp[..to_read]),
                )
                .await
                .map_err(|_| "Délai dépassé pendant le téléchargement des couches Docker".to_string())?
                .map_err(|e| format!("Erreur lecture couche Docker : {}", e))?;
                if read == 0 {
                    return Err("Flux Docker pull interrompu prématurément".to_string());
                }
                line_buf.extend_from_slice(&tmp[..read]);
                remaining -= read;
                process_buffer(&mut line_buf, &mut tracker)?;
            }

            // Consume trailing CRLF after chunk payload
            let mut crlf = String::new();
            let _ = reader.read_line(&mut crlf).await;
        }
        if !saw_terminator {
            return Err(
                "Flux Docker pull interrompu prématurément (fin de flux chunked manquante)"
                    .to_string(),
            );
        }
    } else {
        let mut tmp = [0u8; 4096];
        loop {
            let read = tokio::time::timeout(
                Duration::from_secs(180),
                reader.read(&mut tmp),
            )
            .await
            .map_err(|_| "Délai dépassé pendant le téléchargement de l'image Docker".to_string())?
            .map_err(|e| format!("Erreur lecture flux Docker pull : {}", e))?;
            if read == 0 {
                break;
            }
            line_buf.extend_from_slice(&tmp[..read]);
            process_buffer(&mut line_buf, &mut tracker)?;
        }
    }

    if !line_buf.is_empty() {
        let tail = String::from_utf8_lossy(&line_buf);
        if let Some(snap) = tracker.ingest_json_line(&tail)? {
            on_progress(snap);
        }
    }

    let mut final_snap = tracker.snapshot();
    final_snap.progress_pct = 100;
    Ok(final_snap)
}

fn build_registry_auth_header(cfg: &UpdaterConfig, image_ref: &ImageRef) -> Option<String> {
    let token = cfg.registry_token.as_deref()?;
    let user = cfg.registry_user.as_deref().unwrap_or("token");
    let payload = serde_json::json!({
        "username": user,
        "password": token,
        "serveraddress": image_ref.registry,
    });
    Some(base64::engine::general_purpose::STANDARD.encode(payload.to_string().as_bytes()))
}

// ---------------------------------------------------------------------------
// OCI Registry V2 & Forgejo API inspection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct RemoteManifestInfo {
    published: bool,
    digest: Option<String>,
    created: Option<String>,
}

async fn fetch_bearer_token(
    http: &reqwest::Client,
    challenge: &BearerChallenge,
    cfg: &UpdaterConfig,
) -> Result<String, String> {
    let mut url = challenge.realm.clone();
    let mut sep = if url.contains('?') { '&' } else { '?' };
    if let Some(ref svc) = challenge.service {
        url.push(sep);
        url.push_str("service=");
        url.push_str(&urlencoding::encode(svc));
        sep = '&';
    }
    if let Some(ref scope) = challenge.scope {
        url.push(sep);
        url.push_str("scope=");
        url.push_str(&urlencoding::encode(scope));
    }

    let mut req = http.get(&url).timeout(Duration::from_secs(15));
    if let (Some(ref u), Some(ref p)) = (&cfg.registry_user, &cfg.registry_token) {
        req = req.basic_auth(u, Some(p));
    } else if let Some(ref p) = cfg.registry_token {
        req = req.basic_auth("token", Some(p));
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("Échec récupération token OCI ({}) : {}", challenge.realm, e))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Refus d'authentification registre OCI (HTTP {})",
            resp.status().as_u16()
        ));
    }

    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Réponse token OCI invalide : {}", e))?;

    json.get("token")
        .or_else(|| json.get("access_token"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .ok_or_else(|| "Réponse du registre OCI sans champ 'token'".to_string())
}

async fn fetch_remote_manifest_info(
    http: &reqwest::Client,
    image_ref: &ImageRef,
    cfg: &UpdaterConfig,
) -> Result<RemoteManifestInfo, String> {
    let manifest_url = format!(
        "https://{}/v2/{}/manifests/{}",
        image_ref.registry, image_ref.repository, image_ref.tag
    );

    let mut bearer_token: Option<String> = None;

    let first_resp = http
        .get(&manifest_url)
        .header("Accept", OCI_MANIFEST_ACCEPT)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("Registre Forgejo injoignable : {}", e))?;

    let resp = if first_resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        let www_auth = first_resp
            .headers()
            .get(reqwest::header::WWW_AUTHENTICATE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();

        if let Some(challenge) = parse_www_authenticate_bearer(&www_auth) {
            let tok = fetch_bearer_token(http, &challenge, cfg).await?;
            bearer_token = Some(tok.clone());
            http.get(&manifest_url)
                .header("Accept", OCI_MANIFEST_ACCEPT)
                .bearer_auth(&tok)
                .timeout(Duration::from_secs(15))
                .send()
                .await
                .map_err(|e| format!("Échec requête manifest Forgejo : {}", e))?
        } else if let (Some(ref u), Some(ref p)) = (&cfg.registry_user, &cfg.registry_token) {
            http.get(&manifest_url)
                .header("Accept", OCI_MANIFEST_ACCEPT)
                .basic_auth(u, Some(p))
                .timeout(Duration::from_secs(15))
                .send()
                .await
                .map_err(|e| format!("Échec requête manifest Forgejo : {}", e))?
        } else {
            return Err(
                "Authentification requise par le registre OCI (définissez UPDATE_REGISTRY_USER / UPDATE_REGISTRY_TOKEN)"
                    .to_string(),
            );
        }
    } else {
        first_resp
    };

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(RemoteManifestInfo {
            published: false,
            digest: None,
            created: None,
        });
    }

    if !resp.status().is_success() {
        return Err(format!(
            "Erreur registre Forgejo (HTTP {}) lors de la vérification du manifest",
            resp.status().as_u16()
        ));
    }

    let header_digest = resp
        .headers()
        .get("Docker-Content-Digest")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let body_bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Erreur lecture manifest Forgejo : {}", e))?;

    let digest = header_digest.unwrap_or_else(|| {
        let hash = Sha256::digest(&body_bytes);
        format!("sha256:{}", hex::encode(hash))
    });

    // Best-effort extraction of image creation date from OCI config blob
    let created = fetch_remote_image_created(
        http,
        image_ref,
        &body_bytes,
        bearer_token.as_deref(),
        cfg,
    )
    .await;

    Ok(RemoteManifestInfo {
        published: true,
        digest: Some(digest),
        created,
    })
}

async fn fetch_remote_image_created(
    http: &reqwest::Client,
    image_ref: &ImageRef,
    manifest_bytes: &[u8],
    bearer_token: Option<&str>,
    cfg: &UpdaterConfig,
) -> Option<String> {
    let manifest_json: serde_json::Value = serde_json::from_slice(manifest_bytes).ok()?;

    // Direct single-arch manifest: has config.digest
    let config_digest = if let Some(d) = manifest_json
        .pointer("/config/digest")
        .and_then(|v| v.as_str())
    {
        Some(d.to_string())
    } else if let Some(manifests) = manifest_json.get("manifests").and_then(|v| v.as_array()) {
        // Multi-arch OCI index / manifest list: pick current arch (linux/amd64 or linux/arm64)
        let target_arch = match std::env::consts::ARCH {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            other => other,
        };
        let sub_digest = manifests
            .iter()
            .find(|m| {
                m.pointer("/platform/os").and_then(|v| v.as_str()) == Some("linux")
                    && m.pointer("/platform/architecture").and_then(|v| v.as_str())
                        == Some(target_arch)
            })
            .or_else(|| {
                manifests.iter().find(|m| {
                    m.pointer("/platform/os").and_then(|v| v.as_str()) == Some("linux")
                })
            })
            .or_else(|| manifests.first())
            .and_then(|m| m.get("digest").and_then(|v| v.as_str()))?;

        let sub_url = format!(
            "https://{}/v2/{}/manifests/{}",
            image_ref.registry, image_ref.repository, sub_digest
        );
        let mut req = http
            .get(&sub_url)
            .header("Accept", OCI_MANIFEST_ACCEPT)
            .timeout(Duration::from_secs(10));
        if let Some(tok) = bearer_token {
            req = req.bearer_auth(tok);
        } else if let (Some(ref u), Some(ref p)) = (&cfg.registry_user, &cfg.registry_token) {
            req = req.basic_auth(u, Some(p));
        }
        let sub_resp = req.send().await.ok()?;
        if !sub_resp.status().is_success() {
            return None;
        }
        let sub_json: serde_json::Value = sub_resp.json().await.ok()?;
        sub_json
            .pointer("/config/digest")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    } else {
        None
    }?;

    let blob_url = format!(
        "https://{}/v2/{}/blobs/{}",
        image_ref.registry, image_ref.repository, config_digest
    );
    let mut req = http.get(&blob_url).timeout(Duration::from_secs(10));
    if let Some(tok) = bearer_token {
        req = req.bearer_auth(tok);
    } else if let (Some(ref u), Some(ref p)) = (&cfg.registry_user, &cfg.registry_token) {
        req = req.basic_auth(u, Some(p));
    }
    let blob_resp = req.send().await.ok()?;
    if !blob_resp.status().is_success() {
        return None;
    }
    let blob_json: serde_json::Value = blob_resp.json().await.ok()?;
    blob_json
        .get("created")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

#[derive(Debug, Clone)]
struct ForgejoCommitInfo {
    sha: String,
    message: String,
    date: Option<String>,
}

async fn fetch_latest_forgejo_commit(
    http: &reqwest::Client,
    cfg: &UpdaterConfig,
) -> Option<ForgejoCommitInfo> {
    let url = format!("{}/commits?limit=3", cfg.forgejo_api);
    let mut req = http.get(&url).timeout(Duration::from_secs(10));
    if let Some(ref tok) = cfg.registry_token {
        req = req.header("Authorization", format!("token {}", tok));
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let arr: Vec<serde_json::Value> = resp.json().await.ok()?;
    let first = arr.first()?;
    let full_sha = first.get("sha").and_then(|v| v.as_str())?;
    let short_sha: String = full_sha.chars().take(7).collect();
    let raw_msg = first
        .pointer("/commit/message")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let message = raw_msg
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let date = first
        .pointer("/commit/committer/date")
        .or_else(|| first.pointer("/commit/author/date"))
        .or_else(|| first.get("created"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    Some(ForgejoCommitInfo {
        sha: short_sha,
        message,
        date,
    })
}

#[derive(Debug, Clone)]
struct LocalImageInfo {
    repo_digests: Vec<String>,
    image_id: Option<String>,
    created: Option<String>,
}

async fn find_self_container(cfg: &UpdaterConfig) -> Result<serde_json::Value, String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(hostname) = env_non_empty("HOSTNAME") {
        candidates.push(hostname);
    }
    if !candidates.iter().any(|c| c == &cfg.container_name) {
        candidates.push(cfg.container_name.clone());
    }

    let mut last_err = String::new();
    for cand in &candidates {
        let path = format!("/containers/{}/json", urlencoding::encode(cand));
        match docker_request(&cfg.docker_socket, "GET", &path, None, &[]).await {
            Ok((200, body)) => {
                let json: serde_json::Value = serde_json::from_str(&body)
                    .map_err(|e| format!("JSON conteneur Docker invalide : {}", e))?;
                return Ok(json);
            }
            Ok((status, body)) => {
                last_err = format!("Conteneur '{}' introuvable (HTTP {}): {}", cand, status, body.trim());
            }
            Err(e) => {
                last_err = e;
            }
        }
    }

    Err(format!(
        "Impossible d'identifier le conteneur courant ({}) : {}",
        candidates.join(", "),
        last_err
    ))
}

async fn inspect_local_image(cfg: &UpdaterConfig) -> Option<LocalImageInfo> {
    let container_json = find_self_container(cfg).await.ok()?;
    let image_id = container_json.get("Image").and_then(|v| v.as_str())?;
    let path = format!("/images/{}/json", urlencoding::encode(image_id));
    let (status, body) = docker_request(&cfg.docker_socket, "GET", &path, None, &[])
        .await
        .ok()?;
    if status != 200 {
        return None;
    }
    let img_json: serde_json::Value = serde_json::from_str(&body).ok()?;
    let repo_digests = img_json
        .get("RepoDigests")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let id = img_json
        .get("Id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let created = img_json
        .get("Created")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    Some(LocalImageInfo {
        repo_digests,
        image_id: id,
        created,
    })
}

fn extract_digest_from_repo_digest(rd: &str) -> Option<String> {
    rd.split_once('@')
        .map(|(_, d)| d.trim().to_string())
        .filter(|d| d.starts_with("sha256:"))
}

fn compute_update_available(
    remote_digest: Option<&str>,
    registry_image_published: bool,
    local_repo_digests: &[String],
    local_created: Option<&str>,
    remote_created: Option<&str>,
    last_applied_digest: Option<&str>,
) -> bool {
    if !registry_image_published {
        return false;
    }
    let Some(rd) = remote_digest.filter(|d| d.starts_with("sha256:")) else {
        return false;
    };

    // If local container already runs this exact digest, we're up to date
    if local_repo_digests
        .iter()
        .any(|d| d == rd || d.ends_with(&format!("@{}", rd)))
    {
        return false;
    }

    // If local container was pulled from a registry (has RepoDigests) and none match -> update available!
    if !local_repo_digests.is_empty() {
        return true;
    }

    // Locally built container (no RepoDigests) or Docker socket unavailable:
    // If we already applied this exact digest previously -> up to date
    if last_applied_digest.map(|s| s.trim()) == Some(rd) {
        return false;
    }

    // Compare remote creation date vs local creation / build timestamp when both are parseable RFC3339
    if let (Some(rc), Some(lc)) = (remote_created, local_created) {
        if let (Ok(remote_dt), Ok(local_dt)) = (
            DateTime::parse_from_rfc3339(rc),
            DateTime::parse_from_rfc3339(lc),
        ) {
            return remote_dt.with_timezone(&Utc) > local_dt.with_timezone(&Utc);
        }
    }

    // No reliable timestamps available, and digest differs from last applied -> signal update
    true
}

// ---------------------------------------------------------------------------
// Core update check
// ---------------------------------------------------------------------------

pub async fn check_for_updates(state: Arc<AppState>) -> UpdateState {
    let shared = get_shared_state();
    {
        let st = shared.read().await;
        if st.status == "pulling" || st.status == "restarting" {
            return st.clone();
        }
    }

    let cfg = UpdaterConfig::from_env();
    {
        let mut st = shared.write().await;
        st.status = "checking".to_string();
        st.image = cfg.image.clone();
        st.check_interval_secs = cfg.check_interval_secs;
        st.stage_detail = "Vérification sur le registre Forgejo...".to_string();
        st.error = None;
    }

    // 1. Check Docker socket availability
    let docker_check = check_docker_socket(&cfg.docker_socket).await;
    let (docker_available, docker_error) = match docker_check {
        Ok(()) => (true, None),
        Err(e) => (false, Some(e)),
    };

    // 2. Inspect local container image (best-effort)
    let local_info = if docker_available {
        inspect_local_image(&cfg).await
    } else {
        None
    };

    // 3. Parse image reference & query Forgejo OCI Registry V2
    let image_ref_res = parse_image_ref(&cfg.image);
    let (manifest_res, commit_info) = match &image_ref_res {
        Ok(img_ref) => tokio::join!(
            fetch_remote_manifest_info(&state.http, img_ref, &cfg),
            fetch_latest_forgejo_commit(&state.http, &cfg),
        ),
        Err(e) => (
            Err(e.clone()),
            fetch_latest_forgejo_commit(&state.http, &cfg).await,
        ),
    };

    // Pick local digest & creation time
    let from_image_prefix = image_ref_res
        .as_ref()
        .map(|r| r.from_image.as_str())
        .unwrap_or("");
    let local_repo_digests = local_info
        .as_ref()
        .map(|i| i.repo_digests.clone())
        .unwrap_or_default();

    let current_digest = local_repo_digests
        .iter()
        .find(|d| !from_image_prefix.is_empty() && d.starts_with(from_image_prefix))
        .and_then(|d| extract_digest_from_repo_digest(d))
        .or_else(|| {
            local_repo_digests
                .iter()
                .find_map(|d| extract_digest_from_repo_digest(d))
        })
        .or_else(|| local_info.as_ref().and_then(|i| i.image_id.clone()));

    let current_created = local_info
        .as_ref()
        .and_then(|i| i.created.clone())
        .or_else(|| {
            if cfg.current_build_time.is_empty() {
                None
            } else {
                Some(cfg.current_build_time.clone())
            }
        });

    let last_applied_digest = std::fs::read_to_string(state.config.data_dir.join("last_applied_digest"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let now_rfc3339 = Utc::now().to_rfc3339();

    let mut st = shared.write().await;
    // Do not clobber if an apply started concurrently
    if st.status == "pulling" || st.status == "restarting" {
        return st.clone();
    }

    st.docker_available = docker_available;
    st.docker_error = docker_error;
    st.current_version = cfg.current_version.clone();
    st.current_git_sha = cfg.current_git_sha.clone();
    st.current_digest = current_digest;
    st.current_created = current_created.clone();
    st.last_checked_at = Some(now_rfc3339);

    if let Some(c) = commit_info {
        st.latest_commit_sha = Some(c.sha);
        st.latest_commit_message = Some(c.message);
        st.latest_commit_date = c.date;
    }

    match manifest_res {
        Ok(info) => {
            st.registry_image_published = info.published;
            st.remote_digest = info.digest.clone();
            st.remote_created = info.created.clone();
            st.update_available = compute_update_available(
                info.digest.as_deref(),
                info.published,
                &local_repo_digests,
                current_created.as_deref(),
                info.created.as_deref(),
                last_applied_digest.as_deref(),
            );
            st.status = "idle".to_string();
            st.error = None;
            st.stage_detail = if !info.published {
                "Aucune image Docker encore publiée sur le registre Forgejo".to_string()
            } else if st.update_available {
                "Nouvelle image Docker disponible sur Forgejo".to_string()
            } else {
                "RomVault est à jour".to_string()
            };
        }
        Err(e) => {
            warn!("Docker update check warning: {}", e);
            st.update_available = false;
            st.status = "idle".to_string();
            st.stage_detail = e;
        }
    }

    st.clone()
}

// ---------------------------------------------------------------------------
// Container recreation payload builder & self-update helper
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtraNetworkAttachment {
    pub name: String,
    #[serde(default)]
    pub endpoint_config: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingUpdatePlan {
    pub old_container_id: String,
    pub container_name: String,
    pub new_image: String,
    pub remote_digest: Option<String>,
    pub create_payload: serde_json::Value,
    #[serde(default)]
    pub extra_networks: Vec<ExtraNetworkAttachment>,
}

fn build_endpoint_config(
    net_val: &serde_json::Value,
    old_id: &str,
) -> serde_json::Map<String, serde_json::Value> {
    let mut ep = serde_json::Map::new();
    if let Some(ipam) = net_val.get("IPAMConfig").filter(|v| !v.is_null()) {
        ep.insert("IPAMConfig".to_string(), ipam.clone());
    }
    if let Some(links) = net_val.get("Links").filter(|v| !v.is_null()) {
        ep.insert("Links".to_string(), links.clone());
    }
    if let Some(aliases) = net_val.get("Aliases").and_then(|v| v.as_array()) {
        let filtered: Vec<serde_json::Value> = aliases
            .iter()
            .filter(|a| {
                a.as_str()
                    .map(|s| old_id.is_empty() || !old_id.starts_with(s))
                    .unwrap_or(false)
            })
            .cloned()
            .collect();
        if !filtered.is_empty() {
            ep.insert("Aliases".to_string(), serde_json::Value::Array(filtered));
        }
    }
    ep
}

/// Builds a Docker Engine `POST /containers/create` JSON payload preserving the container's
/// `Env`, `ExposedPorts`, `Labels`, `User`, `WorkingDir`, `HostConfig` (`Binds`, `PortBindings`,
/// `GroupAdd`, `RestartPolicy`, `NetworkMode`, ...), and `NetworkingConfig`, while replacing
/// `Image` with `new_image`.
pub fn build_recreate_payload(
    container_json: &serde_json::Value,
    new_image: &str,
) -> Result<(serde_json::Value, Vec<ExtraNetworkAttachment>), String> {
    let old_id = container_json
        .get("Id")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let config_obj = container_json
        .get("Config")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "Champ 'Config' manquant dans l'inspection du conteneur Docker".to_string())?;

    let mut payload = config_obj.clone();
    payload.insert(
        "Image".to_string(),
        serde_json::Value::String(new_image.to_string()),
    );

    // Strip image build metadata env vars so the recreated container inherits the new image's values
    if let Some(env_arr) = payload.get_mut("Env").and_then(|v| v.as_array_mut()) {
        env_arr.retain(|entry| {
            let Some(s) = entry.as_str() else {
                return true;
            };
            !s.starts_with("ROMVAULT_VERSION=")
                && !s.starts_with("ROMVAULT_GIT_SHA=")
                && !s.starts_with("ROMVAULT_BUILD_TIME=")
        });
    }

    // If Hostname is Docker's auto-generated short container ID, drop it so the new container gets its own ID
    if let Some(hostname) = payload.get("Hostname").and_then(|v| v.as_str()) {
        if !hostname.is_empty() && !old_id.is_empty() && old_id.starts_with(hostname) {
            payload.remove("Hostname");
        }
    }

    // Preserve HostConfig verbatim (Binds, PortBindings, RestartPolicy, GroupAdd, NetworkMode, etc.)
    let network_mode = container_json
        .pointer("/HostConfig/NetworkMode")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    if let Some(hc) = container_json.get("HostConfig") {
        payload.insert("HostConfig".to_string(), hc.clone());
    }

    // Preserve attached networks cleanly (filtering ephemeral IP/MAC/old-ID aliases)
    let mut extra_networks: Vec<ExtraNetworkAttachment> = Vec::new();
    if let Some(nets) = container_json
        .pointer("/NetworkSettings/Networks")
        .and_then(|v| v.as_object())
    {
        if !nets.is_empty() {
            let primary_key = if !network_mode.is_empty() && nets.contains_key(&network_mode) {
                network_mode.clone()
            } else {
                nets.keys().next().cloned().unwrap_or_default()
            };

            let mut endpoints = serde_json::Map::new();
            for (net_name, net_val) in nets {
                let ep = build_endpoint_config(net_val, old_id);
                if net_name == &primary_key {
                    endpoints.insert(net_name.clone(), serde_json::Value::Object(ep));
                } else {
                    extra_networks.push(ExtraNetworkAttachment {
                        name: net_name.clone(),
                        endpoint_config: serde_json::Value::Object(ep),
                    });
                }
            }

            if !endpoints.is_empty() {
                payload.insert(
                    "NetworkingConfig".to_string(),
                    serde_json::json!({ "EndpointsConfig": endpoints }),
                );
            }
        }
    }

    Ok((serde_json::Value::Object(payload), extra_networks))
}

fn find_host_mount_source(container_json: &serde_json::Value, dest_path: &str) -> Option<String> {
    let dest_clean = dest_path.trim_end_matches('/');
    let mounts = container_json.get("Mounts")?.as_array()?;
    for m in mounts {
        let m_dest = m
            .get("Destination")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim_end_matches('/');
        if m_dest == dest_clean {
            let m_type = m.get("Type").and_then(|v| v.as_str()).unwrap_or("");
            if m_type == "volume" {
                if let Some(vol_name) = m
                    .get("Name")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    return Some(vol_name.to_string());
                }
            }
            if let Some(src) = m
                .get("Source")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                return Some(src.to_string());
            }
        }
    }
    None
}

async fn run_apply_update_task(state: Arc<AppState>, cfg: UpdaterConfig) {
    let shared = get_shared_state();
    let image_ref = match parse_image_ref(&cfg.image) {
        Ok(r) => r,
        Err(e) => {
            set_update_error(&shared, e).await;
            return;
        }
    };

    let auth_header = build_registry_auth_header(&cfg, &image_ref);

    // Phase 1: Pull image with live progress streaming
    info!("Starting Docker image pull: {}", cfg.image);
    let shared_for_cb = shared.clone();
    let pull_res = docker_pull_image_streaming(
        &cfg.docker_socket,
        &image_ref,
        auth_header.as_deref(),
        |snap| {
            if let Ok(mut st) = shared_for_cb.try_write() {
                st.pull_progress_pct = snap.progress_pct;
                st.pull_layers_done = snap.layers_done;
                st.pull_layers_total = snap.layers_total;
                st.pull_bytes_done = snap.bytes_done;
                st.pull_bytes_total = snap.bytes_total;
                if !snap.stage_detail.is_empty() {
                    st.stage_detail = snap.stage_detail;
                }
                st.pull_logs = snap.logs;
            }
        },
    )
    .await;

    let final_snap = match pull_res {
        Ok(s) => s,
        Err(e) => {
            error!("Docker image pull failed: {}", e);
            set_update_error(&shared, e).await;
            return;
        }
    };

    {
        let mut st = shared.write().await;
        st.status = "restarting".to_string();
        st.pull_progress_pct = 100;
        st.pull_layers_done = final_snap.layers_done;
        st.pull_layers_total = final_snap.layers_total;
        st.pull_bytes_done = final_snap.bytes_done;
        st.pull_bytes_total = final_snap.bytes_total;
        st.pull_logs = final_snap.logs;
        st.stage_detail = "Préparation du redémarrage du conteneur Docker...".to_string();
    }

    // Phase 2: Inspect current container & build recreation plan
    let container_json = match find_self_container(&cfg).await {
        Ok(j) => j,
        Err(e) => {
            error!("Self-container inspection failed: {}", e);
            set_update_error(&shared, e).await;
            return;
        }
    };

    let old_container_id = match container_json.get("Id").and_then(|v| v.as_str()) {
        Some(id) if !id.is_empty() => id.to_string(),
        _ => {
            set_update_error(
                &shared,
                "ID du conteneur courant introuvable dans la réponse Docker".to_string(),
            )
            .await;
            return;
        }
    };

    let container_name = container_json
        .get("Name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim_start_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| cfg.container_name.clone());

    let (create_payload, extra_networks) = match build_recreate_payload(&container_json, &cfg.image)
    {
        Ok(v) => v,
        Err(e) => {
            set_update_error(&shared, e).await;
            return;
        }
    };

    let data_dir_str = state.config.data_dir.to_string_lossy().to_string();
    let Some(host_data_src) = find_host_mount_source(&container_json, &data_dir_str) else {
        set_update_error(
            &shared,
            format!(
                "Impossible de déterminer le montage hôte pour '{}' afin de lancer l'assistant de mise à jour",
                data_dir_str
            ),
        )
        .await;
        return;
    };
    let host_docker_sock = find_host_mount_source(&container_json, &cfg.docker_socket)
        .unwrap_or_else(|| cfg.docker_socket.clone());

    let remote_digest = {
        let st = shared.read().await;
        st.remote_digest.clone()
    };

    let plan = PendingUpdatePlan {
        old_container_id,
        container_name,
        new_image: cfg.image.clone(),
        remote_digest,
        create_payload,
        extra_networks,
    };

    let pending_path = state.config.data_dir.join("pending_update.json");
    let plan_bytes = match serde_json::to_vec_pretty(&plan) {
        Ok(b) => b,
        Err(e) => {
            set_update_error(&shared, format!("Sérialisation du plan de mise à jour : {}", e))
                .await;
            return;
        }
    };
    if let Err(e) = std::fs::write(&pending_path, plan_bytes) {
        set_update_error(
            &shared,
            format!("Impossible d'écrire {} : {}", pending_path.display(), e),
        )
        .await;
        return;
    }

    // Phase 3: Launch detached self-update helper container using the newly pulled image
    let ts = Utc::now().timestamp();
    let helper_name = format!("romvault-updater-{}", ts);

    let mut helper_host_config = serde_json::json!({
        "Binds": [
            format!("{}:/var/run/docker.sock", host_docker_sock),
            format!("{}:/data", host_data_src),
        ],
        "AutoRemove": true,
    });
    if let Some(group_add) = container_json
        .pointer("/HostConfig/GroupAdd")
        .filter(|v| v.as_array().map_or(false, |a| !a.is_empty()))
    {
        helper_host_config["GroupAdd"] = group_add.clone();
    }

    let mut helper_payload = serde_json::json!({
        "Image": cfg.image,
        "Cmd": ["/app/romvault", "--self-update-helper"],
        "Env": [
            "DATA_DIR=/data",
            "DOCKER_SOCKET=/var/run/docker.sock",
            "RUST_LOG=romvault=info"
        ],
        "HostConfig": helper_host_config,
    });
    if let Some(user) = container_json
        .pointer("/Config/User")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        helper_payload["User"] = serde_json::Value::String(user.to_string());
    }

    let create_path = format!("/containers/create?name={}", urlencoding::encode(&helper_name));
    let create_body = helper_payload.to_string();
    let helper_id = match docker_request(
        &cfg.docker_socket,
        "POST",
        &create_path,
        Some(&create_body),
        &[],
    )
    .await
    {
        Ok((201, body)) | Ok((200, body)) => {
            match serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("Id").and_then(|id| id.as_str()).map(|s| s.to_string()))
            {
                Some(id) => id,
                None => {
                    let _ = std::fs::remove_file(&pending_path);
                    set_update_error(
                        &shared,
                        format!("Réponse création assistant Docker invalide : {}", body.trim()),
                    )
                    .await;
                    return;
                }
            }
        }
        Ok((status, body)) => {
            let _ = std::fs::remove_file(&pending_path);
            set_update_error(
                &shared,
                format!(
                    "Échec création du conteneur assistant (HTTP {}) : {}",
                    status,
                    body.trim()
                ),
            )
            .await;
            return;
        }
        Err(e) => {
            let _ = std::fs::remove_file(&pending_path);
            set_update_error(&shared, e).await;
            return;
        }
    };

    let start_path = format!("/containers/{}/start", urlencoding::encode(&helper_id));
    match docker_request(&cfg.docker_socket, "POST", &start_path, None, &[]).await {
        Ok((204, _)) | Ok((200, _)) | Ok((304, _)) => {
            info!(
                "Self-update helper container '{}' ({}) started; awaiting container swap",
                helper_name, helper_id
            );
            let mut st = shared.write().await;
            st.status = "restarting".to_string();
            st.stage_detail = "Redémarrage du conteneur Docker en cours...".to_string();
        }
        Ok((status, body)) => {
            let _ = std::fs::remove_file(&pending_path);
            let _ = docker_request(
                &cfg.docker_socket,
                "DELETE",
                &format!("/containers/{}?force=true", urlencoding::encode(&helper_id)),
                None,
                &[],
            )
            .await;
            set_update_error(
                &shared,
                format!(
                    "Échec démarrage de l'assistant de mise à jour (HTTP {}) : {}",
                    status,
                    body.trim()
                ),
            )
            .await;
        }
        Err(e) => {
            let _ = std::fs::remove_file(&pending_path);
            set_update_error(&shared, e).await;
        }
    }
}

async fn set_update_error(shared: &Arc<RwLock<UpdateState>>, message: String) {
    let mut st = shared.write().await;
    st.status = "error".to_string();
    st.error = Some(message);
    st.stage_detail = "Échec de la mise à jour Docker".to_string();
}

/// Executed when RomVault is invoked with `--self-update-helper` inside the temporary updater container.
pub async fn run_self_update_helper() -> Result<(), String> {
    let data_dir = PathBuf::from(env_non_empty("DATA_DIR").unwrap_or_else(|| "/data".to_string()));
    let docker_socket =
        env_non_empty("DOCKER_SOCKET").unwrap_or_else(|| DEFAULT_DOCKER_SOCKET.to_string());
    let pending_path = data_dir.join("pending_update.json");

    info!(
        "RomVault self-update helper started (data_dir={}, socket={})",
        data_dir.display(),
        docker_socket
    );

    let raw = std::fs::read_to_string(&pending_path)
        .map_err(|e| format!("Impossible de lire {} : {}", pending_path.display(), e))?;
    let plan: PendingUpdatePlan = serde_json::from_str(&raw)
        .map_err(|e| format!("Plan de mise à jour JSON invalide : {}", e))?;

    // Give the old container 1.5s to flush any pending HTTP polling responses to the browser
    tokio::time::sleep(Duration::from_millis(1500)).await;

    // 1. Stop old container gracefully
    info!("Stopping old container {}...", plan.old_container_id);
    let stop_path = format!(
        "/containers/{}/stop?t=15",
        urlencoding::encode(&plan.old_container_id)
    );
    let (stop_status, stop_body) =
        match docker_request(&docker_socket, "POST", &stop_path, None, &[]).await {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("Échec requête arrêt ancien conteneur : {}", e);
                let _ = std::fs::write(data_dir.join("last_update_error.txt"), &msg);
                let _ = std::fs::remove_file(&pending_path);
                return Err(msg);
            }
        };
    if stop_status != 204 && stop_status != 304 && stop_status != 200 {
        let msg = format!(
            "Échec arrêt ancien conteneur (HTTP {}) : {}",
            stop_status,
            stop_body.trim()
        );
        let _ = std::fs::write(data_dir.join("last_update_error.txt"), &msg);
        let _ = std::fs::remove_file(&pending_path);
        return Err(msg);
    }

    // 2. Rename old container to backup
    let backup_name = format!("{}-backup-{}", plan.container_name, Utc::now().timestamp());
    info!("Renaming old container to '{}'...", backup_name);
    let rename_path = format!(
        "/containers/{}/rename?name={}",
        urlencoding::encode(&plan.old_container_id),
        urlencoding::encode(&backup_name)
    );
    let (ren_status, ren_body) = docker_request(&docker_socket, "POST", &rename_path, None, &[]).await?;
    if ren_status != 204 && ren_status != 200 {
        // Attempt to restart old container before failing
        let _ = docker_request(
            &docker_socket,
            "POST",
            &format!("/containers/{}/start", urlencoding::encode(&plan.old_container_id)),
            None,
            &[],
        )
        .await;
        let msg = format!(
            "Impossible de renommer l'ancien conteneur en '{}' (HTTP {}) : {}",
            backup_name,
            ren_status,
            ren_body.trim()
        );
        let _ = std::fs::write(data_dir.join("last_update_error.txt"), &msg);
        let _ = std::fs::remove_file(&pending_path);
        return Err(msg);
    }

    // Helper closure for automatic rollback
    let rollback = |new_id: Option<String>, reason: String| {
        let docker_socket = docker_socket.clone();
        let data_dir = data_dir.clone();
        let pending_path = pending_path.clone();
        let old_id = plan.old_container_id.clone();
        let container_name = plan.container_name.clone();
        async move {
            error!("Update failed ({}); initiating automatic rollback!", reason);
            if let Some(nid) = new_id {
                let _ = docker_request(
                    &docker_socket,
                    "DELETE",
                    &format!("/containers/{}?force=true", urlencoding::encode(&nid)),
                    None,
                    &[],
                )
                .await;
            }
            let _ = docker_request(
                &docker_socket,
                "POST",
                &format!(
                    "/containers/{}/rename?name={}",
                    urlencoding::encode(&old_id),
                    urlencoding::encode(&container_name)
                ),
                None,
                &[],
            )
            .await;
            let _ = docker_request(
                &docker_socket,
                "POST",
                &format!("/containers/{}/start", urlencoding::encode(&old_id)),
                None,
                &[],
            )
            .await;
            let _ = std::fs::write(
                data_dir.join("last_update_error.txt"),
                format!("Rollback automatique effectué : {}", reason),
            );
            let _ = std::fs::remove_file(&pending_path);
            Err(reason)
        }
    };

    // 3. Create new container with original config and new image
    info!("Creating new container '{}' with image '{}'...", plan.container_name, plan.new_image);
    let create_path = format!(
        "/containers/create?name={}",
        urlencoding::encode(&plan.container_name)
    );
    let create_body = plan.create_payload.to_string();
    let new_id = match docker_request(&docker_socket, "POST", &create_path, Some(&create_body), &[]).await {
        Ok((201, body)) | Ok((200, body)) => {
            match serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("Id").and_then(|id| id.as_str()).map(|s| s.to_string()))
            {
                Some(id) => id,
                None => {
                    return rollback(
                        None,
                        format!("Réponse création nouveau conteneur invalide : {}", body.trim()),
                    )
                    .await;
                }
            }
        }
        Ok((status, body)) => {
            return rollback(
                None,
                format!(
                    "Échec création du nouveau conteneur (HTTP {}) : {}",
                    status,
                    body.trim()
                ),
            )
            .await;
        }
        Err(e) => {
            return rollback(None, e).await;
        }
    };

    // Re-attach any additional networks if the original container belonged to multiple networks
    for net in &plan.extra_networks {
        let conn_path = format!("/networks/{}/connect", urlencoding::encode(&net.name));
        let mut body = serde_json::json!({ "Container": new_id });
        if net
            .endpoint_config
            .as_object()
            .map_or(false, |m| !m.is_empty())
        {
            body["EndpointConfig"] = net.endpoint_config.clone();
        }
        let conn_body = body.to_string();
        if let Err(e) = docker_request(&docker_socket, "POST", &conn_path, Some(&conn_body), &[]).await {
            warn!("Could not attach extra network '{}': {}", net.name, e);
        }
    }

    // 4. Start new container
    info!("Starting new container {}...", new_id);
    let start_path = format!("/containers/{}/start", urlencoding::encode(&new_id));
    match docker_request(&docker_socket, "POST", &start_path, None, &[]).await {
        Ok((204, _)) | Ok((200, _)) | Ok((304, _)) => {}
        Ok((status, body)) => {
            return rollback(
                Some(new_id),
                format!(
                    "Échec démarrage du nouveau conteneur (HTTP {}) : {}",
                    status,
                    body.trim()
                ),
            )
            .await;
        }
        Err(e) => {
            return rollback(Some(new_id), e).await;
        }
    }

    // 5. Verify new container is Running and stable for 3 consecutive seconds (up to 12s window)
    let mut consecutive_running = 0u8;
    let mut last_state_desc = String::from("état inconnu");
    let inspect_path = format!("/containers/{}/json", urlencoding::encode(&new_id));

    for _ in 0..12 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        match docker_request(&docker_socket, "GET", &inspect_path, None, &[]).await {
            Ok((200, body)) => {
                if let Ok(j) = serde_json::from_str::<serde_json::Value>(&body) {
                    let running = j
                        .pointer("/State/Running")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let restarting = j
                        .pointer("/State/Restarting")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let status_str = j
                        .pointer("/State/Status")
                        .and_then(|v| v.as_str())
                        .unwrap_or("unknown");
                    let exit_code = j
                        .pointer("/State/ExitCode")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    let restart_count = j
                        .get("RestartCount")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);

                    last_state_desc = format!(
                        "status={}, exit_code={}, restarts={}",
                        status_str, exit_code, restart_count
                    );

                    if running && !restarting && restart_count == 0 {
                        consecutive_running += 1;
                        if consecutive_running >= 3 {
                            break;
                        }
                    } else {
                        consecutive_running = 0;
                        if status_str == "exited" || status_str == "dead" || restart_count > 0 {
                            return rollback(
                                Some(new_id),
                                format!(
                                    "Le nouveau conteneur s'est arrêté immédiatement ({})",
                                    last_state_desc
                                ),
                            )
                            .await;
                        }
                    }
                }
            }
            Err(e) => {
                consecutive_running = 0;
                last_state_desc = e;
            }
            Ok((st, _)) => {
                consecutive_running = 0;
                last_state_desc = format!("HTTP {}", st);
            }
        }
    }

    if consecutive_running < 3 {
        return rollback(
            Some(new_id),
            format!(
                "Le nouveau conteneur n'est pas resté stable après 12 s ({})",
                last_state_desc
            ),
        )
        .await;
    }

    // 6. Success: record applied digest, clean up pending file & remove backup container
    if let Some(ref digest) = plan.remote_digest {
        let _ = std::fs::write(data_dir.join("last_applied_digest"), digest);
    }
    let _ = std::fs::remove_file(&pending_path);
    let _ = std::fs::remove_file(data_dir.join("last_update_error.txt"));

    info!("New container is healthy! Removing backup container '{}'...", backup_name);
    let _ = docker_request(
        &docker_socket,
        "DELETE",
        &format!("/containers/{}?force=true", urlencoding::encode(&plan.old_container_id)),
        None,
        &[],
    )
    .await;

    info!("Docker self-update completed successfully!");
    Ok(())
}

// ---------------------------------------------------------------------------
// Axum HTTP handlers (AdminUser only)
// ---------------------------------------------------------------------------

pub async fn get_update_status(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let shared = get_shared_state();
    let needs_recovery_check = {
        let st = shared.read().await;
        st.status == "restarting"
    };
    if needs_recovery_check {
        let err_file = state.config.data_dir.join("last_update_error.txt");
        let file_err = std::fs::read_to_string(&err_file)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut st = shared.write().await;
        if st.status == "restarting" {
            if let Some(err_msg) = file_err {
                let _ = std::fs::remove_file(&err_file);
                st.status = "error".to_string();
                st.error = Some(err_msg);
                st.stage_detail = "Échec de la mise à jour Docker".to_string();
            } else if let Some(ref started_at) = st.started_at {
                if let Ok(started_dt) = chrono::DateTime::parse_from_rfc3339(started_at) {
                    let elapsed = Utc::now().signed_duration_since(started_dt.with_timezone(&Utc));
                    if elapsed.num_seconds() > 120 {
                        st.status = "error".to_string();
                        st.error = Some(
                            "Le redémarrage du conteneur Docker n'a pas abouti après 120 s"
                                .to_string(),
                        );
                        st.stage_detail = "Échec de la mise à jour Docker".to_string();
                    }
                }
            }
        }
        return Json(st.clone()).into_response();
    }
    let st = shared.read().await.clone();
    Json(st).into_response()
}

pub async fn check_update_handler(
    _admin: AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let st = check_for_updates(state).await;
    Json(st).into_response()
}

pub async fn apply_update_handler(
    AdminUser(admin): AdminUser,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let shared = get_shared_state();
    let cfg = UpdaterConfig::from_env();

    {
        let st = shared.read().await;
        if st.status == "pulling" || st.status == "restarting" {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Une mise à jour Docker est déjà en cours"
                })),
            )
                .into_response();
        }
    }

    if let Err(e) = check_docker_socket(&cfg.docker_socket).await {
        let mut st = shared.write().await;
        st.docker_available = false;
        st.docker_error = Some(e.clone());
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }

    let remote_digest = {
        let mut st = shared.write().await;
        if st.status == "pulling" || st.status == "restarting" {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Une mise à jour Docker est déjà en cours"
                })),
            )
                .into_response();
        }
        st.docker_available = true;
        st.docker_error = None;
        st.status = "pulling".to_string();
        st.pull_progress_pct = 0;
        st.pull_layers_done = 0;
        st.pull_layers_total = 0;
        st.pull_bytes_done = 0;
        st.pull_bytes_total = 0;
        st.pull_logs.clear();
        st.error = None;
        st.started_at = Some(Utc::now().to_rfc3339());
        st.stage_detail = format!("Téléchargement de {}...", cfg.image);
        st.remote_digest.clone()
    };

    log_event(
        &state.db,
        Some(admin.id),
        &admin.username,
        "apply_docker_update",
        "system",
        Some("docker_image"),
        remote_digest.as_deref(),
        Some(&cfg.image),
        Some(&format!("Application de la mise à jour Docker ({})", cfg.image)),
    );

    let snapshot = shared.read().await.clone();
    tokio::spawn(async move {
        run_apply_update_task(state, cfg).await;
    });

    (StatusCode::ACCEPTED, Json(snapshot)).into_response()
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_image_ref_variants() {
        let r1 = parse_image_ref("forgejo.chomiam.ovh/chomiam/romvault:latest").unwrap();
        assert_eq!(r1.registry, "forgejo.chomiam.ovh");
        assert_eq!(r1.repository, "chomiam/romvault");
        assert_eq!(r1.tag, "latest");
        assert_eq!(r1.from_image, "forgejo.chomiam.ovh/chomiam/romvault");

        // Registry with port and tag
        let r2 = parse_image_ref("localhost:5000/myorg/romvault:v1.2.3").unwrap();
        assert_eq!(r2.registry, "localhost:5000");
        assert_eq!(r2.repository, "myorg/romvault");
        assert_eq!(r2.tag, "v1.2.3");
        assert_eq!(r2.from_image, "localhost:5000/myorg/romvault");

        // Registry with port and NO tag (must not mistake port for tag!)
        let r3 = parse_image_ref("registry.lan:8443/team/romvault").unwrap();
        assert_eq!(r3.registry, "registry.lan:8443");
        assert_eq!(r3.repository, "team/romvault");
        assert_eq!(r3.tag, "latest");
        assert_eq!(r3.from_image, "registry.lan:8443/team/romvault");

        // Forgejo URL without tag
        let r4 = parse_image_ref("forgejo.chomiam.ovh/chomiam/romvault").unwrap();
        assert_eq!(r4.registry, "forgejo.chomiam.ovh");
        assert_eq!(r4.repository, "chomiam/romvault");
        assert_eq!(r4.tag, "latest");

        // Official Docker Hub short name
        let r5 = parse_image_ref("nginx:alpine").unwrap();
        assert_eq!(r5.registry, "registry-1.docker.io");
        assert_eq!(r5.repository, "library/nginx");
        assert_eq!(r5.tag, "alpine");

        assert!(parse_image_ref("").is_err());
    }

    #[test]
    fn test_parse_www_authenticate_bearer() {
        let hdr = r#"Bearer realm="https://forgejo.chomiam.ovh/v2/token",service="container_registry",scope="repository:chomiam/romvault:pull""#;
        let parsed = parse_www_authenticate_bearer(hdr).expect("should parse bearer challenge");
        assert_eq!(parsed.realm, "https://forgejo.chomiam.ovh/v2/token");
        assert_eq!(parsed.service.as_deref(), Some("container_registry"));
        assert_eq!(
            parsed.scope.as_deref(),
            Some("repository:chomiam/romvault:pull")
        );

        // Case-insensitive scheme and minimal params
        let hdr2 = r#"bearer realm="https://auth.example.com/token""#;
        let parsed2 = parse_www_authenticate_bearer(hdr2).expect("should parse minimal bearer");
        assert_eq!(parsed2.realm, "https://auth.example.com/token");
        assert_eq!(parsed2.service, None);
        assert_eq!(parsed2.scope, None);

        // Non-bearer rejected
        assert!(parse_www_authenticate_bearer("Basic realm=\"Registry\"").is_none());
    }

    #[test]
    fn test_pull_progress_tracker() {
        let mut tracker = PullProgressTracker::new();

        tracker
            .ingest_json_line(r#"{"status":"Pulling from chomiam/romvault","id":"latest"}"#)
            .unwrap();
        tracker
            .ingest_json_line(r#"{"status":"Pulling fs layer","id":"aaa111"}"#)
            .unwrap();
        tracker
            .ingest_json_line(r#"{"status":"Pulling fs layer","id":"bbb222"}"#)
            .unwrap();
        tracker
            .ingest_json_line(r#"{"status":"Already exists","id":"ccc333"}"#)
            .unwrap();

        let snap1 = tracker
            .ingest_json_line(
                r#"{"status":"Downloading","progressDetail":{"current":500,"total":1000},"id":"aaa111"}"#,
            )
            .unwrap()
            .unwrap();
        assert_eq!(snap1.layers_total, 3);
        assert_eq!(snap1.layers_done, 1);
        assert_eq!(snap1.bytes_done, 500);
        assert_eq!(snap1.bytes_total, 1000);
        assert!(snap1.progress_pct > 0 && snap1.progress_pct < 100);

        let snap2 = tracker
            .ingest_json_line(
                r#"{"status":"Extracting","progressDetail":{"current":500,"total":1000},"id":"aaa111"}"#,
            )
            .unwrap()
            .unwrap();
        assert_eq!(snap2.bytes_done, 1000);
        assert!(snap2.progress_pct > snap1.progress_pct);

        tracker
            .ingest_json_line(r#"{"status":"Pull complete","id":"aaa111"}"#)
            .unwrap();
        let snap3 = tracker
            .ingest_json_line(
                r#"{"status":"Downloading","progressDetail":{"current":2000,"total":2000},"id":"bbb222"}"#,
            )
            .unwrap()
            .unwrap();
        assert_eq!(snap3.bytes_done, 3000);
        assert_eq!(snap3.bytes_total, 3000);

        let snap_done = tracker
            .ingest_json_line(r#"{"status":"Pull complete","id":"bbb222"}"#)
            .unwrap()
            .unwrap();
        assert_eq!(snap_done.layers_done, 3);
        assert_eq!(snap_done.layers_total, 3);
        assert_eq!(snap_done.progress_pct, 100);

        // Error line must propagate as Err
        let err = tracker
            .ingest_json_line(r#"{"errorDetail":{"message":"manifest unknown"},"error":"manifest unknown"}"#);
        assert!(err.is_err());
    }

    #[test]
    fn test_decode_chunked_body() {
        let raw = b"4\r\nWiki\r\n5\r\npedia\r\nE\r\n in\r\n\r\nchunks.\r\n0\r\n\r\n";
        let decoded = decode_chunked_body(raw).expect("valid chunked body");
        assert_eq!(decoded, b"Wikipedia in\r\n\r\nchunks.");

        // Chunk extensions must be ignored properly
        let with_ext = b"5;foo=bar\r\nHello\r\n0\r\n\r\n";
        assert_eq!(decode_chunked_body(with_ext).unwrap(), b"Hello");

        // Truncated chunk should fail
        assert!(decode_chunked_body(b"10\r\nshort").is_err());

        // Stream missing terminating 0-length chunk must fail
        assert!(decode_chunked_body(b"4\r\nWiki\r\n").is_err());
    }

    #[test]
    fn test_build_recreate_payload_preserves_config() {
        let inspected = serde_json::json!({
            "Id": "abcdef1234567890abcdef1234567890",
            "Name": "/romvault",
            "Config": {
                "Hostname": "abcdef123456",
                "User": "1000:1000",
                "Env": [
                    "PORT=4567",
                    "DATA_DIR=/data",
                    "ROMS_DIR=/roms",
                    "ROMVAULT_VERSION=0.1.0",
                    "ROMVAULT_GIT_SHA=deadbeef",
                    "ROMVAULT_BUILD_TIME=2025-01-01T00:00:00Z"
                ],
                "ExposedPorts": { "4567/tcp": {} },
                "WorkingDir": "/app",
                "Image": "romvault:old",
                "Labels": { "com.docker.compose.service": "romvault" }
            },
            "HostConfig": {
                "Binds": [
                    "/mnt/nvme/docker/romvault/data:/data",
                    "/mnt/storage/emulation/roms:/roms",
                    "/var/run/docker.sock:/var/run/docker.sock"
                ],
                "PortBindings": {
                    "4567/tcp": [{ "HostIp": "", "HostPort": "4567" }]
                },
                "RestartPolicy": { "Name": "unless-stopped", "MaximumRetryCount": 0 },
                "GroupAdd": ["108"],
                "NetworkMode": "romvault_default"
            },
            "NetworkSettings": {
                "Networks": {
                    "romvault_default": {
                        "Aliases": ["romvault", "abcdef123456"],
                        "IPAddress": "172.20.0.2",
                        "MacAddress": "02:42:ac:14:00:02"
                    },
                    "proxy_net": {
                        "Aliases": ["romvault", "abcdef123456"],
                        "IPAMConfig": { "IPv4Address": "172.25.0.10" }
                    }
                }
            }
        });

        let new_img = "forgejo.chomiam.ovh/chomiam/romvault:latest";
        let (payload, extra_nets) = build_recreate_payload(&inspected, new_img).unwrap();

        assert_eq!(payload["Image"], new_img);
        // Auto-generated container ID hostname should be dropped
        assert!(payload.get("Hostname").is_none());
        assert_eq!(payload["User"], "1000:1000");
        assert_eq!(payload["WorkingDir"], "/app");
        // Image build metadata env vars must be stripped while user config env vars are preserved
        assert_eq!(
            payload["Env"],
            serde_json::json!(["PORT=4567", "DATA_DIR=/data", "ROMS_DIR=/roms"])
        );
        assert_eq!(payload["HostConfig"]["GroupAdd"], serde_json::json!(["108"]));
        assert_eq!(
            payload["HostConfig"]["RestartPolicy"]["Name"],
            "unless-stopped"
        );
        assert_eq!(
            payload["HostConfig"]["Binds"].as_array().unwrap().len(),
            3
        );
        assert_eq!(
            payload["HostConfig"]["PortBindings"]["4567/tcp"][0]["HostPort"],
            "4567"
        );
        // Old short ID alias filtered out, named alias preserved
        assert_eq!(
            payload["NetworkingConfig"]["EndpointsConfig"]["romvault_default"]["Aliases"],
            serde_json::json!(["romvault"])
        );
        // Ephemeral fields not copied
        assert!(
            payload["NetworkingConfig"]["EndpointsConfig"]["romvault_default"]
                .get("IPAddress")
                .is_none()
        );
        assert_eq!(extra_nets.len(), 1);
        assert_eq!(extra_nets[0].name, "proxy_net");
        assert_eq!(
            extra_nets[0].endpoint_config["Aliases"],
            serde_json::json!(["romvault"])
        );
        assert_eq!(
            extra_nets[0].endpoint_config["IPAMConfig"]["IPv4Address"],
            "172.25.0.10"
        );
    }
}
