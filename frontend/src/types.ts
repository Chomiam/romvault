export interface User {
  id: number;
  username: string;
  display_name: string | null;
  avatar_url: string | null;
  accent_color: string | null;
  role: 'admin' | 'user' | string;
  can_download: boolean;
  can_import: boolean;
  can_edit_metadata: boolean;
  can_delete: boolean;
  totp_enabled: boolean;
  oidc_linked?: boolean;
  oidc_provider?: string | null;
  has_local_password?: boolean;
  blocked_until: string | null;
  block_reason: string | null;
  last_login_at: string | null;
  created_at: string;
}

export interface UserProfileBadge {
  id: string;
  title: string;
  description: string;
  icon: string;
  tier: 'bronze' | 'silver' | 'gold' | 'platinum' | string;
  unlocked: boolean;
  progress_current: number;
  progress_target: number;
}

export interface UserProfileStats {
  downloads_count: number;
  imports_count: number;
  edits_count: number;
  bios_uploads_count: number;
  total_actions: number;
  xp: number;
  rank_title: string;
  rank_level: number;
  next_rank_xp: number;
  badges: UserProfileBadge[];
}

export interface ProfileRaSummary {
  library_ra_games: number;
  library_ra_achievements: number;
  library_ra_points: number;
  ra_username: string | null;
  ra_linked: boolean;
  total_points: number;
  total_softcore_points: number;
  rank: number | null;
  total_ranked: number | null;
  awarded_achievements: number;
  mastered_games: number;
  rich_presence_msg: string | null;
  motto: string | null;
  avatar_url_ra: string | null;
  last_synced_at: string | null;
}

export interface UserProfile {
  id: number;
  username: string;
  display_name: string | null;
  email: string | null;
  avatar_url: string | null;
  banner_url: string | null;
  bio: string | null;
  favorite_console: string | null;
  accent_color: string | null;
  ra_username: string | null;
  ra_api_key_set?: boolean;
  role: 'admin' | 'user' | string;
  can_download: boolean;
  can_import: boolean;
  can_edit_metadata: boolean;
  can_delete: boolean;
  totp_enabled: boolean;
  oidc_linked?: boolean;
  oidc_provider?: string | null;
  oidc_sub?: string | null;
  has_local_password?: boolean;
  recovery_codes_remaining: number;
  passkeys_count: number;
  created_at: string;
  last_login_at: string | null;
  recent_activity: AuditLogEntry[];
  stats: UserProfileStats;
  ra_summary: ProfileRaSummary;
}

export interface UpdateProfilePayload {
  display_name: string | null;
  email: string | null;
  bio?: string | null;
  favorite_console?: string | null;
  accent_color?: string | null;
  ra_username?: string | null;
  ra_api_key?: string | null;
  clear_ra_api_key?: boolean;
  avatar_preset?: string | null;
  banner_preset?: string | null;
}

export interface ProfileMediaItem {
  url: string;
  label: string;
  source: string;
  kind: 'avatar' | 'banner' | string;
  game_title?: string | null;
  system_id?: string | null;
}

export interface ProfileMediaLibraryResponse {
  banners: ProfileMediaItem[];
  avatars: ProfileMediaItem[];
}

