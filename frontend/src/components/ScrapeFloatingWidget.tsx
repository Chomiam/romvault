import React, { useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  ExternalLink,
  Gamepad2,
  Loader2,
  Pause,
  Play,
  Sparkles,
  Square,
  X,
  XCircle,
} from 'lucide-react';
import { api } from '../api';
import type { ScrapeBatchState } from '../types';

interface Props {
  batch: ScrapeBatchState | null;
  canControl: boolean;
  onBatchChange: (s: ScrapeBatchState) => void;
  onOpenScrapingTab: () => void;
}

function formatEta(secs: number | null | undefined): string {
  if (secs == null || secs <= 0) return '';
  const m = Math.floor(secs / 60);
  const s = Math.floor(secs % 60);
  return m > 0 ? `~${m}m ${s.toString().padStart(2, '0')}s` : `~${s}s`;
}

export const ScrapeFloatingWidget: React.FC<Props> = ({
  batch,
  canControl,
  onBatchChange,
  onOpenScrapingTab,
}) => {
  const [minimized, setMinimized] = useState<boolean>(() => {
    try {
      return localStorage.getItem('romvault_scrape_dock_min') === '1';
    } catch {
      return false;
    }
  });
  const [busy, setBusy] = useState(false);

  if (!batch || batch.status === 'idle') {
    return null;
  }

  const toggleMin = (next: boolean) => {
    setMinimized(next);
    try {
      localStorage.setItem('romvault_scrape_dock_min', next ? '1' : '0');
    } catch {}
  };

  const isRunning = batch.status === 'running';
  const isPaused = batch.status === 'paused';
  const isActive = isRunning || isPaused;
  const pct = batch.total > 0 ? Math.min(100, Math.round((batch.processed / batch.total) * 100)) : 0;

  const handlePause = async (e: React.MouseEvent) => {
    e.stopPropagation();
    setBusy(true);
    try {
      const next = await api.pauseScrapeBatch();
      onBatchChange(next);
    } catch {} finally {
      setBusy(false);
    }
  };

  const handleCancel = async (e: React.MouseEvent) => {
    e.stopPropagation();
    setBusy(true);
    try {
      const next = await api.cancelScrapeBatch();
      onBatchChange(next);
    } catch {} finally {
      setBusy(false);
    }
  };

  const handleDismiss = async (e: React.MouseEvent) => {
    e.stopPropagation();
    setBusy(true);
    try {
      const next = await api.dismissScrapeBatch();
      onBatchChange(next);
    } catch {} finally {
      setBusy(false);
    }
  };

  // Minimized sleek floating pill (bottom-right)
  if (minimized) {
    const r = 12;
    const c = 2 * Math.PI * r;
    const offset = c * (1 - pct / 100);
    return (
      <div className="fixed bottom-5 right-5 z-40">
        <button
          type="button"
          onClick={() => toggleMin(false)}
          className={`group flex items-center gap-3 pl-2.5 pr-3.5 py-2 rounded-full bg-[#0b1020]/95 backdrop-blur-xl border shadow-2xl transition-all hover:scale-[1.03] cursor-pointer ${
            isRunning
              ? 'border-violet-500/50 shadow-[0_8px_30px_rgba(139,92,246,0.35)]'
              : isPaused
              ? 'border-amber-500/50 shadow-[0_8px_25px_rgba(245,158,11,0.2)]'
              : 'border-emerald-500/45 shadow-[0_8px_25px_rgba(16,185,129,0.2)]'
          }`}
          title="Déplier le suivi de scraping"
        >
          {/* Mini circular progress ring */}
          <div className="relative w-8 h-8 flex items-center justify-center shrink-0">
            <svg className="w-8 h-8 -rotate-90" viewBox="0 0 32 32">
              <circle
                cx="16"
                cy="16"
                r={r}
                fill="none"
                stroke="rgba(255,255,255,0.12)"
                strokeWidth="3"
              />
              <circle
                cx="16"
                cy="16"
                r={r}
                fill="none"
                stroke={isPaused ? '#f59e0b' : isRunning ? '#8b5cf6' : '#10b981'}
                strokeWidth="3"
                strokeLinecap="round"
                strokeDasharray={c}
                strokeDashoffset={offset}
                className="transition-all duration-500"
              />
            </svg>
            <div className="absolute inset-0 flex items-center justify-center">
              {isRunning ? (
                <Sparkles className="w-3.5 h-3.5 text-violet-300 animate-pulse" />
              ) : isPaused ? (
                <Pause className="w-3 h-3 text-amber-300" />
              ) : (
                <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
              )}
            </div>
          </div>

          <div className="text-left leading-tight">
            <div className="text-xs font-bold text-white flex items-center gap-1.5">
              <span>Scraping</span>
              <span className="font-mono text-violet-300">
                {batch.processed}/{batch.total}
              </span>
              <span className="text-[11px] font-mono text-slate-400">({pct}%)</span>
            </div>
            <div className="text-[10px] text-slate-400 truncate max-w-[160px]">
              {batch.current_game
                ? batch.current_game.title
                : isPaused
                ? 'En pause'
                : batch.status === 'completed'
                ? `Terminé • ${batch.succeeded} réussis`
                : 'Annulé'}
            </div>
          </div>

          <ChevronUp className="w-4 h-4 text-slate-400 group-hover:text-white transition" />
        </button>
      </div>
    );
  }

  // Expanded floating progress dock (bottom-right)
  return (
    <div className="fixed bottom-5 right-5 z-40 w-[340px] sm:w-[370px] max-w-[calc(100vw-2rem)]">
      <div
        className={`relative rounded-2xl bg-[#0b1020]/95 backdrop-blur-2xl border shadow-2xl overflow-hidden transition-all ${
          isRunning
            ? 'border-violet-500/45 shadow-[0_14px_45px_rgba(139,92,246,0.3)]'
            : isPaused
            ? 'border-amber-500/40'
            : 'border-emerald-500/35'
        }`}
      >
        {/* Top luminous gradient bar */}
        <div
          className={`h-[3px] w-full ${
            isRunning
              ? 'bg-gradient-to-r from-violet-500 via-cyan-400 to-emerald-400'
              : isPaused
              ? 'bg-amber-500'
              : batch.status === 'completed'
              ? 'bg-emerald-500'
              : 'bg-slate-600'
          }`}
        />

        {/* Header */}
        <div className="px-4 py-3 flex items-center justify-between gap-2 border-b border-white/8">
          <div className="flex items-center gap-2 min-w-0">
            {isRunning ? (
              <Loader2 className="w-4 h-4 text-violet-400 animate-spin shrink-0" />
            ) : isPaused ? (
              <Pause className="w-4 h-4 text-amber-400 shrink-0" />
            ) : batch.status === 'completed' ? (
              <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
            ) : (
              <Square className="w-4 h-4 text-slate-400 shrink-0" />
            )}
            <span className="text-xs font-bold text-white truncate">
              {isRunning
                ? 'Scraping en cours'
                : isPaused
                ? 'Scraping en pause'
                : batch.status === 'completed'
                ? 'Scraping terminé'
                : 'Scraping annulé'}
            </span>
            <span className="px-1.5 py-0.5 rounded bg-white/8 text-[10px] font-mono text-violet-200 shrink-0">
              {batch.processed}/{batch.total}
            </span>
          </div>

          <div className="flex items-center gap-1 shrink-0">
            <button
              type="button"
              onClick={() => toggleMin(true)}
              className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 transition cursor-pointer"
              title="Réduire en pilule"
            >
              <ChevronDown className="w-4 h-4" />
            </button>
            {!isActive && (
              <button
                type="button"
                onClick={handleDismiss}
                disabled={busy}
                className="p-1.5 rounded-lg text-slate-400 hover:text-rose-300 hover:bg-white/10 transition cursor-pointer"
                title="Fermer"
              >
                <X className="w-4 h-4" />
              </button>
            )}
          </div>
        </div>

        {/* Body */}
        <div className="p-4 space-y-3">
          {/* Progress bar + Percentage + ETA */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between text-[11px]">
              <span className="font-mono font-bold text-white">{pct}%</span>
              <span className="text-slate-400">
                {isActive && batch.eta_seconds ? formatEta(batch.eta_seconds) : `${batch.total} jeux`}
              </span>
            </div>
            <div className="h-2 rounded-full bg-slate-950 border border-white/10 overflow-hidden">
              <div
                className={`h-full rounded-full transition-all duration-500 ${
                  isPaused
                    ? 'bg-amber-500'
                    : batch.status === 'completed'
                    ? 'bg-gradient-to-r from-emerald-500 to-teal-400'
                    : 'bg-gradient-to-r from-violet-600 via-cyan-500 to-emerald-400'
                }`}
                style={{ width: `${pct}%` }}
              />
            </div>
          </div>

          {/* Current game preview */}
          {batch.current_game && (
            <div className="flex items-center gap-2.5 p-2 rounded-xl bg-slate-950/70 border border-white/8">
              <div className="w-7 h-9 rounded overflow-hidden bg-slate-900 border border-white/10 flex items-center justify-center shrink-0">
                {batch.current_game.box_art_url ? (
                  <img
                    src={batch.current_game.box_art_url}
                    alt=""
                    className="w-full h-full object-contain"
                  />
                ) : (
                  <Gamepad2 className="w-3.5 h-3.5 text-violet-400 animate-pulse" />
                )}
              </div>
              <div className="min-w-0 flex-1">
                <div className="text-[10px] font-mono uppercase text-cyan-300">
                  {batch.current_game.system_id}
                </div>
                <div className="text-xs font-semibold text-white truncate">
                  {batch.current_game.title}
                </div>
              </div>
            </div>
          )}

          {/* Counters */}
          <div className="grid grid-cols-3 gap-2 text-center text-[11px]">
            <div className="px-2 py-1.5 rounded-lg bg-emerald-500/10 border border-emerald-500/20 text-emerald-300 font-semibold flex items-center justify-center gap-1">
              <CheckCircle2 className="w-3 h-3" />
              {batch.succeeded}
            </div>
            <div className="px-2 py-1.5 rounded-lg bg-amber-500/10 border border-amber-500/20 text-amber-300 font-semibold flex items-center justify-center gap-1">
              <AlertTriangle className="w-3 h-3" />
              {batch.not_found}
            </div>
            <div className="px-2 py-1.5 rounded-lg bg-rose-500/10 border border-rose-500/20 text-rose-300 font-semibold flex items-center justify-center gap-1">
              <XCircle className="w-3 h-3" />
              {batch.failed}
            </div>
          </div>

          {/* Footer controls */}
          <div className="flex items-center justify-between gap-2 pt-1">
            {canControl && isActive ? (
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={handlePause}
                  disabled={busy}
                  className="px-2.5 py-1.5 rounded-lg bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/30 text-amber-200 text-[11px] font-semibold flex items-center gap-1 transition cursor-pointer"
                >
                  {isPaused ? <Play className="w-3 h-3" /> : <Pause className="w-3 h-3" />}
                  {isPaused ? 'Reprendre' : 'Pause'}
                </button>
                <button
                  type="button"
                  onClick={handleCancel}
                  disabled={busy}
                  className="px-2.5 py-1.5 rounded-lg bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/30 text-rose-200 text-[11px] font-semibold flex items-center gap-1 transition cursor-pointer"
                >
                  <Square className="w-3 h-3" />
                  Stop
                </button>
              </div>
            ) : (
              <span className="text-[11px] text-slate-500">
                {batch.errors.length > 0
                  ? `${batch.errors.length} à vérifier`
                  : 'Tout est à jour'}
              </span>
            )}

            <button
              type="button"
              onClick={onOpenScrapingTab}
              className="px-2.5 py-1.5 rounded-lg bg-violet-600/25 hover:bg-violet-600/40 border border-violet-500/40 text-violet-200 text-[11px] font-semibold flex items-center gap-1 transition cursor-pointer"
            >
              Détails
              <ExternalLink className="w-3 h-3" />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
