export interface User {
  id: number;
  username: string;
  display_name: string | null;
  role: 'admin' | 'user' | string;
  can_download: boolean;
  can_import: boolean;
  can_edit_metadata: boolean;
  can_delete: boolean;
  totp_enabled: boolean;
  blocked_until: string | null;
  block_reason: string | null;
  last_login_at: string | null;
  created_at: string;
}

export interface UserProfile {
  id: number;
  username: string;
  display_name: string | null;
  email: string | null;
  role: 'admin' | 'user' | string;
  can_download: boolean;
  can_import: boolean;
  can_edit_metadata: boolean;
  can_delete: boolean;
  totp_enabled: boolean;
  recovery_codes_remaining: number;
  passkeys_count: number;
  created_at: string;
  last_login_at: string | null;
  recent_activity: AuditLogEntry[];
}

export interface PasskeyInfo {
  id: number;
  label: string;
  created_at: string;
  last_used_at: string | null;
}

export interface TotpSetupResponse {
  secret: string;
  otpauth_uri: string;
  qr_svg: string;
}

export interface TotpVerifyResponse {
  ok: boolean;
  recovery_codes: string[];
}

export interface LoginResponse {
  user?: User;
  token?: string;
  requires_totp?: boolean;
  challenge_token?: string;
  username?: string;
}

export interface AuditLogEntry {
  id: number;
  user_id: number | null;
  username: string;
  action: string;
  category: string;
  target_type: string | null;
  target_id: string | null;
  target_name: string | null;
  details: string | null;
  created_at: string;
}

export interface DailyActivityPoint {
  date: string;
  downloads: number;
  imports: number;
  edits: number;
  total: number;
}

export interface UserActivityStat {
  username: string;
  role: string;
  actions_count: number;
  downloads_count: number;
  imports_count: number;
  edits_count: number;
}

export interface AdminOverview {
  total_users: number;
  active_users: number;
  blocked_users: number;
  admin_users: number;
  total_events: number;
  events_24h: number;
  total_downloads: number;
  total_imports: number;
  total_edits: number;
  total_deletes: number;
  daily_activity: DailyActivityPoint[];
  top_users: UserActivityStat[];
}

export interface AuthStatus {
  needs_setup: boolean;
  authenticated: boolean;
  user: User | null;
}

export interface ConsoleSummary {
  id: string;
  name: string;
  short_name: string;
  manufacturer: string;
  release_year: number;
  category: 'console' | 'handheld' | 'arcade' | 'computer' | string;
  accent_color: string;
  extensions: string[];
  screenscraper_id: number | null;
  ra_console_id: number | null;
  rom_count: number;
  scraped_count: number;
  ra_count: number;
  folder_exists: boolean;
}

export interface Game {
  id: number;
  system_id: string;
  filename: string;
  file_path: string;
  file_size: number;
  crc32: string | null;
  md5: string | null;
  sha1: string | null;
  title: string;
  description: string | null;
  release_date: string | null;
  developer: string | null;
  publisher: string | null;
  genre: string | null;
  players: string | null;
  rating: number | null;
  region: string | null;
  languages: string | null;
  box_art_url: string | null;
  screenshot_url: string | null;
  fanart_url: string | null;
  wheel_url: string | null;
  screenscraper_id: string | null;
  scraped: boolean;
  ra_game_id: number | null;
  ra_achievements_count: number;
  ra_points: number;
  ra_checked: boolean;
  title_id: string | null;
  updates_count: number;
  dlcs_count: number;
  created_at: string;
  updated_at: string;
}

export interface GameExtra {
  id: number;
  game_id: number;
  kind: 'update' | 'dlc' | string;
  title: string;
  version: string | null;
  title_id: string | null;
  filename: string;
  file_path: string;
  file_size: number;
  crc32: string | null;
  created_at: string;
}

export interface RaAchievement {
  id: number;
  game_id: number;
  ra_id: number;
  title: string;
  description: string;
  points: number;
  badge_url: string | null;
  display_order: number;
}

export interface MediaCandidate {
  url: string;
  label: string;
  source: string;
  suggested_kind: 'box' | 'ss' | 'fanart' | string;
}

export interface GameDetailResponse {
  game: Game;
  console: ConsoleSummary | null;
  achievements: RaAchievement[];
  extras: GameExtra[];
  ra_configured: boolean;
}

export interface DetectionCandidate {
  system_id: string;
  system_name: string;
  confidence: number;
  reason: string;
}