export interface ProfileMediaSearchResponse {
  items: ProfileMediaItem[];
  suggestions: string[];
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

export interface OidcPublicStatus {
  enabled: boolean;
  provider_name: string;
  auto_redirect: boolean;
  disable_local_login: boolean;
}

export interface AuthStatus {
  needs_setup: boolean;
  authenticated: boolean;
  user: User | null;
  oidc?: OidcPublicStatus;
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

export interface StagingStatus {
  files_count: number;
  total_bytes: number;
  stale_uploads_count: number;
  orphan_dirs_count: number;
  orphan_bytes: number;
  failed_with_staging_count: number;
}

export interface StagingCleanupReport {
  freed_bytes: number;
  cleaned_jobs: number;
  removed_orphan_dirs: number;
  status: StagingStatus;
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
  // SSO / OpenID Connect (Authentik)
  oidc_from_env: boolean;
  oidc_enabled: boolean;
  oidc_provider_name: string;
  oidc_issuer_url: string;
  oidc_client_id: string;
  oidc_client_secret_set: boolean;
  oidc_redirect_uri: string;
  oidc_scopes: string;
  oidc_auto_register: boolean;
  oidc_link_by_email: boolean;
  oidc_auto_redirect: boolean;
  oidc_disable_local_login: boolean;
  oidc_sync_groups: boolean;
  oidc_admin_groups: string;
  oidc_import_groups: string;
  oidc_edit_groups: string;
  oidc_delete_groups: string;
  oidc_default_can_download: boolean;
  oidc_default_can_import: boolean;
  oidc_default_can_edit: boolean;
  oidc_default_can_delete: boolean;
  oidc_allow_private_ips: boolean;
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
  ra_username?: string;
  ra_api_key?: string;
  auto_scrape_on_import: boolean;
  auto_ra_on_import?: boolean;
  // SSO / OpenID Connect (Authentik)
  oidc_enabled?: boolean;
  oidc_provider_name?: string;
  oidc_issuer_url?: string;
  oidc_client_id?: string;
  oidc_client_secret?: string;
  clear_oidc_client_secret?: boolean;
  oidc_redirect_uri?: string;
  oidc_scopes?: string;
  oidc_auto_register?: boolean;
  oidc_link_by_email?: boolean;
  oidc_auto_redirect?: boolean;
  oidc_disable_local_login?: boolean;
  oidc_sync_groups?: boolean;
  oidc_admin_groups?: string;
  oidc_import_groups?: string;
  oidc_edit_groups?: string;
  oidc_delete_groups?: string;
  oidc_default_can_download?: boolean;
  oidc_default_can_import?: boolean;
  oidc_default_can_edit?: boolean;
  oidc_default_can_delete?: boolean;
  oidc_allow_private_ips?: boolean;
}

export interface OidcTestResult {
  ok: boolean;
  message: string;
  issuer: string | null;
  authorization_endpoint: string | null;
  token_endpoint: string | null;
  userinfo_endpoint: string | null;
  end_session_endpoint: string | null;
  jwks_keys_count: number | null;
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

export interface DockerUpdateStatus {
  status: 'idle' | 'checking' | 'pulling' | 'restarting' | 'completed' | 'error' | string;
  update_available: boolean;
  docker_available: boolean;
  docker_error: string | null;
  registry_image_published: boolean;
  image: string;
  current_version: string;
  current_git_sha: string;
  current_digest: string | null;
  current_created: string | null;
  remote_digest: string | null;
  remote_created: string | null;
  latest_commit_sha: string | null;
  latest_commit_message: string | null;
  latest_commit_date: string | null;
  last_checked_at: string | null;
  check_interval_secs: number;
  pull_progress_pct: number;
  pull_layers_done: number;
  pull_layers_total: number;
  pull_bytes_done: number;
  pull_bytes_total: number;
  stage_detail: string;
  pull_logs: string[];
  error: string | null;
  started_at: string | null;
}

// ============================================================================
// Storage & Smart Compression
// ============================================================================

export type CompressionStrategy =
  | 'chd_cd'
  | 'chd_dvd'
  | 'rvz'
  | 'zip_ultra'
  | 'seven_zip_max'
  | 'switch_nsz_or7z'
  | 'skip'
  | string;

export interface ToolStatus {
  available: boolean;
  binary_path: string | null;
  version: string | null;
}

export interface ChdmanToolStatus {
  available: boolean;
  binary_path: string | null;
  version: string | null;
  supports_createdvd: boolean;
}

export interface NszToolStatus {
  available: boolean;
  binary_path: string | null;
  version: string | null;
  prod_keys_present: boolean;
  ready: boolean;
}

export interface CompressionToolsStatus {
  sevenzip: ToolStatus;
  chdman: ChdmanToolStatus;
  dolphin_tool: ToolStatus;
  nsz: NszToolStatus;
}

export interface VolumeInfo {
  path: string;
  exists: boolean;
  total_bytes: number;
  used_bytes: number;
  available_bytes: number;
  used_percent: number;
  device_id: number;
  alert_level: 'ok' | 'warning' | 'critical' | string;
}

export interface DataBreakdown {
  db_bytes: number;
  media_bytes: number;
  media_files_count: number;
  staging_bytes: number;
  staging_files_count: number;
  temp_compress_bytes: number;
}

export interface StorageTotals {
  games_count: number;
  extras_count: number;
  base_bytes: number;
  updates_bytes: number;
  dlcs_bytes: number;
  total_roms_bytes: number;
  unindexed_roms_bytes: number;
  optimizable_count: number;
  optimizable_bytes: number;
  estimated_savings_bytes: number;
  already_saved_bytes: number;
}

export interface StorageConsoleBreakdown {
  system_id: string;
  name: string;
  short_name: string;
  accent_color: string;
  category: string;
  games_count: number;
  extras_count: number;
  base_bytes: number;
  updates_bytes: number;
  dlcs_bytes: number;
  total_bytes: number;
  strategy: CompressionStrategy;
  target_format: string;
  playable_directly: boolean;
  tool_available: boolean;
  tool_name: string;
  optimizable_count: number;
  optimizable_bytes: number;
  estimated_savings_bytes: number;
  already_saved_bytes: number;
}

export interface StorageLargestFile {
  item_key: string;
  kind: 'game' | 'extra' | string;
  extra_kind: 'update' | 'dlc' | string | null;
  id: number;
  game_id: number;
  system_id: string;
  system_name: string;
  accent_color: string;
  title: string;
  filename: string;
  file_size: number;
  current_format: string;
  target_format: string;
  compression_status:
    | 'optimizable'
    | 'optimal'
    | 'skipped_no_gain'
    | 'skipped'
    | 'tool_missing'
    | string;
  reason: string | null;
  estimated_savings_bytes: number;
  playable_directly: boolean;
  tool_available: boolean;
}

export interface StorageOverviewResponse {
  roms_volume: VolumeInfo;
  data_volume: VolumeInfo;
  same_filesystem: boolean;
  data_breakdown: DataBreakdown;
  totals: StorageTotals;
  consoles: StorageConsoleBreakdown[];
  largest_files: StorageLargestFile[];
  tools: CompressionToolsStatus;
}

export interface CompressionCandidate {
  item_key: string;
  target_kind: 'game' | 'extra' | string;
  id: number;
  game_id: number;
  extra_kind: 'update' | 'dlc' | string | null;
  system_id: string;
  system_name: string;
  accent_color: string;
  title: string;
  filename: string;
  file_path: string;
  source_size: number;
  companion_files: string[];
  current_format: string;
  target_format: string;
  strategy: CompressionStrategy;
  profile_id: string;
  status:
    | 'optimizable'
    | 'optimal'
    | 'skipped_no_gain'
    | 'skipped'
    | 'tool_missing'
    | string;
  reason: string | null;
  reason_label: string;
  estimated_savings_bytes: number;
  estimated_savings_pct: number;
  temp_space_required_bytes: number;
  playable_directly: boolean;
  tool_available: boolean;
  tool_name: string;
  already_saved_bytes: number;
}

export interface CandidatesResponse {
  candidates: CompressionCandidate[];
  total_count: number;
  optimizable_count: number;
  total_source_bytes: number;
  estimated_savings_bytes: number;
  tools: CompressionToolsStatus;
}

export interface AnalyzeRequest {
  system_id?: string | null;
  force_recheck?: boolean;
  include_deflate_recompress?: boolean;
  include_arcade_recompress?: boolean;
  include_vita_vpk?: boolean;
}

export interface AnalyzeResponse {
  analyzed_count: number;
  optimizable_count: number;
  optimal_count: number;
  skipped_count: number;
  tool_missing_count: number;
  estimated_savings_bytes: number;
  tools: CompressionToolsStatus;
}

export type CpuProfile = 'eco' | 'balanced' | 'performance';

export interface StartCompressionRequest {
  system_id?: string | null;
  item_keys?: string[];
  game_ids?: number[];
  extra_ids?: number[];
  cpu_profile?: CpuProfile | string;
  include_deflate_recompress?: boolean;
  include_arcade_recompress?: boolean;
  include_vita_vpk?: boolean;
  rvz_max_compression?: boolean;
  min_savings_pct?: number;
  min_savings_bytes?: number;
  allow_format_conversion_even_if_small_gain?: boolean;
}

export interface CompressionCurrentItem {
  item_key: string;
  target_kind: 'game' | 'extra' | string;
  id: number;
  game_id: number;
  title: string;
  system_id: string;
  filename: string;
  source_size: number;
  target_format: string;
  stage: 'checking' | 'extracting' | 'compressing' | 'verifying' | 'committing' | string;
  progress_pct: number;
}

export interface CompressionItemLog {
  item_key: string;
  target_kind: 'game' | 'extra' | string;
  id: number;
  game_id: number;
  title: string;
  system_id: string;
  old_filename: string;
  new_filename: string | null;
  status: 'ok' | 'skipped_no_gain' | 'error' | string;
  error_category?: string | null;
  source_size: number;
  new_size: number | null;
  saved_bytes: number;
  message: string;
  timestamp: string;
}

export interface CompressionRecoveryInfo {
  has_interrupted_batch: boolean;
  run_id: string;
  interrupted_count: number;
  restored_backups: number;
  freed_temp_bytes: number;
  interrupted_at: string;
  items_preview: string[];
}

export interface CompressionBatchState {
  run_id: string | null;
  status: 'idle' | 'running' | 'paused' | 'completed' | 'cancelled' | string;
  system_filter: string | null;
  cpu_profile?: CpuProfile | string;
  max_threads?: number;
  total: number;
  processed: number;
  succeeded: number;
  skipped: number;
  failed: number;
  total_source_bytes: number;
  processed_source_bytes: number;
  total_saved_bytes: number;
  current_item: CompressionCurrentItem | null;
  started_at: string | null;
  finished_at: string | null;
  eta_seconds: number | null;
  recent_items: CompressionItemLog[];
  errors: CompressionItemLog[];
  recovery?: CompressionRecoveryInfo | null;
}

// ============================================================================
// BIOS, Firmwares & Encryption Keys
// ============================================================================

export type BiosKind = 'bios' | 'firmware' | 'keys' | string;
export type BiosVerificationStatus = 'verified' | 'unverified' | 'warning' | string;
export type BiosConsoleStatus = 'complete' | 'partial' | 'missing' | string;

export interface BiosFileInfo {
  id: number;
  system_id: string;
  slot_id: string;
  kind: BiosKind;
  filename: string;
  file_size: number;
  md5: string | null;
  sha1: string | null;
  crc32: string | null;
  detected_name: string | null;
  detected_version: string | null;
  detected_region: string | null;
  detected_languages: string | null;
  extra_info: string | null;
  verification_status: BiosVerificationStatus;
  uploaded_by: string | null;
  created_at: string;
  updated_at: string;
}

export interface BiosSlotSummary {
  slot_id: string;
  label: string;
  expected_filename: string;
  kind: BiosKind;
  region: string;
  languages: string;
  required: boolean;
  expected_size: number | null;
  file: BiosFileInfo | null;
}

export interface BiosConsoleSummary {
  system_id: string;
  name: string;
  short_name: string;
  manufacturer: string;
  category: string;
  accent_color: string;
  deployment_path: string;
  emulator_notes: string;
  status: BiosConsoleStatus;
  required_total: number;
  required_present: number;
  present_count: number;
  total_slots: number;
  total_size_bytes: number;
  slots: BiosSlotSummary[];
}

export interface BiosOverviewResponse {
  bios_dir: string;
  total_consoles: number;
  ready_consoles: number;
  partial_consoles: number;
  missing_consoles: number;
  total_files: number;
  verified_files: number;
  missing_required_slots: number;
  total_size_bytes: number;
  switch_prod_keys_synced: boolean;
  consoles: BiosConsoleSummary[];
}

export interface BiosUploadItemResult {
  original_filename: string;
  ok: boolean;
  error: string | null;
  system_id: string | null;
  system_name: string | null;
  slot_id: string | null;
  slot_label: string | null;
  file: BiosFileInfo | null;
}

export interface BiosUploadResponse {
  results: BiosUploadItemResult[];
  uploaded_count: number;
  failed_count: number;
}

export interface BiosScanResult {
  scanned_files: number;
  indexed_files: number;
  removed_missing: number;
  unmatched_files: string[];
}
