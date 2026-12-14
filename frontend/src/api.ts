import type {
  AdminOverview,
  AnalyzeRequest,
  AnalyzeResponse,
  AppSettings,
  AuditLogEntry,
  AuthStatus,
  BiosOverviewResponse,
  BiosScanResult,
  BiosUploadResponse,
  CandidatesResponse,
  CompressionBatchState,
  CompressionToolsStatus,
  ConsoleSummary,
  DashboardStats,
  DockerUpdateStatus,
  FsStatus,
  Game,
  GameDetailResponse,
  IgdbTestResult,
  ImportJob,
  LoginResponse,
  MediaCandidate,
  OidcTestResult,
  PasskeyInfo,
  ProfileMediaLibraryResponse,
  ProfileMediaSearchResponse,
  ProfileRaSummary,
  ScanResult,
  ScrapeBatchState,
  ScrapeMode,
  ScrapeOverviewResponse,
  ScreenScraperTestResult,
  StagingCleanupReport,
  StagingStatus,
  StartCompressionRequest,
  StorageOverviewResponse,
  TotpSetupResponse,
  TotpVerifyResponse,
  UpdateProfilePayload,
  UpdateSettingsPayload,
  User,
  UserProfile,
} from './types';

async function apiFetch<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(url, {
    credentials: 'include',
    ...init,
    headers: {
      ...(init?.body && !(init.body instanceof FormData)
        ? { 'Content-Type': 'application/json' }
        : {}),
      ...(init?.headers || {}),
    },
  });

  if (!res.ok) {
    let msg = `Erreur HTTP ${res.status}`;
    try {
      const data = await res.json();
      if (data?.error) msg = data.error;
    } catch {
      // ignore
    }
    throw new Error(msg);
  }
  return res.json();
}

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 o';
  const units = ['o', 'Ko', 'Mo', 'Go', 'To'];
  const i = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const val = bytes / Math.pow(1024, i);
  return `${val.toFixed(i === 0 ? 0 : val >= 100 ? 0 : 1)} ${units[i]}`;
}

export interface UploadChunkOptions {
  signal?: AbortSignal;
  onRetry?: (attempt: number, maxAttempts: number, reason: string) => void;
  onJobCreated?: (jobId: string) => void;
  chunkTimeoutMs?: number;
}

class ChunkHttpError extends Error {
  status: number;
  constructor(message: string, status: number) {
    super(message);
    this.name = 'ChunkHttpError';
    this.status = status;
  }
}

function isAbortError(err: unknown): boolean {
  return (
    (err instanceof DOMException && err.name === 'AbortError') ||
    (err instanceof Error && err.name === 'AbortError')
  );
}

