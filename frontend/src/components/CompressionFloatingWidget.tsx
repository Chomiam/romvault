import React, { useState } from 'react';
import {
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  ExternalLink,
  FileArchive,
  HardDrive,
  Loader2,
  Pause,
  Play,
  SkipForward,
  Square,
  X,
  XCircle,
} from 'lucide-react';
import { api, formatBytes } from '../api';
import type { CompressionBatchState } from '../types';

interface Props {
  batch: CompressionBatchState | null;
  canControl: boolean;
  stackAboveScrape?: boolean;
  onBatchChange: (s: CompressionBatchState) => void;
  onOpenStorageTab: () => void;
}

const STORAGE_KEY = 'romvault_compress_dock_collapsed';

function formatEta(secs: number | null | undefined): string {
  if (secs == null || secs <= 0) return '';
  const m = Math.floor(secs / 60);
  const s = Math.floor(secs % 60);
  if (m >= 60) {
    const h = Math.floor(m / 60);
    return `~${h}h ${m % 60}m`;
  }
  return m > 0 ? `~${m}m ${s.toString().padStart(2, '0')}s` : `~${s}s`;
}

function stageLabelFr(stage: string): string {
  switch (stage) {
    case 'checking':
      return 'Vérification';
    case 'extracting':
      return 'Extraction';
    case 'compressing':
      return 'Compression';
    case 'verifying':
      return 'Vérification intégrité';
    case 'committing':
      return 'Finalisation';
    default:
      return stage;
  }
}

