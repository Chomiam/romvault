import type {
  AppSettings,
  AuthStatus,
  ConsoleSummary,
  DashboardStats,
  FsStatus,
  Game,
  GameDetailResponse,
  ImportJob,
  ScanResult,
  ScreenScraperTestResult,
  UpdateSettingsPayload,
  User,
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

export const api = {
  // Auth
  authStatus: () => apiFetch<AuthStatus>('/api/auth/status'),
  setupAdmin: (username: string, password: string) =>
    apiFetch<{ user: User }>('/api/auth/setup', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    }),
  login: (username: string, password: string) =>
    apiFetch<{ user: User }>('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    }),
  logout: () => apiFetch<{ ok: boolean }>('/api/auth/logout', { method: 'POST' }),

  // Users
  listUsers: () => apiFetch<User[]>('/api/users'),
  createUser: (username: string, password: string, role: string) =>
    apiFetch<User>('/api/users', {
      method: 'POST',
      body: JSON.stringify({ username, password, role }),
    }),
  updatePassword: (id: number, password: string) =>
    apiFetch<{ ok: boolean }>(`/api/users/${id}/password`, {
      method: 'PUT',
      body: JSON.stringify({ password }),
    }),
  deleteUser: (id: number) =>
    apiFetch<{ ok: boolean }>(`/api/users/${id}`, { method: 'DELETE' }),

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
  deleteImportJob: (id: string) =>
    apiFetch<{ ok: boolean }>(`/api/import/jobs/${id}`, { method: 'DELETE' }),
  clearFinishedJobs: () =>
    apiFetch<{ ok: boolean }>('/api/import/jobs/clear', { method: 'POST' }),

  uploadFilesWithProgress: (
    files: File[],
    systemId: string | null,
    onProgress: (loaded: number, total: number) => void
  ): Promise<ImportJob[]> => {
    return new Promise((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      const form = new FormData();
      if (systemId) {
        form.append('system_id', systemId);
      }
      for (const f of files) {
        form.append('files', f, f.name);
      }

      xhr.upload.onprogress = (ev) => {
        if (ev.lengthComputable) {
          onProgress(ev.loaded, ev.total);
        }
      };

      xhr.onload = () => {
        if (xhr.status >= 200 && xhr.status < 300) {
          try {
            resolve(JSON.parse(xhr.responseText));
          } catch {
            resolve([]);
          }
        } else {
          try {
            const err = JSON.parse(xhr.responseText);
            reject(new Error(err?.error || `Erreur upload (${xhr.status})`));
          } catch {
            reject(new Error(`Erreur upload (${xhr.status})`));
          }
        }
      };

      xhr.onerror = () => reject(new Error('Erreur réseau lors de l’envoi des fichiers'));
      xhr.open('POST', '/api/import/upload');
      xhr.withCredentials = true;
      xhr.send(form);
    });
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
};