export interface ImportJob {
  id: string;
  original_filename: string;
  staged_path: string;
  file_size: number;
  status:
    | 'uploading'
    | 'queued'
    | 'hashing'
    | 'detecting'
    | 'prescraping'
    | 'needs_manual'
    | 'ready'
    | 'moving'
    | 'scraping'
    | 'checking_ra'
    | 'completed'
    | 'failed'
    | string;
  progress: number;
  stage_detail: string;
  crc32: string | null;
  md5: string | null;
  sha1: string | null;
  detected_system: string | null;
  detection_method: string | null;
  candidates: DetectionCandidate[];
  detected_title: string | null;
  content_kind: 'base' | 'update' | 'dlc' | string;
  title_id: string | null;
  version: string | null;
  preview_box_art: string | null;
  preview_description: string | null;
  game_id: number | null;
  error: string | null;
  created_at: string;
  updated_at: string;
}

export interface AppSettings {
  roms_dir: string;
  ss_dev_id: string;
  ss_dev_password_set: boolean;
  ss_dev_from_env: boolean;
  ss_user: string;
  ss_password_set: boolean;
  ss_language: string;
  ss_region: string;
  igdb_client_id: string;
  igdb_client_secret_set: boolean;
  ra_username: string;
  ra_api_key_set: boolean;
  auto_scrape_on_import: boolean;
  auto_ra_on_import: boolean;
}

export interface UpdateSettingsPayload {
  roms_dir: string;
  ss_dev_id?: string;
  ss_dev_password?: string;
  ss_user: string;
  ss_password?: string;
  ss_language: string;
  ss_region: string;
  igdb_client_id?: string;
  igdb_client_secret?: string;
  ra_username: string;
  ra_api_key?: string;
  auto_scrape_on_import: boolean;
  auto_ra_on_import: boolean;
}

export interface IgdbTestResult {
  ok: boolean;
  message: string;
  token_expires_in: number | null;
}

export interface ScreenScraperTestResult {
  ok: boolean;
  message: string;
  username: string | null;
  level: string | null;
  max_threads: string | null;
  requests_today: string | null;
  max_requests_per_day: string | null;
}

export interface FsStatus {
  roms_dir: string;
  exists: boolean;
  writable: boolean;
  existing_esde_folders: number;
  total_esde_folders: number;
  detected_files_count: number;
}

export interface ScanResult {
  scanned_systems: number;
  added_games: number;
  updated_games: number;
  removed_games: number;
  total_games: number;
}

export type ScrapeMode = 'missing_only' | 'overwrite_metadata' | 'overwrite_all';

export interface ScrapeCurrentGame {
  id: number;
  title: string;
  system_id: string;
  filename: string;
  box_art_url: string | null;
}

export interface ScrapeItemLog {
  game_id: number;
  title: string;
  system_id: string;
  status: 'ok' | 'not_found' | 'error' | string;
  source: string;
  message: string;
  box_art_url: string | null;
  timestamp: string;
}

export interface ScrapeSourcesStatus {
  screenscraper_ready: boolean;
  igdb_ready: boolean;
  free_ready: boolean;
  ss_cooldown_secs: number;
}

export interface ScrapeBatchState {
  run_id: string | null;
  status: 'idle' | 'running' | 'paused' | 'completed' | 'cancelled' | string;
  mode: ScrapeMode | string;
  system_filter: string | null;
  total: number;
  processed: number;
  succeeded: number;
  not_found: number;
  failed: number;
  current_game: ScrapeCurrentGame | null;
  started_at: string | null;
  finished_at: string | null;
  eta_seconds: number | null;
  recent_items: ScrapeItemLog[];
  errors: ScrapeItemLog[];
  ss_cooldown_secs: number;
}

export interface ScrapeConsoleCoverage {
  system_id: string;
  name: string;
  short_name: string;
  accent_color: string;
  total_games: number;
  scraped_games: number;
  missing_box: number;
  missing_description: number;
  missing_fanart: number;
  incomplete_games: number;
}

export interface ScrapeOverviewResponse {
  total_games: number;
  scraped_games: number;
  with_box_art: number;
  with_description: number;
  with_fanart: number;
  with_screenshot: number;
  incomplete_games: number;
  sources: ScrapeSourcesStatus;
  consoles: ScrapeConsoleCoverage[];
  batch: ScrapeBatchState;
}

export interface DashboardStats {
  total_games: number;
  total_consoles_with_games: number;
  total_scraped: number;
  total_with_ra: number;
  total_size_bytes: number;
  recent_games: Game[];
  top_consoles: ConsoleSummary[];
}
