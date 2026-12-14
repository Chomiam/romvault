use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
    pub accent_color: Option<String>,
    pub role: String, // "admin" or "user"
    pub can_download: bool,
    pub can_import: bool,
    pub can_edit_metadata: bool,
    pub can_delete: bool,
    pub totp_enabled: bool,
    pub oidc_linked: bool,
    pub oidc_provider: Option<String>,
    pub has_local_password: bool,
    pub blocked_until: Option<String>,
    pub block_reason: Option<String>,
    pub last_login_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserProfileBadge {
    pub id: String,
    pub title: String,
    pub description: String,
    pub icon: String,
    pub tier: String, // "bronze" | "silver" | "gold" | "platinum"
    pub unlocked: bool,
    pub progress_current: i64,
    pub progress_target: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserProfileStats {
    pub downloads_count: i64,
    pub imports_count: i64,
    pub edits_count: i64,
    pub bios_uploads_count: i64,
    pub total_actions: i64,
    pub xp: i64,
    pub rank_title: String,
    pub rank_level: i32,
    pub next_rank_xp: i64,
    pub badges: Vec<UserProfileBadge>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProfileRaSummary {
    pub library_ra_games: i64,
    pub library_ra_achievements: i64,
    pub library_ra_points: i64,
    pub ra_username: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserProfile {
    pub id: i64,
    pub username: String,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub banner_url: Option<String>,
    pub bio: Option<String>,
    pub favorite_console: Option<String>,
    pub accent_color: Option<String>,
    pub ra_username: Option<String>,
    pub ra_api_key_set: bool,
    pub role: String,
    pub can_download: bool,
    pub can_import: bool,
    pub can_edit_metadata: bool,
    pub can_delete: bool,
    pub totp_enabled: bool,
    pub oidc_linked: bool,
    pub oidc_provider: Option<String>,
    pub oidc_sub: Option<String>,
    pub has_local_password: bool,
    pub recovery_codes_remaining: usize,
    pub passkeys_count: i64,
    pub created_at: String,
    pub last_login_at: Option<String>,
    pub recent_activity: Vec<AuditLogEntry>,
    pub stats: UserProfileStats,
    pub ra_summary: ProfileRaSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasskeyInfo {
    pub id: i64,
    pub label: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub id: i64,
    pub user_id: Option<i64>,
    pub username: String,
    pub action: String,
    pub category: String,
    pub target_type: Option<String>,
    pub target_id: Option<String>,
    pub target_name: Option<String>,
    pub details: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyActivityPoint {
    pub date: String,
    pub downloads: i64,
    pub imports: i64,
    pub edits: i64,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserActivityStat {
    pub username: String,
    pub role: String,
    pub actions_count: i64,
    pub downloads_count: i64,
    pub imports_count: i64,
    pub edits_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminOverview {
    pub total_users: i64,
    pub active_users: i64,
    pub blocked_users: i64,
    pub admin_users: i64,
    pub total_events: i64,
    pub events_24h: i64,
    pub total_downloads: i64,
    pub total_imports: i64,
    pub total_edits: i64,
    pub total_deletes: i64,
    pub daily_activity: Vec<DailyActivityPoint>,
    pub top_users: Vec<UserActivityStat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcPublicStatus {
    pub enabled: bool,
    pub provider_name: String,
    pub auto_redirect: bool,
    pub disable_local_login: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthStatus {
    pub needs_setup: bool,
    pub authenticated: bool,
    pub user: Option<User>,
    pub oidc: OidcPublicStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsoleSummary {
    pub id: String,
    pub name: String,
    pub short_name: String,
    pub manufacturer: String,
    pub release_year: u16,
    pub category: String,
    pub accent_color: String,
    pub extensions: Vec<String>,
    pub screenscraper_id: Option<u32>,
    pub ra_console_id: Option<u32>,
    pub rom_count: i64,
    pub scraped_count: i64,
    pub ra_count: i64,
    pub folder_exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: i64,
    pub system_id: String,
    pub filename: String,
    pub file_path: String,
    pub file_size: i64,
    pub crc32: Option<String>,
    pub md5: Option<String>,
    pub sha1: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub release_date: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genre: Option<String>,
    pub players: Option<String>,
    pub rating: Option<f64>,
    pub region: Option<String>,
    pub languages: Option<String>,
    pub box_art_url: Option<String>,
    pub screenshot_url: Option<String>,
    pub fanart_url: Option<String>,
    pub wheel_url: Option<String>,
    pub screenscraper_id: Option<String>,
    pub scraped: bool,
    pub ra_game_id: Option<i64>,
    pub ra_achievements_count: i64,
    pub ra_points: i64,
    pub ra_checked: bool,
    pub title_id: Option<String>,
    pub updates_count: i64,
    pub dlcs_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameExtra {
    pub id: i64,
    pub game_id: i64,
    pub kind: String, // "update" or "dlc"
    pub title: String,
    pub version: Option<String>,
    pub title_id: Option<String>,
    pub filename: String,
    pub file_path: String,
    pub file_size: i64,
    pub crc32: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RaAchievement {
    pub id: i64,
    pub game_id: i64,
    pub ra_id: i64,
    pub title: String,
    pub description: String,
    pub points: i64,
    pub badge_url: Option<String>,
    pub display_order: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameDetailResponse {
    pub game: Game,
    pub console: Option<ConsoleSummary>,
    pub achievements: Vec<RaAchievement>,
    pub extras: Vec<GameExtra>,
    pub ra_configured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectionCandidate {
    pub system_id: String,
    pub system_name: String,
    pub confidence: f32,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportJob {
    pub id: String,
    pub original_filename: String,
    pub staged_path: String,
    pub file_size: i64,
    pub status: String, // queued, hashing, detecting, needs_manual, moving, scraping, checking_ra, completed, failed
    pub progress: i32,  // 0..100
    pub stage_detail: String,
    pub crc32: Option<String>,
    pub md5: Option<String>,
    pub sha1: Option<String>,
    pub detected_system: Option<String>,
    pub detection_method: Option<String>,
    pub candidates: Vec<DetectionCandidate>,
    pub detected_title: Option<String>,
    pub content_kind: String, // "base", "update", "dlc"
    pub title_id: Option<String>,
    pub version: Option<String>,
    pub preview_box_art: Option<String>,
    pub preview_description: Option<String>,
    pub game_id: Option<i64>,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub roms_dir: String,
    pub ss_dev_id: String,
    pub ss_dev_password: String,
    pub ss_user: String,
    pub ss_password: String,
    pub ss_language: String,
    pub ss_region: String,
    pub igdb_client_id: String,
    pub igdb_client_secret: String,
    pub ra_username: String,
    pub ra_api_key: String,
    pub auto_scrape_on_import: bool,
    pub auto_ra_on_import: bool,
    // SSO / OpenID Connect (Authentik)
    pub oidc_enabled: bool,
    pub oidc_provider_name: String,
    pub oidc_issuer_url: String,
    pub oidc_client_id: String,
    pub oidc_client_secret: String,
    pub oidc_redirect_uri: String,
    pub oidc_scopes: String,
    pub oidc_auto_register: bool,
    pub oidc_link_by_email: bool,
    pub oidc_auto_redirect: bool,
    pub oidc_disable_local_login: bool,
    pub oidc_sync_groups: bool,
    pub oidc_admin_groups: String,
    pub oidc_import_groups: String,
    pub oidc_edit_groups: String,
    pub oidc_delete_groups: String,
    pub oidc_default_can_download: bool,
    pub oidc_default_can_import: bool,
    pub oidc_default_can_edit: bool,
    pub oidc_default_can_delete: bool,
    pub oidc_allow_private_ips: bool,
}

/// Safe view of settings returned to the frontend: never exposes plaintext secrets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafeSettingsResponse {
    pub roms_dir: String,
    pub ss_dev_id: String,
    pub ss_dev_password_set: bool,
    pub ss_dev_from_env: bool,
    pub ss_user: String,
    pub ss_password_set: bool,
    pub ss_language: String,
    pub ss_region: String,
    pub igdb_client_id: String,
    pub igdb_client_secret_set: bool,
    pub ra_username: String,
    pub ra_api_key_set: bool,
    pub auto_scrape_on_import: bool,
    pub auto_ra_on_import: bool,
    // SSO / OpenID Connect (Authentik)
    pub oidc_from_env: bool,
    pub oidc_enabled: bool,
    pub oidc_provider_name: String,
    pub oidc_issuer_url: String,
    pub oidc_client_id: String,
    pub oidc_client_secret_set: bool,
    pub oidc_redirect_uri: String,
    pub oidc_scopes: String,
    pub oidc_auto_register: bool,
    pub oidc_link_by_email: bool,
    pub oidc_auto_redirect: bool,
    pub oidc_disable_local_login: bool,
    pub oidc_sync_groups: bool,
    pub oidc_admin_groups: String,
    pub oidc_import_groups: String,
    pub oidc_edit_groups: String,
    pub oidc_delete_groups: String,
    pub oidc_default_can_download: bool,
    pub oidc_default_can_import: bool,
    pub oidc_default_can_edit: bool,
    pub oidc_default_can_delete: bool,
    pub oidc_allow_private_ips: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSettingsRequest {
    pub roms_dir: String,
    #[serde(default)]
    pub ss_dev_id: Option<String>,
    #[serde(default)]
    pub ss_dev_password: Option<String>,
    pub ss_user: String,
    #[serde(default)]
    pub ss_password: Option<String>,
    pub ss_language: String,
    pub ss_region: String,
    #[serde(default)]
    pub igdb_client_id: Option<String>,
    #[serde(default)]
    pub igdb_client_secret: Option<String>,
    #[serde(default)]
    pub ra_username: Option<String>,
    #[serde(default)]
    pub ra_api_key: Option<String>,
    pub auto_scrape_on_import: bool,
    #[serde(default)]
    pub auto_ra_on_import: Option<bool>,
    // SSO / OpenID Connect (Authentik)
    #[serde(default)]
    pub oidc_enabled: Option<bool>,
    #[serde(default)]
    pub oidc_provider_name: Option<String>,
    #[serde(default)]
    pub oidc_issuer_url: Option<String>,
    #[serde(default)]
    pub oidc_client_id: Option<String>,
    #[serde(default)]
    pub oidc_client_secret: Option<String>,
    #[serde(default)]
    pub clear_oidc_client_secret: Option<bool>,
    #[serde(default)]
    pub oidc_redirect_uri: Option<String>,
    #[serde(default)]
    pub oidc_scopes: Option<String>,
    #[serde(default)]
    pub oidc_auto_register: Option<bool>,
    #[serde(default)]
    pub oidc_link_by_email: Option<bool>,
    #[serde(default)]
    pub oidc_auto_redirect: Option<bool>,
    #[serde(default)]
    pub oidc_disable_local_login: Option<bool>,
    #[serde(default)]
    pub oidc_sync_groups: Option<bool>,
    #[serde(default)]
    pub oidc_admin_groups: Option<String>,
    #[serde(default)]
    pub oidc_import_groups: Option<String>,
    #[serde(default)]
    pub oidc_edit_groups: Option<String>,
    #[serde(default)]
    pub oidc_delete_groups: Option<String>,
    #[serde(default)]
    pub oidc_default_can_download: Option<bool>,
    #[serde(default)]
    pub oidc_default_can_import: Option<bool>,
    #[serde(default)]
    pub oidc_default_can_edit: Option<bool>,
    #[serde(default)]
    pub oidc_default_can_delete: Option<bool>,
    #[serde(default)]
    pub oidc_allow_private_ips: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcTestResult {
    pub ok: bool,
    pub message: String,
    pub issuer: Option<String>,
    pub authorization_endpoint: Option<String>,
    pub token_endpoint: Option<String>,
    pub userinfo_endpoint: Option<String>,
    pub end_session_endpoint: Option<String>,
    pub jwks_keys_count: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenScraperTestResult {
    pub ok: bool,
    pub message: String,
    pub username: Option<String>,
    pub level: Option<String>,
    pub max_threads: Option<String>,
    pub requests_today: Option<String>,
    pub max_requests_per_day: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IgdbTestResult {
    pub ok: bool,
    pub message: String,
    pub token_expires_in: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsStatus {
    pub roms_dir: String,
    pub exists: bool,
    pub writable: bool,
    pub existing_esde_folders: usize,
    pub total_esde_folders: usize,
    pub detected_files_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanResult {
    pub scanned_systems: usize,
    pub added_games: usize,
    pub updated_games: usize,
    pub removed_games: usize,
    pub total_games: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardStats {
    pub total_games: i64,
    pub total_consoles_with_games: i64,
    pub total_scraped: i64,
    pub total_with_ra: i64,
    pub total_size_bytes: i64,
    pub recent_games: Vec<Game>,
    pub top_consoles: Vec<ConsoleSummary>,
}
