import React, { useCallback, useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  Database,
  ExternalLink,
  FileText,
  Flame,
  Gamepad2,
  Image as ImageIcon,
  Layers,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  Sparkles,
  Square,
  Wand2,
  XCircle,
  Zap,
} from 'lucide-react';
import { api } from '../api';
import type {
  ScrapeBatchState,
  ScrapeMode,
  ScrapeOverviewResponse,
} from '../types';
import { ConsoleArtwork } from './ConsoleArtwork';

interface Props {
  batchState: ScrapeBatchState | null;
  onBatchStateChange: (s: ScrapeBatchState) => void;
  onOpenGame: (gameId: number) => void;
  onLibraryChanged: () => void;
}

function formatDuration(secs: number | null | undefined): string {
  if (secs == null || secs <= 0) return '—';
  const m = Math.floor(secs / 60);
  const s = Math.floor(secs % 60);
  if (m >= 60) {
    const h = Math.floor(m / 60);
    return `${h}h ${m % 60}m`;
  }
  return m > 0 ? `${m}m ${s.toString().padStart(2, '0')}s` : `${s}s`;
}

function sourceBadgeStyle(source: string): string {
  if (source.includes('ScreenScraper') && source.includes('IGDB')) {
    return 'bg-gradient-to-r from-cyan-500/20 to-purple-500/20 border-cyan-400/40 text-cyan-200';
  }
  if (source.includes('ScreenScraper')) {
    return 'bg-cyan-500/15 border-cyan-500/35 text-cyan-300';
  }
  if (source.includes('IGDB')) {
    return 'bg-purple-500/15 border-purple-500/35 text-purple-300';
  }
  if (source === 'Erreur') {
    return 'bg-rose-500/15 border-rose-500/35 text-rose-300';
  }
  return 'bg-slate-800/80 border-white/10 text-slate-300';
}

