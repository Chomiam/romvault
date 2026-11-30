use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub role: String, // "admin" or "user"
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthStatus {
    pub needs_setup: bool,
    pub authenticated: bool,
    pub user: Option<User>,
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
    pub ra_username: String,
    pub ra_api_key: String,
    pub auto_scrape_on_import: bool,
    pub auto_ra_on_import: bool,
}

/// Safe view of settings returned to the frontend: never exposes plaintext secrets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafeSettingsResponse {
    pub roms_dir: String,
    pub ss_dev_id: String,
    pub ss_dev_password_set: bool,
    pub ss_user: String,
    pub ss_password_set: bool,
    pub ss_language: String,
    pub ss_region: String,
    pub ra_username: String,
    pub ra_api_key_set: bool,
    pub auto_scrape_on_import: bool,
    pub auto_ra_on_import: bool,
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
    pub ra_username: String,
    #[serde(default)]
    pub ra_api_key: Option<String>,
    pub auto_scrape_on_import: bool,
    pub auto_ra_on_import: bool,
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