function sleepWithSignal(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(new DOMException('Envoi annulé par l’utilisateur', 'AbortError'));
      return;
    }
    const timer = window.setTimeout(() => {
      signal?.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    const onAbort = () => {
      window.clearTimeout(timer);
      reject(new DOMException('Envoi annulé par l’utilisateur', 'AbortError'));
    };
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

export const api = {
  // Auth
  authStatus: () => apiFetch<AuthStatus>('/api/auth/status'),
  setupAdmin: (username: string, password: string) =>
    apiFetch<{ user: User }>('/api/auth/setup', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    }),
  login: (username: string, password: string, force_local?: boolean) =>
    apiFetch<LoginResponse>('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify({ username, password, force_local: Boolean(force_local) }),
    }),
  loginTotp: (challenge_token: string, code: string) =>
    apiFetch<{ user: User; token: string }>('/api/auth/login/totp', {
      method: 'POST',
      body: JSON.stringify({ challenge_token, code }),
    }),
  passkeyLoginStart: (username?: string) =>
    apiFetch<{ challenge_id: string; options: unknown }>('/api/auth/passkey/login/start', {
      method: 'POST',
      body: JSON.stringify({ username: username || null }),
    }),
  passkeyLoginFinish: (challenge_id: string, credential: Record<string, unknown>) =>
    apiFetch<{ user: User; token: string }>('/api/auth/passkey/login/finish', {
      method: 'POST',
      body: JSON.stringify({ challenge_id, credential }),
    }),
  logout: () =>
    apiFetch<{ ok: boolean; oidc_logout_url?: string | null }>('/api/auth/logout', {
      method: 'POST',
    }),
  oidcLoginUrl: () => '/api/auth/oidc/login',
  oidcLinkStart: () =>
    apiFetch<{ url: string }>('/api/profile/oidc/link/start', { method: 'POST' }),
  oidcUnlink: () =>
    apiFetch<{ ok: boolean }>('/api/profile/oidc/link', { method: 'DELETE' }),

  // User Profile, TOTP & Passkeys
  getProfile: () => apiFetch<UserProfile>('/api/profile'),
  updateProfile: (payload: UpdateProfilePayload) =>
    apiFetch<UserProfile>('/api/profile', {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),
  uploadProfileAvatar: (file: File) => {
    const form = new FormData();
    form.append('file', file, file.name);
    return apiFetch<UserProfile>('/api/profile/avatar', {
      method: 'POST',
      body: form,
    });
  },
  deleteProfileAvatar: () =>
    apiFetch<UserProfile>('/api/profile/avatar', { method: 'DELETE' }),
  setProfileAvatarFromUrl: (url: string) =>
    apiFetch<UserProfile>('/api/profile/avatar/url', {
      method: 'PUT',
      body: JSON.stringify({ url }),
    }),
  uploadProfileBanner: (file: File) => {
    const form = new FormData();
    form.append('file', file, file.name);
    return apiFetch<UserProfile>('/api/profile/banner', {
      method: 'POST',
      body: form,
    });
  },
  deleteProfileBanner: () =>
    apiFetch<UserProfile>('/api/profile/banner', { method: 'DELETE' }),
  setProfileBannerFromUrl: (url: string) =>
    apiFetch<UserProfile>('/api/profile/banner/url', {
      method: 'PUT',
      body: JSON.stringify({ url }),
    }),
  getProfileMediaLibrary: () =>
    apiFetch<ProfileMediaLibraryResponse>('/api/profile/media-library'),
  searchProfileMedia: (kind: 'avatar' | 'banner', query: string) => {
    const qs = new URLSearchParams({ kind, query });
    return apiFetch<ProfileMediaSearchResponse>(`/api/profile/media-search?${qs.toString()}`);
  },
  refreshProfileRa: () =>
    apiFetch<ProfileRaSummary>('/api/profile/ra-refresh', { method: 'POST' }),
  changeOwnPassword: (current_password: string, new_password: string) =>
    apiFetch<{ ok: boolean }>('/api/profile/password', {
      method: 'PUT',
      body: JSON.stringify({ current_password, new_password }),
    }),
  totpSetup: () => apiFetch<TotpSetupResponse>('/api/profile/totp/setup', { method: 'POST' }),
  totpVerify: (code: string) =>
    apiFetch<TotpVerifyResponse>('/api/profile/totp/verify', {
      method: 'POST',
      body: JSON.stringify({ code }),
    }),
  totpDisable: (password: string, code: string) =>
    apiFetch<{ ok: boolean }>('/api/profile/totp/disable', {
      method: 'POST',
      body: JSON.stringify({ password, code }),
    }),
  listPasskeys: () => apiFetch<PasskeyInfo[]>('/api/profile/passkeys'),
  deletePasskey: (id: number) =>
    apiFetch<{ ok: boolean }>(`/api/profile/passkeys/${id}`, { method: 'DELETE' }),
  passkeyRegisterStart: () =>
    apiFetch<{ challenge_id: string; options: unknown }>('/api/profile/passkeys/register/start', {
      method: 'POST',
    }),
  passkeyRegisterFinish: (
    challenge_id: string,
    label: string,
    credential: Record<string, unknown>
  ) =>
    apiFetch<PasskeyInfo>('/api/profile/passkeys/register/finish', {
      method: 'POST',
      body: JSON.stringify({ challenge_id, label, credential }),
    }),

  // Users & Admin Dashboard
  listUsers: () => apiFetch<User[]>('/api/users'),
  createUser: (
    username: string,
    password: string,
    role: string,
    perms?: {
      can_download?: boolean;
      can_import?: boolean;
      can_edit_metadata?: boolean;
      can_delete?: boolean;
    }
  ) =>
    apiFetch<User>('/api/users', {
      method: 'POST',
      body: JSON.stringify({ username, password, role, ...perms }),
    }),
  updateUserPermissions: (
    id: number,
    payload: {
      role?: string;
      can_download: boolean;
      can_import: boolean;
      can_edit_metadata: boolean;
      can_delete: boolean;
    }
  ) =>
    apiFetch<User>(`/api/admin/users/${id}/permissions`, {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),
  blockUser: (
    id: number,
    payload: {
      unblock?: boolean;
      permanent?: boolean;
      duration_minutes?: number;
      reason?: string;
    }
  ) =>
    apiFetch<User>(`/api/admin/users/${id}/block`, {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),
  updatePassword: (id: number, password: string) =>
    apiFetch<{ ok: boolean }>(`/api/users/${id}/password`, {
      method: 'PUT',
      body: JSON.stringify({ password }),
    }),
  deleteUser: (id: number) =>
    apiFetch<{ ok: boolean }>(`/api/users/${id}`, { method: 'DELETE' }),
  getAdminOverview: () => apiFetch<AdminOverview>('/api/admin/overview'),
  getAuditLogs: (params?: {
    username?: string;
    category?: string;
    search?: string;
    limit?: number;
  }) => {
    const qs = new URLSearchParams();
    if (params?.username) qs.set('username', params.username);
    if (params?.category) qs.set('category', params.category);
    if (params?.search) qs.set('search', params.search);
    if (params?.limit) qs.set('limit', String(params.limit));
    return apiFetch<AuditLogEntry[]>(`/api/admin/audit?${qs.toString()}`);
  },

  // Library
  getStats: () => apiFetch<DashboardStats>('/api/stats'),
  listConsoles: () => apiFetch<ConsoleSummary[]>('/api/consoles'),
  listGames: (params: {
    system?: string;
    search?: string;
    has_ra?: boolean;
    scraped?: boolean;
    sort?: string;
  }) => {
    const qs = new URLSearchParams();
    if (params.system) qs.set('system', params.system);
    if (params.search) qs.set('search', params.search);
    if (params.has_ra) qs.set('has_ra', 'true');
    if (params.scraped !== undefined) qs.set('scraped', String(params.scraped));
    if (params.sort) qs.set('sort', params.sort);
    return apiFetch<Game[]>(`/api/games?${qs.toString()}`);
  },
  getGameDetail: (id: number) => apiFetch<GameDetailResponse>(`/api/games/${id}`),
  scrapeGame: (id: number, query?: string) =>
    apiFetch<{ found: boolean }>(`/api/games/${id}/scrape`, {
      method: 'POST',
      body: JSON.stringify({ query: query || null }),
    }),
  checkGameRa: (id: number) =>
    apiFetch<{
      matched: boolean;
      ra_game_id: number | null;
      achievements_count: number;
      points: number;
    }>(`/api/games/${id}/check-ra`, { method: 'POST' }),
  updateGame: (id: number, patch: Partial<Game>) =>
    apiFetch<{ ok: boolean }>(`/api/games/${id}`, {
      method: 'PUT',
      body: JSON.stringify(patch),
    }),
  uploadGameMedia: (id: number, kind: 'box' | 'ss' | 'fanart', file: File) => {
    const form = new FormData();
    form.append('file', file, file.name);
    return apiFetch<{ ok: boolean; url: string }>(`/api/games/${id}/media/${kind}`, {
      method: 'POST',
      body: form,
    });
  },
  setGameMediaFromUrl: (id: number, kind: 'box' | 'ss' | 'fanart', url: string) =>
    apiFetch<{ ok: boolean; url: string }>(`/api/games/${id}/media/${kind}/url`, {
      method: 'PUT',
      body: JSON.stringify({ url }),
    }),
  deleteGameMedia: (id: number, kind: 'box' | 'ss' | 'fanart') =>
    apiFetch<{ ok: boolean }>(`/api/games/${id}/media/${kind}`, {
      method: 'DELETE',
    }),
  getGameMediaCandidates: (id: number, query?: string) => {
    const qs = query ? `?query=${encodeURIComponent(query)}` : '';
    return apiFetch<MediaCandidate[]>(`/api/games/${id}/media-candidates${qs}`);
  },
  convertGameToExtra: (
    sourceGameId: number,
    targetGameId: number,
    kind: 'update' | 'dlc',
    label?: string
  ) =>
    apiFetch<{ ok: boolean; target_game_id: number }>(
      `/api/games/${sourceGameId}/convert-to-extra`,
      {
        method: 'POST',
        body: JSON.stringify({
          target_game_id: targetGameId,
          kind,
          label: label || null,
        }),
      }
    ),
  reassignExtra: (extraId: number, targetGameId: number) =>
    apiFetch<{ ok: boolean }>(`/api/extras/${extraId}/reassign`, {
      method: 'PUT',
      body: JSON.stringify({ target_game_id: targetGameId }),
    }),
  deleteGame: (id: number, deleteFile: boolean) =>
    apiFetch<{ ok: boolean }>(`/api/games/${id}?delete_file=${deleteFile}`, {
      method: 'DELETE',
    }),
  deleteExtra: (id: number) =>
    apiFetch<{ ok: boolean }>(`/api/extras/${id}`, {
      method: 'DELETE',
    }),

  // Importer
  listImportJobs: () => apiFetch<ImportJob[]>('/api/import/jobs'),
  resolveImportJob: (id: string, system_id: string, custom_title?: string) =>
    apiFetch<ImportJob>(`/api/import/jobs/${id}/resolve`, {
      method: 'POST',
      body: JSON.stringify({ system_id, custom_title: custom_title || null }),
    }),
  commitImportJobs: (job_ids: string[]) =>
    apiFetch<{ committed: number }>('/api/import/commit', {
      method: 'POST',
      body: JSON.stringify({ job_ids }),
    }),
  deleteImportJob: (id: string) =>
    apiFetch<{ ok: boolean }>(`/api/import/jobs/${id}`, { method: 'DELETE' }),
  clearFinishedJobs: () =>
    apiFetch<{ ok: boolean }>('/api/import/jobs/clear', { method: 'POST' }),
  getStagingStatus: () => apiFetch<StagingStatus>('/api/import/staging/status'),
  cleanupStaging: () =>
    apiFetch<StagingCleanupReport>('/api/import/staging/cleanup', { method: 'POST' }),

  uploadFileChunked: async (
    file: File,
    systemId: string | null,
    onProgress: (loaded: number, total: number) => void,
    options?: UploadChunkOptions
  ): Promise<ImportJob> => {
    if (!file || file.size <= 0) {
      throw new Error('Fichier vide (0 octet) — transfert refusé');
    }
    const signal = options?.signal;
    if (signal?.aborted) {
      throw new DOMException('Envoi annulé par l’utilisateur', 'AbortError');
    }

    const CHUNK_SIZE = 32 * 1024 * 1024; // 32 MiB per chunk (no 4GB browser/proxy limit!)
    const MAX_ATTEMPTS = 3;
    const chunkTimeoutMs = options?.chunkTimeoutMs ?? 120_000;

    const initRes = await apiFetch<{ job_id: string }>('/api/import/chunk/init', {
      method: 'POST',
      signal,
      body: JSON.stringify({
        filename: file.name,
        total_size: file.size,
        system_id: systemId || null,
      }),
    });

    const jobId = initRes.job_id;
    options?.onJobCreated?.(jobId);

    let offset = 0;
    let completed = false;

    try {
      while (offset < file.size) {
        if (signal?.aborted) {
          throw new DOMException('Envoi annulé par l’utilisateur', 'AbortError');
        }
        const end = Math.min(offset + CHUNK_SIZE, file.size);
        const blob = file.slice(offset, end);

        let attempt = 0;
        let sent = false;
        while (!sent) {
          try {
            await new Promise<void>((resolve, reject) => {
              if (signal?.aborted) {
                reject(new DOMException('Envoi annulé par l’utilisateur', 'AbortError'));
                return;
              }
              const xhr = new XMLHttpRequest();
              xhr.timeout = chunkTimeoutMs;

              const onAbort = () => {
                xhr.abort();
              };
              const cleanup = () => {
                signal?.removeEventListener('abort', onAbort);
              };
              signal?.addEventListener('abort', onAbort, { once: true });

              xhr.upload.onprogress = (ev) => {
                if (ev.lengthComputable) {
                  onProgress(Math.min(offset + ev.loaded, file.size), file.size);
                }
              };
              xhr.onload = () => {
                cleanup();
                if (xhr.status >= 200 && xhr.status < 300) {
                  resolve();
                } else {
                  let msg = `Erreur bloc (HTTP ${xhr.status})`;
                  try {
                    const parsed = JSON.parse(xhr.responseText);
                    if (parsed?.error) msg = parsed.error;
                  } catch {
                    // ignore JSON parse failure
                  }
                  reject(new ChunkHttpError(msg, xhr.status));
                }
              };
              xhr.onerror = () => {
                cleanup();
                reject(new Error('Erreur réseau sur le bloc'));
              };
              xhr.ontimeout = () => {
                cleanup();
                reject(new Error('Délai dépassé sur le bloc (120s)'));
              };
              xhr.onabort = () => {
                cleanup();
                reject(new DOMException('Envoi annulé par l’utilisateur', 'AbortError'));
              };
              xhr.open('PUT', `/api/import/chunk/${jobId}?offset=${offset}`);
              xhr.withCredentials = true;
              xhr.setRequestHeader('Content-Type', 'application/octet-stream');
              xhr.send(blob);
            });
            sent = true;
          } catch (err) {
            if (isAbortError(err)) {
              throw err;
            }
            // Do not retry non-transient client/storage errors (e.g. 400, 403, 404, 409, 507)
            if (
              err instanceof ChunkHttpError &&
              (err.status === 400 ||
                err.status === 401 ||
                err.status === 403 ||
                err.status === 404 ||
                err.status === 409 ||
                err.status === 507)
            ) {
              throw err;
            }
            attempt += 1;
            if (attempt >= MAX_ATTEMPTS) {
              throw err;
            }
            const reason = err instanceof Error ? err.message : 'Connexion interrompue';
            options?.onRetry?.(attempt + 1, MAX_ATTEMPTS, reason);
            await sleepWithSignal(1000 * attempt, signal);
          }
        }

        offset = end;
        onProgress(offset, file.size);
      }

      const finalJob = await apiFetch<ImportJob>(`/api/import/chunk/${jobId}/complete`, {
        method: 'POST',
        signal,
      });
      completed = true;
      return finalJob;
    } catch (err) {
      if (!completed && jobId) {
        // Best-effort server cleanup so partial files NEVER remain in /data/staging
        fetch(`/api/import/jobs/${jobId}`, {
          method: 'DELETE',
          credentials: 'include',
        }).catch(() => {});
      }
      throw err;
    }
  },

  // Settings & Config
  getSettings: () => apiFetch<AppSettings>('/api/settings'),
  saveSettings: (s: UpdateSettingsPayload) =>
    apiFetch<AppSettings>('/api/settings', {
      method: 'PUT',
      body: JSON.stringify(s),
    }),
  testScreenScraper: (
    ss_user: string,
    ss_password?: string,
    ss_dev_id?: string,
    ss_dev_password?: string
  ) =>
    apiFetch<ScreenScraperTestResult>('/api/config/test-screenscraper', {
      method: 'POST',
      body: JSON.stringify({
        ss_user,
        ss_password: ss_password && ss_password.length > 0 ? ss_password : null,
        ss_dev_id: ss_dev_id !== undefined ? ss_dev_id : null,
        ss_dev_password: ss_dev_password && ss_dev_password.length > 0 ? ss_dev_password : null,
      }),
    }),
  testIgdb: (igdb_client_id: string, igdb_client_secret?: string) =>
    apiFetch<IgdbTestResult>('/api/config/test-igdb', {
      method: 'POST',
      body: JSON.stringify({
        igdb_client_id,
        igdb_client_secret:
          igdb_client_secret && igdb_client_secret.length > 0 ? igdb_client_secret : null,
      }),
    }),
  testOidc: (
    oidc_issuer_url: string,
    oidc_client_id: string,
    oidc_client_secret?: string,
    oidc_allow_private_ips?: boolean
  ) =>
    apiFetch<OidcTestResult>('/api/config/test-oidc', {
      method: 'POST',
      body: JSON.stringify({
        oidc_issuer_url,
        oidc_client_id,
        oidc_client_secret:
          oidc_client_secret && oidc_client_secret.length > 0 ? oidc_client_secret : null,
        oidc_allow_private_ips: oidc_allow_private_ips ?? true,
      }),
    }),
  getFsStatus: () => apiFetch<FsStatus>('/api/config/fs-status'),
  initEsde: () =>
    apiFetch<{ created_folders: number; fs_status: FsStatus }>('/api/config/init-esde', {
      method: 'POST',
    }),
  scanLibrary: () => apiFetch<ScanResult>('/api/config/scan', { method: 'POST' }),
  batchScrape: (system_id?: string, only_unscraped = true) =>
    apiFetch<{ queued: number; message: string }>('/api/config/batch-scrape', {
      method: 'POST',
      body: JSON.stringify({ system_id: system_id || null, only_unscraped }),
    }),

  // Scraping Control Center
  getScrapeOverview: () => apiFetch<ScrapeOverviewResponse>('/api/scraper/overview'),
  getScrapeStatus: () => apiFetch<ScrapeBatchState>('/api/scraper/status'),
  startScrapeBatch: (payload: {
    mode: ScrapeMode;
    system_id?: string | null;
    game_ids?: number[];
  }) =>
    apiFetch<{ ok: boolean; queued: number; message?: string; state?: ScrapeBatchState }>(
      '/api/scraper/start',
      {
        method: 'POST',
        body: JSON.stringify(payload),
      }
    ),
  pauseScrapeBatch: () =>
    apiFetch<ScrapeBatchState>('/api/scraper/pause', { method: 'POST' }),
  cancelScrapeBatch: () =>
    apiFetch<ScrapeBatchState>('/api/scraper/cancel', { method: 'POST' }),
  retryScrapeErrors: () =>
    apiFetch<{ ok: boolean; queued: number; message?: string; state?: ScrapeBatchState }>(
      '/api/scraper/retry-errors',
      { method: 'POST' }
    ),
  dismissScrapeBatch: () =>
    apiFetch<ScrapeBatchState>('/api/scraper/dismiss', { method: 'POST' }),

  // System Docker Updater (Admin only)
  getUpdateStatus: () => apiFetch<DockerUpdateStatus>('/api/system/update/status'),
  checkForUpdate: () =>
    apiFetch<DockerUpdateStatus>('/api/system/update/check', { method: 'POST' }),
  applyDockerUpdate: () =>
    apiFetch<DockerUpdateStatus>('/api/system/update/apply', { method: 'POST' }),

  // Storage & Smart Compression
  getStorageOverview: (refresh?: boolean) =>
    apiFetch<StorageOverviewResponse>(`/api/storage/overview${refresh ? '?refresh=1' : ''}`),
  getStorageTools: (refresh?: boolean) =>
    apiFetch<CompressionToolsStatus>(`/api/storage/tools${refresh ? '?refresh=1' : ''}`),
  getStorageCandidates: (params?: {
    system?: string;
    status?: string;
    kind?: string;
    reason?: string;
    include_deflate_recompress?: boolean;
    include_arcade_recompress?: boolean;
    include_vita_vpk?: boolean;
    search?: string;
  }) => {
    const qs = new URLSearchParams();
    if (params?.system && params.system !== 'all') qs.set('system', params.system);
    if (params?.status && params.status !== 'all') qs.set('status', params.status);
    if (params?.kind && params.kind !== 'all') qs.set('kind', params.kind);
    if (params?.reason && params.reason !== 'all') qs.set('reason', params.reason);
    if (params?.include_deflate_recompress !== undefined) {
      qs.set('include_deflate_recompress', String(params.include_deflate_recompress));
    }
    if (params?.include_arcade_recompress !== undefined) {
      qs.set('include_arcade_recompress', String(params.include_arcade_recompress));
    }
    if (params?.include_vita_vpk !== undefined) {
      qs.set('include_vita_vpk', String(params.include_vita_vpk));
    }
    if (params?.search && params.search.trim().length > 0) {
      qs.set('search', params.search.trim());
    }
    const query = qs.toString();
    return apiFetch<CandidatesResponse>(`/api/storage/candidates${query ? `?${query}` : ''}`);
  },
  analyzeStorage: (payload?: AnalyzeRequest) =>
    apiFetch<AnalyzeResponse>('/api/storage/analyze', {
      method: 'POST',
      body: JSON.stringify(payload ?? {}),
    }),
  getCompressionStatus: () => apiFetch<CompressionBatchState>('/api/compression/status'),
  startCompressionBatch: (payload: StartCompressionRequest) =>
    apiFetch<{ ok: boolean; queued: number; message?: string; state?: CompressionBatchState }>(
      '/api/compression/start',
      {
        method: 'POST',
        body: JSON.stringify(payload),
      }
    ),
  togglePauseCompression: () =>
    apiFetch<CompressionBatchState>('/api/compression/pause', { method: 'POST' }),
  cancelCompressionBatch: () =>
    apiFetch<CompressionBatchState>('/api/compression/cancel', { method: 'POST' }),
  retryCompressionErrors: () =>
    apiFetch<{ ok: boolean; queued: number; message?: string; state?: CompressionBatchState }>(
      '/api/compression/retry-errors',
      { method: 'POST' }
    ),
  dismissCompressionBatch: () =>
    apiFetch<CompressionBatchState>('/api/compression/dismiss', { method: 'POST' }),
  resumeInterruptedCompression: () =>
    apiFetch<{ ok: boolean; queued: number; message?: string; state?: CompressionBatchState }>(
      '/api/compression/resume-interrupted',
      { method: 'POST' }
    ),
  dismissCompressionRecovery: () =>
    apiFetch<CompressionBatchState>('/api/compression/dismiss-recovery', { method: 'POST' }),

  // BIOS, Firmwares & Encryption Keys
  getBiosOverview: () => apiFetch<BiosOverviewResponse>('/api/bios/overview'),
  uploadBiosFiles: (
    files: File[],
    target?: { system_id: string; slot_id: string }
  ): Promise<BiosUploadResponse> => {
    const form = new FormData();
    if (target) {
      form.append('system_id', target.system_id);
      form.append('slot_id', target.slot_id);
    }
    for (const file of files) {
      form.append('file', file, file.name);
    }
    return apiFetch<BiosUploadResponse>('/api/bios/upload', {
      method: 'POST',
      body: form,
    });
  },
  deleteBiosFile: (id: number) =>
    apiFetch<{ ok: boolean }>(`/api/bios/files/${id}`, { method: 'DELETE' }),
  scanBiosDir: () => apiFetch<BiosScanResult>('/api/bios/scan', { method: 'POST' }),
  biosDownloadUrl: (id: number) => `/api/bios/files/${id}/download`,
};