export const ScrapingView: React.FC<Props> = ({
  batchState,
  onBatchStateChange,
  onOpenGame,
  onLibraryChanged,
}) => {
  const [overview, setOverview] = useState<ScrapeOverviewResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [mode, setMode] = useState<ScrapeMode>('missing_only');
  const [selectedSystem, setSelectedSystem] = useState<string>('all');
  const [launching, setLaunching] = useState(false);
  const [actionBusy, setActionBusy] = useState(false);
  const [feedTab, setFeedTab] = useState<'live' | 'errors'>('live');
  const [bannerMsg, setBannerMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const loadOverview = useCallback(async () => {
    try {
      const ov = await api.getScrapeOverview();
      setOverview(ov);
      onBatchStateChange(ov.batch);
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur chargement du centre de scraping');
    } finally {
      setLoading(false);
    }
  }, [onBatchStateChange]);

  useEffect(() => {
    loadOverview();
  }, [loadOverview]);

  // Refresh overview stats periodically while running or right after completion
  const activeBatch = batchState || overview?.batch || null;
  const isRunning = activeBatch?.status === 'running';
  const isPaused = activeBatch?.status === 'paused';
  const isActive = isRunning || isPaused;

  useEffect(() => {
    if (!isActive) return;
    const t = setInterval(() => {
      loadOverview();
    }, 4000);
    return () => clearInterval(t);
  }, [isActive, loadOverview]);

  // Auto-refresh overview when run transitions to completed/cancelled
  const prevStatusRef = React.useRef<string | undefined>(undefined);
  useEffect(() => {
    const st = activeBatch?.status;
    if (
      prevStatusRef.current &&
      (prevStatusRef.current === 'running' || prevStatusRef.current === 'paused') &&
      (st === 'completed' || st === 'cancelled')
    ) {
      loadOverview();
      onLibraryChanged();
    }
    prevStatusRef.current = st;
  }, [activeBatch?.status, loadOverview, onLibraryChanged]);

  const handleStart = async (overrideMode?: ScrapeMode, overrideSystem?: string) => {
    const targetMode = overrideMode ?? mode;
    const targetSys = overrideSystem ?? selectedSystem;
    setLaunching(true);
    setErrorMsg(null);
    setBannerMsg(null);
    try {
      const res = await api.startScrapeBatch({
        mode: targetMode,
        system_id: targetSys === 'all' ? null : targetSys,
      });
      if (res.state) {
        onBatchStateChange(res.state);
      }
      if (res.queued === 0) {
        setBannerMsg(res.message || 'Tous les jeux ciblés sont déjà complets !');
      } else {
        setBannerMsg(`Scraping lancé pour ${res.queued} jeu${res.queued > 1 ? 'x' : ''} !`);
        setFeedTab('live');
      }
      await loadOverview();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Impossible de lancer le scraping');
    } finally {
      setLaunching(false);
    }
  };

  const handlePauseToggle = async () => {
    setActionBusy(true);
    try {
      const st = await api.pauseScrapeBatch();
      onBatchStateChange(st);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Erreur pause/reprise');
    } finally {
      setActionBusy(false);
    }
  };

  const handleCancel = async () => {
    setActionBusy(true);
    try {
      const st = await api.cancelScrapeBatch();
      onBatchStateChange(st);
      await loadOverview();
      onLibraryChanged();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Erreur annulation');
    } finally {
      setActionBusy(false);
    }
  };

  const handleRetryErrors = async () => {
    setLaunching(true);
    setErrorMsg(null);
    setBannerMsg(null);
    try {
      const res = await api.retryScrapeErrors();
      if (res.state) {
        onBatchStateChange(res.state);
      }
      setBannerMsg(
        res.queued > 0
          ? `Relance de ${res.queued} jeu${res.queued > 1 ? 'x' : ''} en erreur !`
          : res.message || 'Aucune erreur à relancer.'
      );
      setFeedTab('live');
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : 'Erreur lors de la relance');
    } finally {
      setLaunching(false);
    }
  };

  if (loading && !overview) {
    return (
      <div className="py-24 flex flex-col items-center justify-center gap-3 text-slate-400">
        <Loader2 className="w-8 h-8 animate-spin text-violet-400" />
        <span className="text-sm">Chargement du Centre de Scraping...</span>
      </div>
    );
  }

  const totalGames = overview?.total_games ?? 0;
  const scrapedGames = overview?.scraped_games ?? 0;
  const withBox = overview?.with_box_art ?? 0;
  const withDesc = overview?.with_description ?? 0;
  const withFanart = overview?.with_fanart ?? 0;
  const coveragePct = totalGames > 0 ? Math.round((scrapedGames / totalGames) * 100) : 0;

  // Estimate target count for the selected mode + console
  const selectedConsoleCov = overview?.consoles.find((c) => c.system_id === selectedSystem);
  const estimatedTargets =
    mode === 'missing_only'
      ? selectedConsoleCov
        ? selectedConsoleCov.incomplete_games
        : overview?.incomplete_games ?? 0
      : selectedConsoleCov
      ? selectedConsoleCov.total_games
      : totalGames;

  const progressPct =
    activeBatch && activeBatch.total > 0
      ? Math.min(100, Math.round((activeBatch.processed / activeBatch.total) * 100))
      : 0;

  // SVG Ring metrics
  const ringRadius = 42;
  const ringCircumference = 2 * Math.PI * ringRadius;
  const ringOffset = ringCircumference * (1 - coveragePct / 100);

  return (
    <div className="space-y-6 pb-10">
      {/* Hero Banner with Coverage Ring & Active Engines */}
      <div className="relative overflow-hidden rounded-3xl glass-card p-6 sm:p-8 border border-white/10">
        <div className="pointer-events-none absolute -top-28 -right-20 w-96 h-96 rounded-full bg-violet-600/25 blur-[110px]" />
        <div className="pointer-events-none absolute -bottom-24 left-1/4 w-80 h-80 rounded-full bg-cyan-500/15 blur-[100px]" />

        <div className="relative z-10 flex flex-col lg:flex-row lg:items-center justify-between gap-6">
          <div className="space-y-3">
            <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-gradient-to-r from-violet-500/20 to-cyan-500/20 border border-violet-400/30 text-violet-200 text-xs font-semibold">
              <Wand2 className="w-3.5 h-3.5 text-cyan-300" />
              Moteur Multi-Sources Automatisé
            </div>
            <h1 className="text-2xl sm:text-3xl font-bold text-white tracking-tight">
              Centre de Scraping
            </h1>
            <p className="text-sm text-slate-400 max-w-2xl">
              Enrichissez automatiquement toute votre bibliothèque en fusionnant{' '}
              <span className="text-cyan-300 font-medium">ScreenScraper API v2</span>,{' '}
              <span className="text-purple-300 font-medium">IGDB HD</span> et les sources libres — avec
              suivi temps réel, gestion des erreurs et respect strict des limites API.
            </p>

            {/* Live Sources Status Pills */}
            <div className="flex flex-wrap items-center gap-2 pt-1">
              <SourcePill
                label="ScreenScraper API v2"
                active={overview?.sources.screenscraper_ready ?? false}
                detail={
                  (overview?.sources.ss_cooldown_secs ?? 0) > 0
                    ? `Pause CGU ${overview?.sources.ss_cooldown_secs}s`
                    : overview?.sources.screenscraper_ready
                    ? 'Connecté • 1,2s/req'
                    : 'Non configuré'
                }
                warn={(overview?.sources.ss_cooldown_secs ?? 0) > 0}
                color="cyan"
              />
              <SourcePill
                label="IGDB API v4"
                active={overview?.sources.igdb_ready ?? false}
                detail={overview?.sources.igdb_ready ? 'Connecté • HD 1080p' : 'Optionnel'}
                color="purple"
              />
              <SourcePill
                label="Hasheous + Libretro + Wiki"
                active={true}
                detail="Actif (Fallback)"
                color="emerald"
              />
            </div>
          </div>

          {/* Animated SVG Coverage Ring */}
          <div className="flex items-center gap-5 shrink-0 bg-slate-950/60 border border-white/10 rounded-2xl px-5 py-4 backdrop-blur-md">
            <div className="relative w-24 h-24 flex items-center justify-center">
              <svg className="w-24 h-24 -rotate-90" viewBox="0 0 100 100">
                <defs>
                  <linearGradient id="scrapeRingGrad" x1="0%" y1="0%" x2="100%" y2="100%">
                    <stop offset="0%" stopColor="#8b5cf6" />
                    <stop offset="50%" stopColor="#06b6d4" />
                    <stop offset="100%" stopColor="#10b981" />
                  </linearGradient>
                </defs>
                <circle
                  cx="50"
                  cy="50"
                  r={ringRadius}
                  fill="none"
                  stroke="rgba(255,255,255,0.08)"
                  strokeWidth="8"
                />
                <circle
                  cx="50"
                  cy="50"
                  r={ringRadius}
                  fill="none"
                  stroke="url(#scrapeRingGrad)"
                  strokeWidth="8"
                  strokeLinecap="round"
                  strokeDasharray={ringCircumference}
                  strokeDashoffset={ringOffset}
                  className="transition-all duration-700"
                />
              </svg>
              <div className="absolute inset-0 flex flex-col items-center justify-center">
                <span className="text-xl font-bold text-white font-display">{coveragePct}%</span>
                <span className="text-[10px] text-slate-400 uppercase tracking-wider">Scrapés</span>
              </div>
            </div>
            <div className="space-y-1 text-xs">
              <div className="text-slate-400">Couverture globale</div>
              <div className="text-lg font-bold text-white">
                {scrapedGames} <span className="text-slate-500 font-normal">/ {totalGames}</span>
              </div>
              <div className="text-[11px] text-amber-300/90">
                {overview?.incomplete_games ?? 0} fiche{(overview?.incomplete_games ?? 0) > 1 ? 's' : ''} à compléter
              </div>
            </div>
          </div>
        </div>
      </div>

      {/* Feedback alerts */}
      {bannerMsg && (
        <div className="px-4 py-3 rounded-2xl bg-emerald-500/10 border border-emerald-500/30 text-emerald-200 text-sm flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
            <span>{bannerMsg}</span>
          </div>
          <button
            onClick={() => setBannerMsg(null)}
            className="text-xs text-emerald-300/70 hover:text-white cursor-pointer"
          >
            OK
          </button>
        </div>
      )}
      {errorMsg && (
        <div className="px-4 py-3 rounded-2xl bg-rose-500/10 border border-rose-500/30 text-rose-200 text-sm flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <AlertTriangle className="w-4 h-4 text-rose-400 shrink-0" />
            <span>{errorMsg}</span>
          </div>
          <button
            onClick={() => setErrorMsg(null)}
            className="text-xs text-rose-300/70 hover:text-white cursor-pointer"
          >
            Fermer
          </button>
        </div>
      )}

      {/* 4 Coverage KPI Cards */}
      <div className="grid grid-cols-2 lg:grid-cols-4 gap-4">
        <CoverageKpi
          icon={<Sparkles className="w-4 h-4 text-violet-400" />}
          label="Jeux scrapés"
          count={scrapedGames}
          total={totalGames}
          gradient="from-violet-500 to-indigo-500"
        />
        <CoverageKpi
          icon={<ImageIcon className="w-4 h-4 text-cyan-400" />}
          label="Jaquettes"
          count={withBox}
          total={totalGames}
          gradient="from-cyan-500 to-sky-500"
        />
        <CoverageKpi
          icon={<FileText className="w-4 h-4 text-emerald-400" />}
          label="Synopsis"
          count={withDesc}
          total={totalGames}
          gradient="from-emerald-500 to-teal-500"
        />
        <CoverageKpi
          icon={<Layers className="w-4 h-4 text-fuchsia-400" />}
          label="Fanarts HD"
          count={withFanart}
          total={totalGames}
          gradient="from-fuchsia-500 to-pink-500"
        />
      </div>

      {/* Live Active Run Panel (shown whenever a batch is running, paused, or just finished) */}
      {activeBatch && activeBatch.status !== 'idle' && (
        <div
          className={`relative overflow-hidden rounded-3xl glass-card p-6 border transition-all ${
            isRunning
              ? 'border-violet-500/45 shadow-[0_0_40px_rgba(139,92,246,0.18)]'
              : isPaused
              ? 'border-amber-500/40'
              : activeBatch.status === 'completed'
              ? 'border-emerald-500/35'
              : 'border-white/15'
          }`}
        >
          <div className="flex flex-col lg:flex-row lg:items-center justify-between gap-4 mb-4">
            <div className="flex items-center gap-3">
              <div
                className={`w-11 h-11 rounded-2xl flex items-center justify-center shrink-0 ${
                  isRunning
                    ? 'bg-violet-500/20 border border-violet-500/40 text-violet-300'
                    : isPaused
                    ? 'bg-amber-500/20 border border-amber-500/40 text-amber-300'
                    : activeBatch.status === 'completed'
                    ? 'bg-emerald-500/20 border border-emerald-500/40 text-emerald-300'
                    : 'bg-slate-800 border border-white/10 text-slate-300'
                }`}
              >
                {isRunning ? (
                  <Loader2 className="w-5 h-5 animate-spin" />
                ) : isPaused ? (
                  <Pause className="w-5 h-5" />
                ) : activeBatch.status === 'completed' ? (
                  <CheckCircle2 className="w-5 h-5" />
                ) : (
                  <Square className="w-5 h-5" />
                )}
              </div>
              <div>
                <div className="flex items-center gap-2">
                  <h2 className="text-base font-bold text-white">
                    {isRunning
                      ? 'Scraping en cours...'
                      : isPaused
                      ? 'Scraping en pause'
                      : activeBatch.status === 'completed'
                      ? 'Scraping terminé'
                      : 'Scraping annulé'}
                  </h2>
                  <span className="px-2 py-0.5 rounded-md bg-white/8 text-[11px] font-mono text-slate-300">
                    {activeBatch.mode === 'missing_only'
                      ? 'Absents uniquement'
                      : activeBatch.mode === 'overwrite_metadata'
                      ? 'Métadonnées remplacées'
                      : 'Remplacement complet'}
                  </span>
                </div>
                <p className="text-xs text-slate-400 mt-0.5">
                  {activeBatch.processed} / {activeBatch.total} traités ({progressPct}%)
                  {isActive && activeBatch.eta_seconds != null && activeBatch.eta_seconds > 0 && (
                    <> • Temps restant estimé : <strong className="text-slate-200">{formatDuration(activeBatch.eta_seconds)}</strong></>
                  )}
                </p>
              </div>
            </div>

            {/* Action buttons */}
            <div className="flex flex-wrap items-center gap-2">
              {isActive ? (
                <>
                  <button
                    type="button"
                    onClick={handlePauseToggle}
                    disabled={actionBusy}
                    className="px-3.5 py-2 rounded-xl bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/35 text-amber-200 text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer"
                  >
                    {isPaused ? <Play className="w-3.5 h-3.5" /> : <Pause className="w-3.5 h-3.5" />}
                    {isPaused ? 'Reprendre' : 'Pause'}
                  </button>
                  <button
                    type="button"
                    onClick={handleCancel}
                    disabled={actionBusy}
                    className="px-3.5 py-2 rounded-xl bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/35 text-rose-200 text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer"
                  >
                    <Square className="w-3.5 h-3.5" />
                    Arrêter
                  </button>
                </>
              ) : (
                activeBatch.errors.length > 0 && (
                  <button
                    type="button"
                    onClick={handleRetryErrors}
                    disabled={launching}
                    className="px-3.5 py-2 rounded-xl bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/35 text-amber-200 text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer"
                  >
                    <RotateCcw className="w-3.5 h-3.5" />
                    Relancer les {activeBatch.errors.length} erreur{activeBatch.errors.length > 1 ? 's' : ''}
                  </button>
                )
              )}
            </div>
          </div>

          {/* Progress Bar */}
          <div className="h-3 rounded-full bg-slate-950/90 border border-white/10 overflow-hidden mb-4">
            <div
              className={`h-full rounded-full transition-all duration-500 ${
                isPaused
                  ? 'bg-amber-500'
                  : activeBatch.status === 'completed'
                  ? 'bg-gradient-to-r from-emerald-500 to-teal-400'
                  : 'bg-gradient-to-r from-violet-600 via-cyan-500 to-emerald-400'
              }`}
              style={{ width: `${progressPct}%` }}
            />
          </div>

          {/* Current game + Counters */}
          <div className="flex flex-col md:flex-row md:items-center justify-between gap-4">
            {activeBatch.current_game ? (
              <div className="flex items-center gap-3 min-w-0 bg-slate-950/60 border border-white/10 rounded-xl px-3.5 py-2">
                <div className="w-8 h-10 rounded-md overflow-hidden bg-slate-900 border border-white/10 flex items-center justify-center shrink-0">
                  {activeBatch.current_game.box_art_url ? (
                    <img
                      src={activeBatch.current_game.box_art_url}
                      alt=""
                      className="w-full h-full object-contain"
                    />
                  ) : (
                    <Gamepad2 className="w-4 h-4 text-violet-400 animate-pulse" />
                  )}
                </div>
                <div className="min-w-0">
                  <div className="text-[10px] uppercase tracking-wider text-violet-300 font-semibold">
                    Traitement en cours • {activeBatch.current_game.system_id.toUpperCase()}
                  </div>
                  <div className="text-sm font-semibold text-white truncate">
                    {activeBatch.current_game.title}
                  </div>
                </div>
              </div>
            ) : (
              <div className="text-xs text-slate-400">
                {activeBatch.finished_at
                  ? `Terminé à ${new Date(activeBatch.finished_at).toLocaleTimeString('fr-FR')}`
                  : 'Prêt'}
              </div>
            )}

            <div className="flex items-center gap-3 text-xs font-semibold shrink-0">
              <span className="px-2.5 py-1 rounded-lg bg-emerald-500/15 border border-emerald-500/30 text-emerald-300 flex items-center gap-1.5">
                <CheckCircle2 className="w-3.5 h-3.5" />
                {activeBatch.succeeded} réussis
              </span>
              <span className="px-2.5 py-1 rounded-lg bg-amber-500/15 border border-amber-500/30 text-amber-300 flex items-center gap-1.5">
                <AlertTriangle className="w-3.5 h-3.5" />
                {activeBatch.not_found} introuvables
              </span>
              <span className="px-2.5 py-1 rounded-lg bg-rose-500/15 border border-rose-500/30 text-rose-300 flex items-center gap-1.5">
                <XCircle className="w-3.5 h-3.5" />
                {activeBatch.failed} erreurs
              </span>
            </div>
          </div>
        </div>
      )}

      {/* Launch Control Panel */}
      <div className="glass-card rounded-3xl p-6 border border-white/10 space-y-5">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div>
            <h2 className="text-lg font-bold text-white flex items-center gap-2">
              <Zap className="w-5 h-5 text-violet-400" />
              Configurer & Lancer un Scraping Automatisé
            </h2>
            <p className="text-xs text-slate-400 mt-0.5">
              Choisissez la stratégie de mise à jour et la portée avant de démarrer.
            </p>
          </div>
          <button
            type="button"
            onClick={loadOverview}
            className="px-3 py-1.5 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-xs text-slate-300 flex items-center gap-1.5 transition cursor-pointer w-fit"
          >
            <RefreshCw className="w-3.5 h-3.5" />
            Actualiser les stats
          </button>
        </div>

        {/* 3 Mode Cards */}
        <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
          <ModeCard
            selected={mode === 'missing_only'}
            onClick={() => setMode('missing_only')}
            badge="Recommandé"
            accent="emerald"
            icon={<Sparkles className="w-5 h-5" />}
            title="Compléter les absents"
            description="Conserve vos fiches et jaquettes existantes. Complète uniquement les jeux non scrapés ou les champs/médias manquants."
          />
          <ModeCard
            selected={mode === 'overwrite_metadata'}
            onClick={() => setMode('overwrite_metadata')}
            badge="Textes & Notes"
            accent="cyan"
            icon={<Database className="w-5 h-5" />}
            title="Remplacer les métadonnées"
            description="Réécrit titre, synopsis FR, genres, notes, studios, dates et régions/langues. Télécharge uniquement les médias manquants."
          />
          <ModeCard
            selected={mode === 'overwrite_all'}
            onClick={() => setMode('overwrite_all')}
            badge="Full Refresh HD"
            accent="fuchsia"
            icon={<Flame className="w-5 h-5" />}
            title="Tout remplacer (Métadonnées + Médias)"
            description="Réécrit toutes les métadonnées ET remplace toutes les jaquettes, captures, fanarts HD et wheels par les meilleures sources."
          />
        </div>

        {/* Scope Selector + Launch CTA */}
        <div className="flex flex-col md:flex-row md:items-center justify-between gap-4 pt-2 border-t border-white/8">
          <div className="flex flex-wrap items-center gap-3">
            <label className="text-xs font-semibold text-slate-400 uppercase tracking-wider">
              Portée :
            </label>
            <select
              value={selectedSystem}
              onChange={(e) => setSelectedSystem(e.target.value)}
              disabled={isActive}
              className="px-3.5 py-2.5 rounded-xl bg-slate-950/80 border border-white/15 text-sm text-white focus:outline-none focus:border-violet-500/60 cursor-pointer min-w-[230px]"
            >
              <option value="all" className="bg-slate-900">
                Toutes les consoles ({totalGames} jeux)
              </option>
              {(overview?.consoles ?? []).map((c) => (
                <option key={c.system_id} value={c.system_id} className="bg-slate-900">
                  {c.name} ({c.total_games} jeux • {c.incomplete_games} à compléter)
                </option>
              ))}
            </select>

            <div className="flex items-center gap-2 text-xs text-slate-300 bg-slate-950/60 border border-white/10 rounded-xl px-3 py-2">
              <Clock className="w-3.5 h-3.5 text-cyan-400" />
              <span>
                <strong className="text-white">{estimatedTargets}</strong> jeu
                {estimatedTargets > 1 ? 'x' : ''} ciblé{estimatedTargets > 1 ? 's' : ''} (~
                {formatDuration(estimatedTargets * 2)})
              </span>
            </div>
          </div>

          <button
            type="button"
            onClick={() => handleStart()}
            disabled={launching || isActive || estimatedTargets === 0}
            className="px-6 py-3 rounded-xl bg-gradient-to-r from-violet-600 via-indigo-600 to-cyan-600 hover:from-violet-500 hover:via-indigo-500 hover:to-cyan-500 text-white font-semibold text-sm shadow-lg shadow-violet-600/25 flex items-center justify-center gap-2 transition cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed"
          >
            {launching ? (
              <Loader2 className="w-4 h-4 animate-spin" />
            ) : (
              <Play className="w-4 h-4 fill-current" />
            )}
            {isActive
              ? 'Scraping déjà en cours...'
              : estimatedTargets === 0
              ? 'Bibliothèque déjà complète'
              : `Lancer le scraping (${estimatedTargets})`}
          </button>
        </div>
      </div>

      {/* Two-column lower section: Console Breakdown + Live Feed / Error Manager */}
      <div className="grid grid-cols-1 xl:grid-cols-12 gap-6">
        {/* Per-console quick coverage (5 cols) */}
        <div className="xl:col-span-5 glass-card rounded-3xl p-5 border border-white/10 space-y-4">
          <div className="flex items-center justify-between">
            <h3 className="text-sm font-bold text-white uppercase tracking-wider">
              Couverture par console
            </h3>
            <span className="text-xs text-slate-400">
              {overview?.consoles.length ?? 0} consoles actives
            </span>
          </div>

          <div className="space-y-2.5 max-h-[460px] overflow-y-auto pr-1">
            {(overview?.consoles ?? []).map((c) => {
              const completeCount = Math.max(0, c.total_games - c.incomplete_games);
              const pct = c.total_games > 0 ? Math.round((completeCount / c.total_games) * 100) : 100;
              return (
                <div
                  key={c.system_id}
                  className="p-3 rounded-2xl bg-slate-950/55 border border-white/8 hover:border-white/15 transition space-y-2"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2.5 min-w-0">
                      <div className="w-10 h-8 rounded-lg bg-slate-900/90 border border-white/10 p-1 flex items-center justify-center shrink-0">
                        <ConsoleArtwork
                          systemId={c.system_id}
                          accentColor={c.accent_color}
                          className="w-full h-full"
                        />
                      </div>
                      <div className="min-w-0">
                        <div className="text-xs font-bold text-white truncate">{c.name}</div>
                        <div className="text-[11px] text-slate-400">
                          {completeCount}/{c.total_games} complets
                          {c.missing_box > 0 && ` • ${c.missing_box} sans jaquette`}
                        </div>
                      </div>
                    </div>

                    <button
                      type="button"
                      disabled={isActive || launching}
                      onClick={() =>
                        handleStart(
                          c.incomplete_games > 0 ? 'missing_only' : 'overwrite_metadata',
                          c.system_id
                        )
                      }
                      className="px-2.5 py-1 rounded-lg bg-white/5 hover:bg-violet-600/30 border border-white/10 hover:border-violet-400/40 text-[11px] font-semibold text-slate-200 transition cursor-pointer disabled:opacity-40 shrink-0"
                    >
                      {c.incomplete_games > 0 ? `Compléter (${c.incomplete_games})` : 'Rescraper'}
                    </button>
                  </div>

                  <div className="h-1.5 rounded-full bg-slate-900 overflow-hidden">
                    <div
                      className="h-full rounded-full transition-all duration-500"
                      style={{
                        width: `${pct}%`,
                        backgroundColor: pct === 100 ? '#10b981' : c.accent_color,
                      }}
                    />
                  </div>
                </div>
              );
            })}

            {(overview?.consoles.length ?? 0) === 0 && (
              <div className="py-10 text-center text-xs text-slate-500">
                Aucune ROM détectée dans votre bibliothèque.
              </div>
            )}
          </div>
        </div>

        {/* Live Feed & Error Manager (7 cols) */}
        <div className="xl:col-span-7 glass-card rounded-3xl p-5 border border-white/10 flex flex-col">
          <div className="flex flex-wrap items-center justify-between gap-3 mb-4">
            <div className="flex items-center gap-1.5 bg-slate-950/70 border border-white/10 rounded-xl p-1">
              <button
                type="button"
                onClick={() => setFeedTab('live')}
                className={`px-3 py-1.5 rounded-lg text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer ${
                  feedTab === 'live'
                    ? 'bg-violet-600 text-white shadow'
                    : 'text-slate-400 hover:text-white'
                }`}
              >
                <Sparkles className="w-3.5 h-3.5" />
                Flux en direct ({activeBatch?.recent_items.length ?? 0})
              </button>
              <button
                type="button"
                onClick={() => setFeedTab('errors')}
                className={`px-3 py-1.5 rounded-lg text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer ${
                  feedTab === 'errors'
                    ? 'bg-rose-600 text-white shadow'
                    : 'text-slate-400 hover:text-white'
                }`}
              >
                <ShieldAlert className="w-3.5 h-3.5" />
                Erreurs & Introuvables ({activeBatch?.errors.length ?? 0})
              </button>
            </div>

            {feedTab === 'errors' && (activeBatch?.errors.length ?? 0) > 0 && !isActive && (
              <button
                type="button"
                onClick={handleRetryErrors}
                disabled={launching}
                className="px-3 py-1.5 rounded-xl bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/35 text-amber-200 text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                Tout relancer
              </button>
            )}
          </div>

          <div className="space-y-2 max-h-[460px] overflow-y-auto pr-1 flex-1">
            {feedTab === 'live' ? (
              (activeBatch?.recent_items.length ?? 0) > 0 ? (
                activeBatch!.recent_items.map((item, idx) => (
                  <div
                    key={`${item.game_id}-${idx}`}
                    onClick={() => onOpenGame(item.game_id)}
                    className="group flex items-center gap-3 p-2.5 rounded-xl bg-slate-950/55 hover:bg-white/[0.05] border border-white/8 transition cursor-pointer"
                  >
                    <div className="w-9 h-11 rounded-lg overflow-hidden bg-slate-900 border border-white/10 shrink-0 flex items-center justify-center">
                      {item.box_art_url ? (
                        <img
                          src={item.box_art_url}
                          alt=""
                          className="w-full h-full object-contain"
                        />
                      ) : (
                        <Gamepad2 className="w-4 h-4 text-slate-600" />
                      )}
                    </div>

                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="text-xs font-semibold text-white group-hover:text-violet-300 truncate">
                          {item.title}
                        </span>
                        <span className="px-1.5 py-0.5 rounded bg-white/8 text-[10px] font-mono uppercase text-slate-300 shrink-0">
                          {item.system_id}
                        </span>
                      </div>
                      <div className="text-[11px] text-slate-400 truncate mt-0.5">
                        {item.message}
                      </div>
                    </div>

                    <div className="flex items-center gap-2 shrink-0">
                      <span
                        className={`px-2 py-0.5 rounded-md border text-[10px] font-semibold ${sourceBadgeStyle(
                          item.source
                        )}`}
                      >
                        {item.source}
                      </span>
                      {item.status === 'ok' ? (
                        <CheckCircle2 className="w-4 h-4 text-emerald-400" />
                      ) : item.status === 'not_found' ? (
                        <AlertTriangle className="w-4 h-4 text-amber-400" />
                      ) : (
                        <XCircle className="w-4 h-4 text-rose-400" />
                      )}
                    </div>
                  </div>
                ))
              ) : (
                <div className="py-16 text-center space-y-2 text-slate-500">
                  <Sparkles className="w-9 h-9 mx-auto opacity-30" />
                  <p className="text-sm text-slate-400">Aucune activité de scraping récente</p>
                  <p className="text-xs">
                    Lancez un scraping ci-dessus pour suivre chaque jeu et chaque jaquette en temps réel.
                  </p>
                </div>
              )
            ) : (activeBatch?.errors.length ?? 0) > 0 ? (
              activeBatch!.errors.map((err, idx) => (
                <div
                  key={`${err.game_id}-${idx}`}
                  className="flex items-center justify-between gap-3 p-3 rounded-xl bg-rose-950/20 border border-rose-500/20"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      {err.status === 'not_found' ? (
                        <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0" />
                      ) : (
                        <XCircle className="w-4 h-4 text-rose-400 shrink-0" />
                      )}
                      <span className="text-xs font-bold text-white truncate">{err.title}</span>
                      <span className="px-1.5 py-0.5 rounded bg-white/8 text-[10px] font-mono uppercase text-slate-300 shrink-0">
                        {err.system_id}
                      </span>
                    </div>
                    <p className="text-[11px] text-rose-200/80 mt-1 break-words">{err.message}</p>
                  </div>
                  <button
                    type="button"
                    onClick={() => onOpenGame(err.game_id)}
                    className="px-2.5 py-1.5 rounded-lg bg-white/8 hover:bg-violet-600/35 border border-white/10 text-[11px] font-semibold text-white flex items-center gap-1 transition cursor-pointer shrink-0"
                  >
                    Corriger
                    <ExternalLink className="w-3 h-3" />
                  </button>
                </div>
              ))
            ) : (
              <div className="py-16 text-center space-y-2 text-slate-500">
                <CheckCircle2 className="w-9 h-9 mx-auto text-emerald-500/40" />
                <p className="text-sm text-slate-300">Zéro erreur détectée</p>
                <p className="text-xs">
                  Les jeux introuvables ou en erreur réseau apparaîtront ici pour une correction ou relance en 1 clic.
                </p>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};

const SourcePill: React.FC<{
  label: string;
  active: boolean;
  detail: string;
  warn?: boolean;
  color: 'cyan' | 'purple' | 'emerald';
}> = ({ label, active, detail, warn, color }) => {
  const dot = warn
    ? 'bg-amber-400 animate-pulse'
    : active
    ? color === 'cyan'
      ? 'bg-cyan-400'
      : color === 'purple'
      ? 'bg-purple-400'
      : 'bg-emerald-400'
    : 'bg-slate-600';
  return (
    <div className="inline-flex items-center gap-2 px-3 py-1.5 rounded-xl bg-slate-950/75 border border-white/10 text-xs">
      <span className={`w-2 h-2 rounded-full ${dot}`} />
      <span className="font-semibold text-white">{label}</span>
      <span className="text-[11px] text-slate-400">• {detail}</span>
    </div>
  );
};

const CoverageKpi: React.FC<{
  icon: React.ReactNode;
  label: string;
  count: number;
  total: number;
  gradient: string;
}> = ({ icon, label, count, total, gradient }) => {
  const pct = total > 0 ? Math.round((count / total) * 100) : 0;
  return (
    <div className="glass-card rounded-2xl p-4 border border-white/10 space-y-2.5">
      <div className="flex items-center justify-between">
        <span className="text-xs font-medium text-slate-400">{label}</span>
        <div className="w-8 h-8 rounded-lg bg-white/5 border border-white/10 flex items-center justify-center">
          {icon}
        </div>
      </div>
      <div className="flex items-baseline justify-between">
        <div className="text-xl font-bold text-white font-display">
          {count} <span className="text-xs font-normal text-slate-500">/ {total}</span>
        </div>
        <span className="text-xs font-mono font-semibold text-slate-300">{pct}%</span>
      </div>
      <div className="h-1.5 rounded-full bg-slate-950 overflow-hidden">
        <div
          className={`h-full rounded-full bg-gradient-to-r ${gradient} transition-all duration-700`}
          style={{ width: `${pct}%` }}
        />
      </div>
    </div>
  );
};

const ModeCard: React.FC<{
  selected: boolean;
  onClick: () => void;
  badge: string;
  accent: 'emerald' | 'cyan' | 'fuchsia';
  icon: React.ReactNode;
  title: string;
  description: string;
}> = ({ selected, onClick, badge, accent, icon, title, description }) => {
  const styles = {
    emerald: {
      active: 'border-emerald-400/60 bg-emerald-500/12 shadow-[0_0_25px_rgba(16,185,129,0.14)]',
      icon: 'text-emerald-400 bg-emerald-500/15 border-emerald-500/30',
      badge: 'bg-emerald-500/20 text-emerald-300',
    },
    cyan: {
      active: 'border-cyan-400/60 bg-cyan-500/12 shadow-[0_0_25px_rgba(6,182,212,0.14)]',
      icon: 'text-cyan-400 bg-cyan-500/15 border-cyan-500/30',
      badge: 'bg-cyan-500/20 text-cyan-300',
    },
    fuchsia: {
      active: 'border-fuchsia-400/60 bg-fuchsia-500/12 shadow-[0_0_25px_rgba(217,70,239,0.14)]',
      icon: 'text-fuchsia-400 bg-fuchsia-500/15 border-fuchsia-500/30',
      badge: 'bg-fuchsia-500/20 text-fuchsia-300',
    },
  }[accent];

  return (
    <button
      type="button"
      onClick={onClick}
      className={`text-left p-4 rounded-2xl border transition-all cursor-pointer flex flex-col justify-between gap-3 ${
        selected
          ? styles.active
          : 'border-white/10 bg-slate-950/50 hover:border-white/20 hover:bg-white/[0.03]'
      }`}
    >
      <div className="flex items-start justify-between gap-2">
        <div className={`w-10 h-10 rounded-xl border flex items-center justify-center ${styles.icon}`}>
          {icon}
        </div>
        <span className={`px-2 py-0.5 rounded-full text-[10px] font-bold uppercase tracking-wider ${styles.badge}`}>
          {badge}
        </span>
      </div>
      <div>
        <div className="text-sm font-bold text-white">{title}</div>
        <p className="text-xs text-slate-400 mt-1 leading-relaxed">{description}</p>
      </div>
    </button>
  );
};