export const CompressionFloatingWidget: React.FC<Props> = ({
  batch,
  canControl,
  stackAboveScrape = false,
  onBatchChange,
  onOpenStorageTab,
}) => {
  const [collapsed, setCollapsed] = useState<boolean>(() => {
    try {
      return localStorage.getItem(STORAGE_KEY) === '1';
    } catch {
      return false;
    }
  });
  const [busy, setBusy] = useState(false);

  if (!batch || batch.status === 'idle') {
    return null;
  }

  const toggleCollapsed = (next: boolean) => {
    setCollapsed(next);
    try {
      localStorage.setItem(STORAGE_KEY, next ? '1' : '0');
    } catch {
      // ignore storage errors
    }
  };

  const isRunning = batch.status === 'running';
  const isPaused = batch.status === 'paused';
  const isActive = isRunning || isPaused;
  const pct =
    batch.total > 0 ? Math.min(100, Math.round((batch.processed / batch.total) * 100)) : 0;
  const itemPct = batch.current_item
    ? Math.max(0, Math.min(100, Math.round(batch.current_item.progress_pct)))
    : 0;

  const positionClass = stackAboveScrape ? 'bottom-24 right-5' : 'bottom-4 right-5';

  const handlePause = async (e: React.MouseEvent) => {
    e.stopPropagation();
    setBusy(true);
    try {
      const next = await api.togglePauseCompression();
      onBatchChange(next);
    } catch {
      // ignore
    } finally {
      setBusy(false);
    }
  };

  const handleCancel = async (e: React.MouseEvent) => {
    e.stopPropagation();
    setBusy(true);
    try {
      const next = await api.cancelCompressionBatch();
      onBatchChange(next);
    } catch {
      // ignore
    } finally {
      setBusy(false);
    }
  };

  const handleDismiss = async (e: React.MouseEvent) => {
    e.stopPropagation();
    setBusy(true);
    try {
      const next = await api.dismissCompressionBatch();
      onBatchChange(next);
    } catch {
      // ignore
    } finally {
      setBusy(false);
    }
  };

  // Collapsed pill with animated circular SVG ring
  if (collapsed) {
    const r = 12;
    const c = 2 * Math.PI * r;
    const offset = c * (1 - pct / 100);
    return (
      <div className={`fixed ${positionClass} z-40 transition-all duration-300`}>
        <button
          type="button"
          onClick={() => toggleCollapsed(false)}
          className={`group flex items-center gap-3 pl-2.5 pr-3.5 py-2 rounded-full bg-[#0b1020]/95 backdrop-blur-xl border shadow-2xl transition-all hover:scale-[1.03] cursor-pointer ${
            isRunning
              ? 'border-emerald-500/50 shadow-[0_8px_30px_rgba(16,185,129,0.3)]'
              : isPaused
              ? 'border-amber-500/50 shadow-[0_8px_25px_rgba(245,158,11,0.2)]'
              : 'border-cyan-500/45 shadow-[0_8px_25px_rgba(6,182,212,0.22)]'
          }`}
          title="Déplier le suivi de compression"
        >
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
                stroke={isPaused ? '#f59e0b' : isRunning ? '#10b981' : '#06b6d4'}
                strokeWidth="3"
                strokeLinecap="round"
                strokeDasharray={c}
                strokeDashoffset={offset}
                className="transition-all duration-500"
              />
            </svg>
            <div className="absolute inset-0 flex items-center justify-center">
              {isRunning ? (
                <FileArchive className="w-3.5 h-3.5 text-emerald-300 animate-pulse" />
              ) : isPaused ? (
                <Pause className="w-3 h-3 text-amber-300" />
              ) : (
                <CheckCircle2 className="w-3.5 h-3.5 text-cyan-300" />
              )}
            </div>
          </div>

          <div className="text-left leading-tight">
            <div className="text-xs font-bold text-white flex items-center gap-1.5">
              <span>Compression</span>
              <span className="font-mono text-emerald-300">
                {batch.processed}/{batch.total}
              </span>
              <span className="text-[11px] font-mono text-slate-400">({pct}%)</span>
            </div>
            <div className="text-[10px] text-slate-400 truncate max-w-[180px]">
              {batch.total_saved_bytes > 0 ? (
                <span className="text-emerald-300 font-semibold">
                  −{formatBytes(batch.total_saved_bytes)} libérés
                </span>
              ) : batch.current_item ? (
                batch.current_item.title
              ) : isPaused ? (
                'En pause'
              ) : batch.status === 'completed' ? (
                `Terminé • ${batch.succeeded} optimisés`
              ) : (
                'Annulé'
              )}
            </div>
          </div>

          <ChevronUp className="w-4 h-4 text-slate-400 group-hover:text-white transition" />
        </button>
      </div>
    );
  }

  // Expanded floating progress dock
  return (
    <div
      className={`fixed ${positionClass} z-40 w-[345px] sm:w-[380px] max-w-[calc(100vw-2rem)] transition-all duration-300`}
    >
      <div
        className={`relative rounded-2xl bg-[#0b1020]/95 backdrop-blur-2xl border shadow-2xl overflow-hidden transition-all ${
          isRunning
            ? 'border-emerald-500/45 shadow-[0_14px_45px_rgba(16,185,129,0.28)]'
            : isPaused
            ? 'border-amber-500/40'
            : 'border-cyan-500/35'
        }`}
      >
        {/* Top luminous gradient bar */}
        <div
          className={`h-[3px] w-full ${
            isRunning
              ? 'bg-gradient-to-r from-emerald-500 via-cyan-400 to-violet-500'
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
              <Loader2 className="w-4 h-4 text-emerald-400 animate-spin shrink-0" />
            ) : isPaused ? (
              <Pause className="w-4 h-4 text-amber-400 shrink-0" />
            ) : batch.status === 'completed' ? (
              <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
            ) : (
              <Square className="w-4 h-4 text-slate-400 shrink-0" />
            )}
            <span className="text-xs font-bold text-white truncate">
              {isRunning
                ? 'Compression en cours'
                : isPaused
                ? 'Compression en pause'
                : batch.status === 'completed'
                ? 'Compression terminée'
                : 'Compression annulée'}
            </span>
            <span className="px-1.5 py-0.5 rounded bg-white/8 text-[10px] font-mono text-emerald-200 shrink-0">
              {batch.processed}/{batch.total}
            </span>
          </div>

          <div className="flex items-center gap-1 shrink-0">
            <button
              type="button"
              onClick={() => toggleCollapsed(true)}
              className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 transition cursor-pointer"
              title="Réduire en pilule"
            >
              <ChevronDown className="w-4 h-4" />
            </button>
            {!isActive && canControl && (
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
          {/* Global progress bar + Saved bytes + ETA */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between text-[11px]">
              <div className="flex items-center gap-2">
                <span className="font-mono font-bold text-white">{pct}%</span>
                {batch.total_saved_bytes > 0 && (
                  <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 border border-emerald-500/30 text-emerald-300 font-mono text-[10px] font-semibold">
                    −{formatBytes(batch.total_saved_bytes)}
                  </span>
                )}
              </div>
              <span className="text-slate-400">
                {isActive && batch.eta_seconds
                  ? formatEta(batch.eta_seconds)
                  : `${batch.total} fichier${batch.total > 1 ? 's' : ''}`}
              </span>
            </div>
            <div className="h-2 rounded-full bg-slate-950 border border-white/10 overflow-hidden">
              <div
                className={`h-full rounded-full transition-all duration-500 ${
                  isPaused
                    ? 'bg-amber-500'
                    : batch.status === 'completed'
                    ? 'bg-gradient-to-r from-emerald-500 to-teal-400'
                    : 'bg-gradient-to-r from-emerald-500 via-cyan-400 to-violet-500'
                }`}
                style={{ width: `${pct}%` }}
              />
            </div>
          </div>

          {/* Current file + sub-progress bar */}
          {batch.current_item && (
            <div className="p-2.5 rounded-xl bg-slate-950/70 border border-white/8 space-y-1.5">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 min-w-0">
                  <HardDrive className="w-3.5 h-3.5 text-cyan-400 shrink-0" />
                  <span className="text-[10px] font-mono uppercase text-cyan-300 shrink-0">
                    {batch.current_item.system_id}
                  </span>
                  <span className="text-[10px] text-slate-400 truncate">
                    • {stageLabelFr(batch.current_item.stage)}
                  </span>
                </div>
                <span className="text-[10px] font-mono text-emerald-300 shrink-0">
                  {itemPct}%
                </span>
              </div>
              <div className="text-xs font-semibold text-white truncate">
                {batch.current_item.title}
              </div>
              <div className="flex items-center justify-between gap-2 text-[10px] text-slate-400">
                <span className="truncate font-mono">{batch.current_item.filename}</span>
                <span className="shrink-0 font-mono text-cyan-300">
                  → {batch.current_item.target_format}
                </span>
              </div>
              <div className="h-1.5 rounded-full bg-slate-900 overflow-hidden">
                <div
                  className="h-full rounded-full bg-gradient-to-r from-cyan-500 to-emerald-400 transition-all duration-300"
                  style={{ width: `${itemPct}%` }}
                />
              </div>
            </div>
          )}

          {/* Counters */}
          <div className="grid grid-cols-3 gap-2 text-center text-[11px]">
            <div
              className="px-2 py-1.5 rounded-lg bg-emerald-500/10 border border-emerald-500/20 text-emerald-300 font-semibold flex items-center justify-center gap-1"
              title="Compressés avec succès"
            >
              <CheckCircle2 className="w-3 h-3" />
              {batch.succeeded}
            </div>
            <div
              className="px-2 py-1.5 rounded-lg bg-amber-500/10 border border-amber-500/20 text-amber-300 font-semibold flex items-center justify-center gap-1"
              title="Ignorés (gain nul)"
            >
              <SkipForward className="w-3 h-3" />
              {batch.skipped}
            </div>
            <div
              className="px-2 py-1.5 rounded-lg bg-rose-500/10 border border-rose-500/20 text-rose-300 font-semibold flex items-center justify-center gap-1"
              title="Erreurs"
            >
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
                  className="px-2.5 py-1.5 rounded-lg bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/30 text-amber-200 text-[11px] font-semibold flex items-center gap-1 transition cursor-pointer disabled:opacity-50"
                >
                  {isPaused ? <Play className="w-3 h-3" /> : <Pause className="w-3 h-3" />}
                  {isPaused ? 'Reprendre' : 'Pause'}
                </button>
                <button
                  type="button"
                  onClick={handleCancel}
                  disabled={busy}
                  className="px-2.5 py-1.5 rounded-lg bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/30 text-rose-200 text-[11px] font-semibold flex items-center gap-1 transition cursor-pointer disabled:opacity-50"
                >
                  <Square className="w-3 h-3" />
                  Stop
                </button>
              </div>
            ) : (
              <span className="text-[11px] text-slate-400">
                {batch.failed > 0
                  ? `${batch.failed} erreur${batch.failed > 1 ? 's' : ''}`
                  : batch.total_saved_bytes > 0
                  ? `${formatBytes(batch.total_saved_bytes)} économisés`
                  : 'Stockage prêt'}
              </span>
            )}

            <button
              type="button"
              onClick={onOpenStorageTab}
              className="px-2.5 py-1.5 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/35 border border-emerald-500/40 text-emerald-200 text-[11px] font-semibold flex items-center gap-1 transition cursor-pointer"
            >
              Stockage
              <ExternalLink className="w-3 h-3" />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
