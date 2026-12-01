import React, { useEffect, useState } from 'react';
import {
  ArrowDownToLine,
  CheckCircle2,
  Database,
  FolderPlus,
  FolderSync,
  GitBranch,
  HardDrive,
  KeyRound,
  Loader2,
  Lock,
  Package,
  PlugZap,
  RefreshCw,
  Save,
  Shield,
  Sparkles,
  Trash2,
  Trophy,
  UserPlus,
  Users,
  XCircle,
} from 'lucide-react';
import { api } from '../api';
import { emitUpdateSync, UPDATE_SYNC_EVENT, type UpdateSyncDetail } from './UpdateFloatingWidget';
import type {
  AppSettings,
  DockerUpdateStatus,
  FsStatus,
  IgdbTestResult,
  ScanResult,
  ScreenScraperTestResult,
  User,
} from '../types';

interface Props {
  currentUser: User;
  onLibraryChanged: () => void;
}

export const SettingsView: React.FC<Props> = ({ currentUser, onLibraryChanged }) => {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [ssPasswordInput, setSsPasswordInput] = useState('');
  const [ssDevPasswordInput, setSsDevPasswordInput] = useState('');
  const [showDevKeys, setShowDevKeys] = useState(false);
  const [raApiKeyInput, setRaApiKeyInput] = useState('');
  const [igdbSecretInput, setIgdbSecretInput] = useState('');
  const [testingSs, setTestingSs] = useState(false);
  const [ssTestResult, setSsTestResult] = useState<ScreenScraperTestResult | null>(null);
  const [testingIgdb, setTestingIgdb] = useState(false);
  const [igdbTestResult, setIgdbTestResult] = useState<IgdbTestResult | null>(null);

  const [fsStatus, setFsStatus] = useState<FsStatus | null>(null);
  const [users, setUsers] = useState<User[]>([]);
  const [updateStatus, setUpdateStatus] = useState<DockerUpdateStatus | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [saving, setSaving] = useState(false);
  const [initializing, setInitializing] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [batchScraping, setBatchScraping] = useState(false);
  const [scanResult, setScanResult] = useState<ScanResult | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  // New user form
  const [newUsername, setNewUsername] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [newRole, setNewRole] = useState<'user' | 'admin'>('user');

  const showToast = (msg: string) => {
    setToast(msg);
    setError(null);
    setTimeout(() => setToast(null), 5000);
  };

  const loadAll = async () => {
    try {
      const [s, fs, u, upd] = await Promise.all([
        api.getSettings(),
        api.getFsStatus(),
        api.listUsers(),
        api.getUpdateStatus().catch(() => null),
      ]);
      setSettings(s);
      setFsStatus(fs);
      setUsers(u);
      if (upd) setUpdateStatus(upd);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Erreur de chargement');
    }
  };

  useEffect(() => {
    loadAll();
  }, []);

  useEffect(() => {
    const handler = (ev: Event) => {
      const custom = ev as CustomEvent<UpdateSyncDetail>;
      if (custom.detail?.status) {
        setUpdateStatus(custom.detail.status);
      }
    };
    window.addEventListener(UPDATE_SYNC_EVENT, handler);
    return () => window.removeEventListener(UPDATE_SYNC_EVENT, handler);
  }, []);

  const handleCheckDockerUpdate = async () => {
    setCheckingUpdate(true);
    setError(null);
    try {
      const res = await api.checkForUpdate();
      setUpdateStatus(res);
      emitUpdateSync({ status: res });
      if (res.update_available) {
        showToast('Une nouvelle image Docker RomVault est disponible sur Forgejo !');
      } else if (!res.registry_image_published) {
        showToast('Aucune image Docker publiée pour le moment sur le registre Forgejo.');
      } else {
        showToast('RomVault est déjà à jour.');
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur lors de la vérification Forgejo');
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!settings) return;
    setSaving(true);
    setError(null);
    try {
      const saved = await api.saveSettings({
        roms_dir: settings.roms_dir,
        ss_dev_id: settings.ss_dev_from_env ? undefined : settings.ss_dev_id,
        ss_dev_password: settings.ss_dev_from_env ? undefined : (ssDevPasswordInput || undefined),
        ss_user: settings.ss_user,
        ss_password: ssPasswordInput || undefined,
        ss_language: settings.ss_language,
        ss_region: settings.ss_region,
        igdb_client_id: settings.igdb_client_id,
        igdb_client_secret: igdbSecretInput || undefined,
        ra_username: settings.ra_username,
        ra_api_key: raApiKeyInput || undefined,
        auto_scrape_on_import: settings.auto_scrape_on_import,
        auto_ra_on_import: settings.auto_ra_on_import,
      });
      setSettings(saved);
      setSsPasswordInput('');
      setSsDevPasswordInput('');
      setIgdbSecretInput('');
      setRaApiKeyInput('');
      const fs = await api.getFsStatus();
      setFsStatus(fs);
      showToast('Configuration sauvegardée (identifiants chiffrés AES-256) !');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur de sauvegarde');
    } finally {
      setSaving(false);
    }
  };

  const handleTestScreenScraper = async () => {
    if (!settings) return;
    setTestingSs(true);
    setSsTestResult(null);
    setError(null);
    try {
      const res = await api.testScreenScraper(
        settings.ss_user,
        ssPasswordInput || undefined,
        settings.ss_dev_from_env ? undefined : settings.ss_dev_id,
        settings.ss_dev_from_env ? undefined : (ssDevPasswordInput || undefined)
      );
      setSsTestResult(res);
      if (ssPasswordInput) {
        setSsPasswordInput('');
      }
      if (ssDevPasswordInput) {
        setSsDevPasswordInput('');
      }
      if (!res.ok && !settings.ss_dev_password_set) {
        setShowDevKeys(true);
      }
      const fresh = await api.getSettings();
      setSettings(fresh);
    } catch (err) {
      setSsTestResult({
        ok: false,
        message: err instanceof Error ? err.message : 'Erreur lors du test de connexion',
        username: null,
        level: null,
        max_threads: null,
        requests_today: null,
        max_requests_per_day: null,
      });
    } finally {
      setTestingSs(false);
    }
  };

  const handleTestIgdb = async () => {
    if (!settings) return;
    setTestingIgdb(true);
    setIgdbTestResult(null);
    setError(null);
    try {
      const res = await api.testIgdb(settings.igdb_client_id, igdbSecretInput || undefined);
      setIgdbTestResult(res);
      if (igdbSecretInput) {
        setIgdbSecretInput('');
      }
      const fresh = await api.getSettings();
      setSettings(fresh);
    } catch (err) {
      setIgdbTestResult({
        ok: false,
        message: err instanceof Error ? err.message : 'Erreur lors du test IGDB',
        token_expires_in: null,
      });
    } finally {
      setTestingIgdb(false);
    }
  };

  const handleInitEsde = async () => {
    setInitializing(true);
    setError(null);
    try {
      const res = await api.initEsde();
      setFsStatus(res.fs_status);
      onLibraryChanged();
      showToast(
        res.created_folders > 0
          ? `Arborescence ES-DE initialisée (${res.created_folders} dossiers créés) !`
          : 'Tous les dossiers ES-DE existent déjà.'
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur création dossiers');
    } finally {
      setInitializing(false);
    }
  };

  const handleScan = async () => {
    setScanning(true);
    setError(null);
    try {
      const res = await api.scanLibrary();
      setScanResult(res);
      const fs = await api.getFsStatus();
      setFsStatus(fs);
      onLibraryChanged();
      showToast(
        `Scan terminé : +${res.added_games} ajoutées, ${res.updated_games} MAJ, ${res.removed_games} supprimées (${res.total_games} total).`
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur lors du scan');
    } finally {
      setScanning(false);
    }
  };

  const handleBatchScrape = async () => {
    setBatchScraping(true);
    setError(null);
    try {
      const res = await api.batchScrape(undefined, true);
      showToast(res.message);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur batch scraping');
    } finally {
      setBatchScraping(false);
    }
  };

  const handleCreateUser = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    try {
      await api.createUser(newUsername, newPassword, newRole);
      setNewUsername('');
      setNewPassword('');
      setNewRole('user');
      setUsers(await api.listUsers());
      showToast('Utilisateur créé !');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur création utilisateur');
    }
  };

  const handleDeleteUser = async (id: number, uname: string) => {
    if (!window.confirm(`Supprimer l’utilisateur "${uname}" ?`)) return;
    try {
      await api.deleteUser(id);
      setUsers(await api.listUsers());
      showToast(`Utilisateur ${uname} supprimé.`);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur suppression');
    }
  };

  if (!settings) {
    return (
      <div className="py-16 flex justify-center">
        <Loader2 className="w-8 h-8 text-violet-400 animate-spin" />
      </div>
    );
  }

  return (
    <div className="space-y-6 max-w-5xl">
      <div>
        <h1 className="text-2xl sm:text-3xl font-bold text-white">Configuration & Comptes</h1>
        <p className="text-sm text-slate-400 mt-1">
          Définissez le dossier ROMs ES-DE, vos clés ScreenScraper / RetroAchievements et gérez les comptes du réseau local.
        </p>
      </div>

      {toast && (
        <div className="px-4 py-3 rounded-xl bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 text-sm flex items-center gap-2">
          <CheckCircle2 className="w-4 h-4 shrink-0" />
          {toast}
        </div>
      )}
      {error && (
        <div className="px-4 py-3 rounded-xl bg-rose-500/15 border border-rose-500/35 text-rose-300 text-sm flex items-center gap-2">
          <XCircle className="w-4 h-4 shrink-0" />
          {error}
        </div>
      )}

      <form onSubmit={handleSave} className="space-y-6">
        {/* ES-DE Storage Section */}
        <section className="glass-card rounded-3xl p-6 space-y-5">
          <div className="flex items-center gap-3">
            <div className="w-10 h-10 rounded-xl bg-violet-500/15 border border-violet-500/30 flex items-center justify-center">
              <HardDrive className="w-5 h-5 text-violet-400" />
            </div>
            <div>
              <h2 className="text-lg font-bold text-white">Stockage & Arborescence ES-DE</h2>
              <p className="text-xs text-slate-400">
                Chemin dans le conteneur Docker (monté sur votre NAS dans docker-compose.yml).
              </p>
            </div>
          </div>

          <div className="grid grid-cols-1 md:grid-cols-3 gap-4 items-end">
            <div className="md:col-span-2">
              <label className="block text-xs font-semibold uppercase tracking-wider text-slate-400 mb-1.5">
                Emplacement des ROMs
              </label>
              <input
                type="text"
                value={settings.roms_dir}
                onChange={(e) => setSettings({ ...settings, roms_dir: e.target.value })}
                className="w-full px-4 py-2.5 rounded-xl bg-slate-950/80 border border-white/10 text-white font-mono text-sm focus:outline-none focus:border-violet-500"
              />
            </div>

            <button
              type="submit"
              disabled={saving}
              className="px-5 py-2.5 rounded-xl bg-violet-600 hover:bg-violet-500 text-white font-semibold text-sm flex items-center justify-center gap-2 transition cursor-pointer disabled:opacity-50"
            >
              {saving ? <Loader2 className="w-4 h-4 animate-spin" /> : <Save className="w-4 h-4" />}
              Enregistrer
            </button>
          </div>

          {/* FS Status bar */}
          {fsStatus && (
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-3 p-4 rounded-2xl bg-slate-950/60 border border-white/8 text-xs">
              <div>
                <div className="text-slate-500">Dossier</div>
                <div className={`font-semibold mt-0.5 ${fsStatus.exists ? 'text-emerald-400' : 'text-rose-400'}`}>
                  {fsStatus.exists ? 'Existant' : 'Introuvable'}
                </div>
              </div>
              <div>
                <div className="text-slate-500">Écriture</div>
                <div className={`font-semibold mt-0.5 ${fsStatus.writable ? 'text-emerald-400' : 'text-amber-400'}`}>
                  {fsStatus.writable ? 'Autorisée' : 'Lecture seule'}
                </div>
              </div>
              <div>
                <div className="text-slate-500">Dossiers ES-DE</div>
                <div className="font-semibold text-white mt-0.5">
                  {fsStatus.existing_esde_folders} / {fsStatus.total_esde_folders}
                </div>
              </div>
              <div>
                <div className="text-slate-500">ROMs détectées sur disque</div>
                <div className="font-semibold text-cyan-300 mt-0.5">
                  {fsStatus.detected_files_count} fichiers
                </div>
              </div>
            </div>
          )}

          {/* ES-DE Actions */}
          <div className="flex flex-wrap gap-3">
            <button
              type="button"
              onClick={handleInitEsde}
              disabled={initializing}
              className="px-4 py-2.5 rounded-xl bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/30 text-emerald-300 text-sm font-semibold flex items-center gap-2 transition cursor-pointer disabled:opacity-50"
            >
              {initializing ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : (
                <FolderPlus className="w-4 h-4" />
              )}
              Créer l’arborescence ES-DE
            </button>

            <button
              type="button"
              onClick={handleScan}
              disabled={scanning}
              className="px-4 py-2.5 rounded-xl bg-cyan-500/15 hover:bg-cyan-500/25 border border-cyan-500/30 text-cyan-300 text-sm font-semibold flex items-center gap-2 transition cursor-pointer disabled:opacity-50"
            >
              {scanning ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : (
                <FolderSync className="w-4 h-4" />
              )}
              Détecter / Scanner les ROMs existantes
            </button>

            <button
              type="button"
              onClick={handleBatchScrape}
              disabled={batchScraping}
              className="px-4 py-2.5 rounded-xl bg-violet-500/15 hover:bg-violet-500/25 border border-violet-500/30 text-violet-300 text-sm font-semibold flex items-center gap-2 transition cursor-pointer disabled:opacity-50"
            >
              {batchScraping ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : (
                <Sparkles className="w-4 h-4" />
              )}
              Scraper les jeux non scrapés
            </button>
          </div>

          {scanResult && (
            <div className="text-xs text-slate-300 bg-slate-950/60 border border-white/10 rounded-xl p-3 font-mono">
              Systèmes scannés : {scanResult.scanned_systems} • Ajoutés : {scanResult.added_games} • Mis à jour : {scanResult.updated_games} • Supprimés : {scanResult.removed_games} • Total DB : {scanResult.total_games}
            </div>
          )}
        </section>

        {/* ScreenScraper & RetroAchievements */}
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
          {/* ScreenScraper */}
          <section className="glass-card rounded-3xl p-6 space-y-4">
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-3">
                <div className="w-10 h-10 rounded-xl bg-cyan-500/15 border border-cyan-500/30 flex items-center justify-center shrink-0">
                  <Sparkles className="w-5 h-5 text-cyan-400" />
                </div>
                <div>
                  <h2 className="text-base font-bold text-white">Scraper (Gratuit intégré + ScreenScraper)</h2>
                  <p className="text-xs text-slate-400">
                    Scraper gratuit actif par défaut (Hasheous + Libretro Thumbnails + Wikipedia FR). ScreenScraper est optionnel.
                  </p>
                </div>
              </div>
              {settings.ss_password_set && (
                <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-emerald-500/10 border border-emerald-500/25 text-emerald-300 text-[10px] font-semibold shrink-0">
                  <Lock className="w-3 h-3" />
                  Chiffré
                </span>
              )}
            </div>

            <div className="px-3.5 py-2.5 rounded-xl bg-emerald-500/10 border border-emerald-500/25 text-emerald-200 text-xs flex items-center gap-2">
              <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
              <span>
                <strong>Scraper gratuit actif</strong> : Hasheous (empreintes) + Libretro Thumbnails (jaquettes & captures) + Wikipedia FR (synopsis).
              </span>
            </div>

            <div className="space-y-3">
              <Field
                label="Identifiant ScreenScraper"
                value={settings.ss_user}
                onChange={(v) => setSettings({ ...settings, ss_user: v })}
                placeholder="Votre pseudo ScreenScraper"
              />
              <Field
                label="Mot de passe ScreenScraper"
                type="password"
                value={ssPasswordInput}
                onChange={setSsPasswordInput}
                placeholder={
                  settings.ss_password_set
                    ? '•••••••• (enregistré — laisser vide pour conserver)'
                    : 'Votre mot de passe ScreenScraper'
                }
              />
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className="block text-[11px] font-semibold uppercase tracking-wider text-slate-400 mb-1">
                  Langue
                </label>
                <select
                  value={settings.ss_language}
                  onChange={(e) => setSettings({ ...settings, ss_language: e.target.value })}
                  className="w-full px-3 py-2 rounded-xl bg-slate-950/80 border border-white/10 text-sm text-white"
                >
                  <option value="fr">Français (fr)</option>
                  <option value="en">English (en)</option>
                  <option value="es">Español (es)</option>
                  <option value="de">Deutsch (de)</option>
                  <option value="ja">日本語 (ja)</option>
                </select>
              </div>
              <div>
                <label className="block text-[11px] font-semibold uppercase tracking-wider text-slate-400 mb-1">
                  Région prioritaire
                </label>
                <select
                  value={settings.ss_region}
                  onChange={(e) => setSettings({ ...settings, ss_region: e.target.value })}
                  className="w-full px-3 py-2 rounded-xl bg-slate-950/80 border border-white/10 text-sm text-white"
                >
                  <option value="eu">Europe (eu)</option>
                  <option value="fr">France (fr)</option>
                  <option value="us">USA (us)</option>
                  <option value="jp">Japon (jp)</option>
                  <option value="wor">Monde (wor)</option>
                </select>
              </div>
            </div>

            <label className="flex items-center gap-2.5 text-xs text-slate-300 cursor-pointer pt-1">
              <input
                type="checkbox"
                checked={settings.auto_scrape_on_import}
                onChange={(e) =>
                  setSettings({ ...settings, auto_scrape_on_import: e.target.checked })
                }
                className="accent-violet-500"
              />
              Scraper automatiquement lors de chaque importation
            </label>

            {/* ScreenScraper Dev Keys: masked when provided via server .env */}
            {settings.ss_dev_from_env ? (
              <div className="px-3.5 py-2.5 rounded-xl bg-emerald-500/10 border border-emerald-500/25 text-emerald-200 text-xs flex items-center gap-2">
                <Lock className="w-4 h-4 text-emerald-400 shrink-0" />
                <span>
                  <strong>Clés API Développeur ScreenScraper</strong> configurées côté serveur (<code>.env</code>).
                </span>
              </div>
            ) : (
              <div className="rounded-xl bg-slate-950/50 border border-white/8 p-3 space-y-3">
                <button
                  type="button"
                  onClick={() => setShowDevKeys((v) => !v)}
                  className="w-full flex items-center justify-between text-xs text-slate-400 hover:text-slate-200 transition cursor-pointer"
                >
                  <span className="font-medium">
                    Clés API Développeur (requis par ScreenScraper API v2)
                  </span>
                  <span className="text-[11px] font-mono">
                    {settings.ss_dev_password_set ? '✓ Configurées' : showDevKeys ? 'Masquer' : 'Configurer'}
                  </span>
                </button>
                {showDevKeys && (
                  <div className="grid grid-cols-2 gap-3 pt-1">
                    <Field
                      label="Dev ID"
                      value={settings.ss_dev_id}
                      onChange={(v) => setSettings({ ...settings, ss_dev_id: v })}
                      placeholder="devid"
                    />
                    <Field
                      label="Dev Password"
                      type="password"
                      value={ssDevPasswordInput}
                      onChange={setSsDevPasswordInput}
                      placeholder={
                        settings.ss_dev_password_set
                          ? '•••••••• (chiffré)'
                          : 'devpassword'
                      }
                    />
                  </div>
                )}
              </div>
            )}

            <button
              type="button"
              onClick={handleTestScreenScraper}
              disabled={testingSs || !settings.ss_user.trim()}
              className="w-full py-2.5 px-4 rounded-xl bg-cyan-500/15 hover:bg-cyan-500/25 border border-cyan-500/35 text-cyan-200 font-semibold text-sm flex items-center justify-center gap-2 transition cursor-pointer disabled:opacity-50"
            >
              {testingSs ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : (
                <PlugZap className="w-4 h-4" />
              )}
              {testingSs ? 'Test en cours...' : 'Enregistrer & Tester la connexion'}
            </button>

            {ssTestResult && (
              <div
                className={`p-3.5 rounded-xl border text-xs space-y-1.5 ${
                  ssTestResult.ok
                    ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-200'
                    : 'bg-rose-500/10 border-rose-500/30 text-rose-200'
                }`}
              >
                <div className="flex items-center gap-2 font-semibold">
                  {ssTestResult.ok ? (
                    <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
                  ) : (
                    <XCircle className="w-4 h-4 text-rose-400 shrink-0" />
                  )}
                  <span>{ssTestResult.message}</span>
                </div>
                {ssTestResult.ok && (
                  <div className="flex flex-wrap gap-x-4 gap-y-1 text-[11px] text-emerald-300/85 font-mono pl-6">
                    {ssTestResult.username && <span>Compte : {ssTestResult.username}</span>}
                    {ssTestResult.max_threads && <span>Threads : {ssTestResult.max_threads}</span>}
                    {ssTestResult.requests_today && ssTestResult.max_requests_per_day && (
                      <span>
                        Quota : {ssTestResult.requests_today}/{ssTestResult.max_requests_per_day}
                      </span>
                    )}
                  </div>
                )}
              </div>
            )}
          </section>

          {/* IGDB API v4 (Twitch) */}
          <section className="glass-card rounded-3xl p-6 space-y-4">
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-3">
                <div className="w-10 h-10 rounded-xl bg-purple-500/15 border border-purple-500/30 flex items-center justify-center shrink-0">
                  <Database className="w-5 h-5 text-purple-400" />
                </div>
                <div>
                  <h2 className="text-base font-bold text-white">IGDB API v4 (Twitch)</h2>
                  <p className="text-xs text-slate-400">
                    Scraping complet (synopsis, notes, studios, dates) & découverte de médias HD (jaquettes, artworks, captures).
                  </p>
                </div>
              </div>
              {settings.igdb_client_secret_set && (
                <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-emerald-500/10 border border-emerald-500/25 text-emerald-300 text-[10px] font-semibold shrink-0">
                  <Lock className="w-3 h-3" />
                  Chiffré
                </span>
              )}
            </div>

            <div className="px-3.5 py-2.5 rounded-xl bg-purple-500/10 border border-purple-500/25 text-purple-200 text-xs">
              Créez une application gratuite sur{' '}
              <a
                href="https://dev.twitch.tv/console/apps"
                target="_blank"
                rel="noreferrer"
                className="underline font-semibold text-purple-100 hover:text-white"
              >
                dev.twitch.tv/console/apps
              </a>{' '}
              pour obtenir votre <strong>Client ID</strong> et <strong>Client Secret</strong>. Le token OAuth2 est géré automatiquement.
            </div>

            <div className="space-y-3">
              <Field
                label="Twitch / IGDB Client ID"
                value={settings.igdb_client_id}
                onChange={(v) => setSettings({ ...settings, igdb_client_id: v })}
                placeholder="ex: abc123def456..."
              />
              <Field
                label="Twitch / IGDB Client Secret"
                type="password"
                value={igdbSecretInput}
                onChange={setIgdbSecretInput}
                placeholder={
                  settings.igdb_client_secret_set
                    ? '•••••••• (enregistré — laisser vide pour conserver)'
                    : 'Votre Client Secret Twitch'
                }
              />
            </div>

            <button
              type="button"
              onClick={handleTestIgdb}
              disabled={testingIgdb || !settings.igdb_client_id.trim()}
              className="w-full py-2.5 px-4 rounded-xl bg-purple-500/15 hover:bg-purple-500/25 border border-purple-500/35 text-purple-200 font-semibold text-sm flex items-center justify-center gap-2 transition cursor-pointer disabled:opacity-50"
            >
              {testingIgdb ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : (
                <PlugZap className="w-4 h-4" />
              )}
              {testingIgdb ? 'Test IGDB en cours...' : 'Enregistrer & Tester IGDB'}
            </button>

            {igdbTestResult && (
              <div
                className={`p-3.5 rounded-xl border text-xs space-y-1.5 ${
                  igdbTestResult.ok
                    ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-200'
                    : 'bg-rose-500/10 border-rose-500/30 text-rose-200'
                }`}
              >
                <div className="flex items-center gap-2 font-semibold">
                  {igdbTestResult.ok ? (
                    <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
                  ) : (
                    <XCircle className="w-4 h-4 text-rose-400 shrink-0" />
                  )}
                  <span>{igdbTestResult.message}</span>
                </div>
                {igdbTestResult.ok && igdbTestResult.token_expires_in != null && (
                  <div className="text-[11px] text-emerald-300/85 font-mono pl-6">
                    Token OAuth2 valide ~{Math.round(igdbTestResult.token_expires_in / 86400)} jours (renouvellement automatique)
                  </div>
                )}
              </div>
            )}
          </section>

          {/* RetroAchievements */}
          <section className="glass-card rounded-3xl p-6 space-y-4 lg:col-span-2">
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-3">
                <div className="w-10 h-10 rounded-xl bg-amber-500/15 border border-amber-500/30 flex items-center justify-center shrink-0">
                  <Trophy className="w-5 h-5 text-amber-400" />
                </div>
                <div>
                  <h2 className="text-base font-bold text-white">RetroAchievements</h2>
                  <p className="text-xs text-slate-400">
                    Détection des succès disponibles pour chaque jeu (clé Web API sur retroachievements.org/controlpanel.php).
                  </p>
                </div>
              </div>
              {settings.ra_api_key_set && (
                <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-emerald-500/10 border border-emerald-500/25 text-emerald-300 text-[10px] font-semibold shrink-0">
                  <Lock className="w-3 h-3" />
                  Chiffrée
                </span>
              )}
            </div>

            <div className="space-y-3">
              <Field
                label="Nom d’utilisateur RA"
                value={settings.ra_username}
                onChange={(v) => setSettings({ ...settings, ra_username: v })}
                placeholder="Votre pseudo RetroAchievements"
              />
              <Field
                label="Web API Key"
                type="password"
                value={raApiKeyInput}
                onChange={setRaApiKeyInput}
                placeholder={
                  settings.ra_api_key_set
                    ? '•••••••• (enregistrée — laisser vide pour conserver)'
                    : 'Clé Web API RetroAchievements'
                }
              />
            </div>

            <label className="flex items-center gap-2.5 text-xs text-slate-300 cursor-pointer pt-1">
              <input
                type="checkbox"
                checked={settings.auto_ra_on_import}
                onChange={(e) =>
                  setSettings({ ...settings, auto_ra_on_import: e.target.checked })
                }
                className="accent-amber-500"
              />
              Vérifier automatiquement les RetroAchievements lors de l’importation
            </label>

            <div className="pt-2">
              <button
                type="submit"
                disabled={saving}
                className="w-full py-2.5 rounded-xl bg-gradient-to-r from-violet-600 to-indigo-600 hover:from-violet-500 hover:to-indigo-500 text-white font-semibold text-sm flex items-center justify-center gap-2 transition cursor-pointer disabled:opacity-50"
              >
                <KeyRound className="w-4 h-4" />
                Enregistrer tous les paramètres
              </button>
            </div>
          </section>
        </div>
      </form>

      {/* Docker Auto-Update Card (Forgejo) */}
      <section className="glass-card rounded-3xl p-6 space-y-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="w-10 h-10 rounded-xl bg-emerald-500/15 border border-emerald-500/30 flex items-center justify-center shrink-0">
              <Package className="w-5 h-5 text-emerald-400" />
            </div>
            <div>
              <h2 className="text-lg font-bold text-white">Mises à jour Docker (Forgejo)</h2>
              <p className="text-xs text-slate-400">
                Vérification automatique de l&apos;image{' '}
                <code className="font-mono text-slate-300">
                  {updateStatus?.image || 'forgejo.chomiam.ovh/chomiam/romvault:latest'}
                </code>
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={handleCheckDockerUpdate}
              disabled={checkingUpdate}
              className="px-3.5 py-2 rounded-xl bg-white/8 hover:bg-white/14 border border-white/12 text-white text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${checkingUpdate ? 'animate-spin' : ''}`} />
              {checkingUpdate ? 'Vérification…' : 'Vérifier maintenant'}
            </button>

            {updateStatus?.update_available && (
              <button
                type="button"
                onClick={() => emitUpdateSync({ status: updateStatus, openModal: true })}
                className="px-3.5 py-2 rounded-xl bg-gradient-to-r from-emerald-600 to-cyan-600 hover:from-emerald-500 hover:to-cyan-500 text-white text-xs font-semibold flex items-center gap-1.5 shadow-md shadow-emerald-500/20 transition cursor-pointer"
              >
                <ArrowDownToLine className="w-3.5 h-3.5" />
                Appliquer la mise à jour
              </button>
            )}
          </div>
        </div>

        {updateStatus && (
          <div className="space-y-3">
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-3 p-4 rounded-2xl bg-slate-950/60 border border-white/8 text-xs">
              <div>
                <div className="text-slate-500">Version actuelle</div>
                <div className="font-semibold text-white mt-0.5 font-mono">
                  v{updateStatus.current_version} ({updateStatus.current_git_sha})
                </div>
              </div>
              <div>
                <div className="text-slate-500">Digest local</div>
                <div
                  className="font-semibold text-slate-200 mt-0.5 font-mono truncate"
                  title={updateStatus.current_digest || undefined}
                >
                  {updateStatus.current_digest
                    ? `sha256:${updateStatus.current_digest.replace(/^sha256:/, '').slice(0, 12)}`
                    : 'Build local'}
                </div>
              </div>
              <div>
                <div className="text-slate-500">Socket Docker</div>
                <div
                  className={`font-semibold mt-0.5 ${
                    updateStatus.docker_available ? 'text-emerald-400' : 'text-amber-400'
                  }`}
                >
                  {updateStatus.docker_available ? 'Connecté' : 'Indisponible'}
                </div>
              </div>
              <div>
                <div className="text-slate-500">Statut Forgejo</div>
                <div
                  className={`font-semibold mt-0.5 ${
                    updateStatus.update_available
                      ? 'text-emerald-400'
                      : updateStatus.registry_image_published
                      ? 'text-cyan-300'
                      : 'text-slate-400'
                  }`}
                >
                  {updateStatus.update_available
                    ? 'Mise à jour dispo'
                    : updateStatus.registry_image_published
                    ? 'À jour'
                    : 'Non publiée'}
                </div>
              </div>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-slate-400 px-1">
              <span>
                Dernière vérification :{' '}
                <strong className="text-slate-300">
                  {updateStatus.last_checked_at
                    ? new Date(updateStatus.last_checked_at).toLocaleString('fr-FR')
                    : 'En attente'}
                </strong>{' '}
                (auto toutes les {Math.round(updateStatus.check_interval_secs / 60)} min)
              </span>
              {updateStatus.latest_commit_sha && updateStatus.latest_commit_message && (
                <span className="flex items-center gap-1.5 text-slate-300 truncate max-w-md">
                  <GitBranch className="w-3.5 h-3.5 text-cyan-400 shrink-0" />
                  <code className="text-cyan-300">{updateStatus.latest_commit_sha}</code>
                  <span className="truncate">{updateStatus.latest_commit_message}</span>
                </span>
              )}
            </div>

            {updateStatus.docker_error && !updateStatus.docker_available && (
              <div className="px-3.5 py-2.5 rounded-xl bg-amber-500/10 border border-amber-500/25 text-amber-200 text-xs">
                {updateStatus.docker_error}
              </div>
            )}
          </div>
        )}
      </section>

      {/* Account Management */}
      <section className="glass-card rounded-3xl p-6 space-y-5">
        <div className="flex items-center gap-3">
          <div className="w-10 h-10 rounded-xl bg-indigo-500/15 border border-indigo-500/30 flex items-center justify-center">
            <Users className="w-5 h-5 text-indigo-400" />
          </div>
          <div>
            <h2 className="text-lg font-bold text-white">Gestion des comptes</h2>
            <p className="text-xs text-slate-400">
              Ajoutez des utilisateurs pour votre réseau local (les admins peuvent configurer le NAS et supprimer des ROMs).
            </p>
          </div>
        </div>

        <form onSubmit={handleCreateUser} className="grid grid-cols-1 sm:grid-cols-4 gap-3">
          <input
            type="text"
            required
            minLength={3}
            value={newUsername}
            onChange={(e) => setNewUsername(e.target.value)}
            placeholder="Nouveau nom d'utilisateur"
            className="px-3.5 py-2.5 rounded-xl bg-slate-950/80 border border-white/10 text-sm text-white placeholder-slate-500"
          />
          <input
            type="password"
            required
            minLength={6}
            value={newPassword}
            onChange={(e) => setNewPassword(e.target.value)}
            placeholder="Mot de passe (min 6 car.)"
            className="px-3.5 py-2.5 rounded-xl bg-slate-950/80 border border-white/10 text-sm text-white placeholder-slate-500"
          />
          <select
            value={newRole}
            onChange={(e) => setNewRole(e.target.value as 'user' | 'admin')}
            className="px-3.5 py-2.5 rounded-xl bg-slate-950/80 border border-white/10 text-sm text-white"
          >
            <option value="user">Utilisateur standard</option>
            <option value="admin">Administrateur</option>
          </select>
          <button
            type="submit"
            className="px-4 py-2.5 rounded-xl bg-indigo-600 hover:bg-indigo-500 text-white font-semibold text-sm flex items-center justify-center gap-2 transition cursor-pointer"
          >
            <UserPlus className="w-4 h-4" />
            Ajouter
          </button>
        </form>

        <div className="divide-y divide-white/8 rounded-2xl bg-slate-950/50 border border-white/8 overflow-hidden">
          {users.map((u) => (
            <div key={u.id} className="flex items-center justify-between px-4 py-3 text-sm">
              <div className="flex items-center gap-3">
                <div className="w-8 h-8 rounded-lg bg-white/8 flex items-center justify-center font-bold text-violet-300 uppercase">
                  {u.username[0]}
                </div>
                <div>
                  <div className="font-semibold text-white flex items-center gap-2">
                    {u.username}
                    {u.id === currentUser.id && (
                      <span className="text-[10px] px-2 py-0.5 rounded-full bg-white/10 text-slate-300">
                        Vous
                      </span>
                    )}
                  </div>
                  <div className="text-[11px] text-slate-500">
                    Créé le {new Date(u.created_at).toLocaleDateString('fr-FR')}
                  </div>
                </div>
              </div>

              <div className="flex items-center gap-3">
                <span
                  className={`px-2.5 py-0.5 rounded-full text-xs font-semibold flex items-center gap-1 ${
                    u.role === 'admin'
                      ? 'bg-violet-500/20 text-violet-300 border border-violet-500/30'
                      : 'bg-slate-800 text-slate-300'
                  }`}
                >
                  {u.role === 'admin' && <Shield className="w-3 h-3" />}
                  {u.role === 'admin' ? 'Admin' : 'Utilisateur'}
                </span>

                {u.id !== currentUser.id && (
                  <button
                    onClick={() => handleDeleteUser(u.id, u.username)}
                    className="p-1.5 rounded-lg hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 transition cursor-pointer"
                    title="Supprimer ce compte"
                  >
                    <Trash2 className="w-4 h-4" />
                  </button>
                )}
              </div>
            </div>
          ))}
        </div>
      </section>
    </div>
  );
};

const Field: React.FC<{
  label: string;
  value: string;
  onChange: (v: string) => void;
  placeholder?: string;
  type?: string;
}> = ({ label, value, onChange, placeholder, type = 'text' }) => (
  <div>
    <label className="block text-[11px] font-semibold uppercase tracking-wider text-slate-400 mb-1">
      {label}
    </label>
    <input
      type={type}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      placeholder={placeholder}
      className="w-full px-3 py-2 rounded-xl bg-slate-950/80 border border-white/10 text-sm text-white placeholder-slate-600 focus:outline-none focus:border-violet-500"
    />
  </div>
);
