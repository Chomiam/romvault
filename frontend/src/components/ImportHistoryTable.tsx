import React, { useMemo, useState } from 'react';
import {
  AlertTriangle,
  ArrowUpCircle,
  CheckCircle2,
  Copy,
  Eye,
  Gamepad2,
  HardDrive,
  Hash,
  History,
  Loader2,
  Package,
  Search,
  ShieldCheck,
  Sparkles,
  Trash2,
  X,
  XCircle,
} from 'lucide-react';
import { formatBytes } from '../api';
import type { ConsoleSummary, ImportJob } from '../types';

type HistoryFilter = 'all' | 'active' | 'completed' | 'failed';

interface Props {
  committingJobs: ImportJob[];
  finishedJobs: ImportJob[];
  consoleMap: Map<string, ConsoleSummary>;
  onOpenGame: (gameId: number) => void;
  onDeleteJob: (id: string) => void;
  onClearFinished: () => void;
}

const COMMITTING_STATUSES = new Set(['moving', 'scraping', 'checking_ra']);

function parseJobDate(raw: string | null | undefined): Date | null {
  if (!raw) return null;
  // Support both ISO-8601 and SQLite "YYYY-MM-DD HH:MM:SS" strings
  const normalized =
    raw.includes('T') || raw.endsWith('Z') ? raw : `${raw.replace(' ', 'T')}Z`;
  const d = new Date(normalized);
  if (Number.isNaN(d.getTime())) {
    const fallback = new Date(raw);
    return Number.isNaN(fallback.getTime()) ? null : fallback;
  }
  return d;
}

function formatFrenchShortDate(raw: string | null | undefined): string {
  const d = parseJobDate(raw);
  if (!d) return '—';
  const datePart = d.toLocaleDateString('fr-FR', {
    day: 'numeric',
    month: 'short',
  });
  const timePart = d.toLocaleTimeString('fr-FR', {
    hour: '2-digit',
    minute: '2-digit',
  });
  return `${datePart} ${timePart}`;
}

function formatFrenchFullDate(raw: string | null | undefined): string {
  const d = parseJobDate(raw);
  if (!d) return '';
  return d.toLocaleString('fr-FR', {
    day: '2-digit',
    month: 'long',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  });
}

function getStatusMeta(status: string): {
  label: string;
  pillClass: string;
  barClass: string;
  isActive: boolean;
} {
  switch (status) {
    case 'moving':
      return {
        label: 'Déplacement ES-DE',
        pillClass: 'bg-violet-500/15 border-violet-400/35 text-violet-200',
        barClass: 'from-violet-500 via-indigo-400 to-cyan-400',
        isActive: true,
      };
    case 'scraping':
      return {
        label: 'Scraping médias',
        pillClass: 'bg-cyan-500/15 border-cyan-400/35 text-cyan-200',
        barClass: 'from-cyan-500 via-sky-400 to-emerald-400',
        isActive: true,
      };
    case 'checking_ra':
      return {
        label: 'RetroAchievements',
        pillClass: 'bg-amber-500/15 border-amber-400/35 text-amber-200',
        barClass: 'from-amber-400 via-yellow-400 to-emerald-400',
        isActive: true,
      };
    case 'completed':
      return {
        label: 'Terminé',
        pillClass: 'bg-emerald-500/15 border-emerald-400/35 text-emerald-300',
        barClass: 'from-emerald-500 to-teal-400',
        isActive: false,
      };
    case 'failed':
      return {
        label: 'Échec',
        pillClass: 'bg-rose-500/15 border-rose-400/35 text-rose-300',
        barClass: 'from-rose-500 to-rose-400',
        isActive: false,
      };
    default:
      return {
        label: status,
        pillClass: 'bg-slate-500/15 border-white/15 text-slate-300',
        barClass: 'from-slate-500 to-slate-400',
        isActive: false,
      };
  }
}

type FailureCategory = 'duplicate' | 'corrupted' | 'interrupted' | 'disk_space' | 'other';

function classifyJobFailure(errorText: string | null | undefined): {
  category: FailureCategory;
  label: string;
  badgeClass: string;
} {
  const lower = (errorText || '').toLowerCase();
  if (lower.includes('doublon')) {
    return {
      category: 'duplicate',
      label: 'Doublon',
      badgeClass: 'bg-indigo-500/20 border-indigo-400/45 text-indigo-200',
    };
  }
  if (
    lower.includes('espace disque') ||
    lower.includes('enospc') ||
    lower.includes('no space') ||
    lower.includes('stockage')
  ) {
    return {
      category: 'disk_space',
      label: 'Espace disque',
      badgeClass: 'bg-orange-500/20 border-orange-400/45 text-orange-200',
    };
  }
  if (
    lower.includes('corrompu') ||
    lower.includes('tronqu') ||
    lower.includes('pfs0') ||
    lower.includes('mot de passe') ||
    lower.includes('en-tête') ||
    lower.includes('archive') ||
    lower.includes('invalide') ||
    lower.includes('fichier vide') ||
    lower.includes('0 octet')
  ) {
    return {
      category: 'corrupted',
      label: 'Fichier corrompu',
      badgeClass: 'bg-rose-500/20 border-rose-400/45 text-rose-200',
    };
  }
  if (
    lower.includes('interrompu') ||
    lower.includes('incomplet') ||
    lower.includes('délai') ||
    lower.includes('redémarrage') ||
    lower.includes('annul')
  ) {
    return {
      category: 'interrupted',
      label: 'Interrompu',
      badgeClass: 'bg-amber-500/20 border-amber-400/45 text-amber-200',
    };
  }
  return {
    category: 'other',
    label: 'Erreur',
    badgeClass: 'bg-rose-500/15 border-rose-400/35 text-rose-300',
  };
}

function isStagingPurged(job: ImportJob): boolean {
  const combined = `${job.error || ''} ${job.stage_detail || ''}`.toLowerCase();
  return (
    combined.includes('supprimé') ||
    combined.includes('purgé') ||
    combined.includes('libéré') ||
    combined.includes('absent')
  );
}

export const ImportHistoryTable: React.FC<Props> = ({
  committingJobs,
  finishedJobs,
  consoleMap,
  onOpenGame,
  onDeleteJob,
  onClearFinished,
}) => {
  const [statusFilter, setStatusFilter] = useState<HistoryFilter>('all');
  const [searchQuery, setSearchQuery] = useState('');

  const allHistoryJobs = useMemo(() => {
    const sortedFinished = [...finishedJobs].sort((a, b) => {
      const da = parseJobDate(a.updated_at || a.created_at)?.getTime() ?? 0;
      const db = parseJobDate(b.updated_at || b.created_at)?.getTime() ?? 0;
      return db - da;
    });
    return [...committingJobs, ...sortedFinished];
  }, [committingJobs, finishedJobs]);

  const counts = useMemo(() => {
    let completed = 0;
    let failed = 0;
    for (const j of finishedJobs) {
      if (j.status === 'completed') completed++;
      else if (j.status === 'failed') failed++;
    }
    return {
      all: allHistoryJobs.length,
      active: committingJobs.length,
      completed,
      failed,
    };
  }, [allHistoryJobs.length, committingJobs.length, finishedJobs]);

  const filteredJobs = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return allHistoryJobs.filter((job) => {
      if (statusFilter === 'active' && !COMMITTING_STATUSES.has(job.status)) return false;
      if (statusFilter === 'completed' && job.status !== 'completed') return false;
      if (statusFilter === 'failed' && job.status !== 'failed') return false;

      if (!q) return true;
      const sys = job.detected_system ? consoleMap.get(job.detected_system) : undefined;
      const haystack = [
        job.detected_title,
        job.original_filename,
        job.detected_system,
        sys?.name,
        sys?.short_name,
        job.crc32,
        job.title_id,
        job.detection_method,
        job.stage_detail,
        job.error,
      ]
        .filter(Boolean)
        .join(' ')
        .toLowerCase();
      return haystack.includes(q);
    });
  }, [allHistoryJobs, statusFilter, searchQuery, consoleMap]);

  // Aggregate progress for currently finalizing jobs (ES-DE move + scraping + RA)
  const commitAvgPct = useMemo(() => {
    if (committingJobs.length === 0) return 0;
    const sum = committingJobs.reduce((acc, j) => acc + Math.max(0, Math.min(100, j.progress)), 0);
    return Math.round(sum / committingJobs.length);
  }, [committingJobs]);

  if (allHistoryJobs.length === 0) {
    return null;
  }

  const filterButtons: { id: HistoryFilter; label: string; count: number; activeClass: string }[] = [
    {
      id: 'all',
      label: 'Tous',
      count: counts.all,
      activeClass: 'bg-white/15 border-white/25 text-white',
    },
    {
      id: 'active',
      label: 'En cours',
      count: counts.active,
      activeClass: 'bg-violet-500/25 border-violet-400/45 text-violet-200',
    },
    {
      id: 'completed',
      label: 'Terminés',
      count: counts.completed,
      activeClass: 'bg-emerald-500/20 border-emerald-400/45 text-emerald-200',
    },
    {
      id: 'failed',
      label: 'Échecs',
      count: counts.failed,
      activeClass: 'bg-rose-500/20 border-rose-400/45 text-rose-200',
    },
  ];

  return (
    <section className="glass-card rounded-3xl overflow-hidden border border-white/10">
      {/* Header & Controls Toolbar */}
      <div className="p-5 border-b border-white/8 space-y-4">
        <div className="flex flex-col lg:flex-row lg:items-center justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="w-9 h-9 rounded-xl bg-emerald-500/15 border border-emerald-500/30 flex items-center justify-center text-emerald-400 shrink-0">
              <History className="w-5 h-5" />
            </div>
            <div>
              <h2 className="text-base sm:text-lg font-bold text-white flex items-center gap-2">
                Importations validées & Historique
                {counts.active > 0 && (
                  <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-violet-500/20 border border-violet-400/40 text-violet-200 text-[11px] font-semibold">
                    <Loader2 className="w-3 h-3 animate-spin" />
                    {counts.active} en finalisation
                  </span>
                )}
              </h2>
              <p className="text-xs text-slate-400">
                Suivi de l’intégration ES-DE, du scraping complet, des succès RetroAchievements et de l’historique récent.
              </p>
            </div>
          </div>

          {finishedJobs.length > 0 && (
            <button
              type="button"
              onClick={onClearFinished}
              className="px-3.5 py-2 rounded-xl bg-white/5 hover:bg-rose-500/15 border border-white/10 hover:border-rose-500/30 text-slate-300 hover:text-rose-200 text-xs font-medium flex items-center gap-1.5 transition cursor-pointer w-fit shrink-0"
            >
              <Trash2 className="w-3.5 h-3.5" />
              Nettoyer l’historique ({finishedJobs.length})
            </button>
          )}
        </div>

        {/* Live Finalization Aggregate Bar when jobs are committing to ES-DE / Scraping */}
        {committingJobs.length > 0 && (
          <div className="rounded-2xl bg-gradient-to-r from-violet-500/12 via-indigo-500/10 to-emerald-500/10 border border-violet-400/30 p-3.5 space-y-2">
            <div className="flex items-center justify-between gap-2 text-xs">
              <span className="font-semibold text-violet-100 flex items-center gap-2">
                <Sparkles className="w-4 h-4 text-violet-300 animate-pulse" />
                Finalisation ES-DE & Scraping actif ({committingJobs.length} tâche
                {committingJobs.length > 1 ? 's' : ''})
              </span>
              <span className="font-mono font-bold text-emerald-300 text-sm">{commitAvgPct}%</span>
            </div>
            <div className="h-2.5 rounded-full bg-slate-950/90 overflow-hidden border border-white/10">
              <div
                className="h-full rounded-full bg-gradient-to-r from-violet-500 via-cyan-400 to-emerald-400 progress-shimmer progress-stripes transition-all duration-300"
                style={{ width: `${Math.max(4, commitAvgPct)}%` }}
              />
            </div>
          </div>
        )}

        {/* Filters + Search Bar */}
        <div className="flex flex-col md:flex-row md:items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-1.5">
            {filterButtons.map((btn) => {
              const isSelected = statusFilter === btn.id;
              return (
                <button
                  key={btn.id}
                  type="button"
                  onClick={() => setStatusFilter(btn.id)}
                  className={`px-3 py-1.5 rounded-xl text-xs font-semibold border transition flex items-center gap-1.5 cursor-pointer ${
                    isSelected
                      ? btn.activeClass
                      : 'bg-slate-950/60 border-white/8 text-slate-400 hover:text-slate-200 hover:border-white/20'
                  }`}
                >
                  <span>{btn.label}</span>
                  <span
                    className={`px-1.5 py-0.5 rounded-md text-[10px] font-mono ${
                      isSelected ? 'bg-black/25' : 'bg-white/5 text-slate-500'
                    }`}
                  >
                    {btn.count}
                  </span>
                </button>
              );
            })}
          </div>

          <div className="relative w-full md:w-72">
            <Search className="w-3.5 h-3.5 text-slate-500 absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              type="text"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Filtrer par jeu, fichier, console, CRC32…"
              className="w-full pl-8 pr-8 py-1.5 rounded-xl bg-slate-950/80 border border-white/10 focus:border-violet-500/50 focus:outline-none text-xs text-slate-100 placeholder-slate-500"
            />
            {searchQuery && (
              <button
                type="button"
                onClick={() => setSearchQuery('')}
                className="absolute right-2.5 top-1/2 -translate-y-1/2 text-slate-500 hover:text-slate-200 cursor-pointer"
                title="Effacer la recherche"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </div>
      </div>

      {/* Responsive Table */}
      <div className="overflow-x-auto">
        <table className="w-full text-left border-collapse min-w-[980px]">
          <thead>
            <tr className="border-b border-white/8 bg-slate-950/55 text-[10px] font-bold uppercase tracking-wider text-slate-400">
              <th className="py-3 pl-5 pr-3 w-[165px]">Statut</th>
              <th className="py-3 px-3 min-w-[230px]">Jeu / Fichier</th>
              <th className="py-3 px-3 w-[135px]">Type</th>
              <th className="py-3 px-3 w-[125px]">Console</th>
              <th className="py-3 px-3 w-[95px] text-right">Taille</th>
              <th className="py-3 px-3 w-[170px]">Détection & Empreinte</th>
              <th className="py-3 px-3 min-w-[180px]">Détail / Résultat</th>
              <th className="py-3 px-3 w-[115px] whitespace-nowrap">Date</th>
              <th className="py-3 pl-3 pr-5 w-[120px] text-right">Actions</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-white/6 text-xs">
            {filteredJobs.length === 0 ? (
              <tr>
                <td colSpan={9} className="py-10 px-5 text-center">
                  <p className="text-sm font-medium text-slate-300">
                    Aucune importation ne correspond à ces filtres.
                  </p>
                  <button
                    type="button"
                    onClick={() => {
                      setStatusFilter('all');
                      setSearchQuery('');
                    }}
                    className="mt-2.5 px-3 py-1.5 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-xs text-violet-300 font-medium cursor-pointer"
                  >
                    Réinitialiser les filtres
                  </button>
                </td>
              </tr>
            ) : (
              filteredJobs.map((job) => {
                const sysInfo = job.detected_system ? consoleMap.get(job.detected_system) : null;
                const statusMeta = getStatusMeta(job.status);
                const isCompleted = job.status === 'completed';
                const isFailed = job.status === 'failed';
                const dateRaw = job.updated_at || job.created_at;
                const pct = Math.max(0, Math.min(100, Math.round(job.progress || 0)));

                return (
                  <tr
                    key={job.id}
                    className={`transition hover:bg-white/[0.025] ${
                      statusMeta.isActive
                        ? 'bg-violet-500/[0.04]'
                        : isFailed
                        ? 'bg-rose-500/[0.03]'
                        : ''
                    }`}
                  >
                    {/* 1. Statut + compact progress bar */}
                    <td className="py-3.5 pl-5 pr-3 align-middle">
                      <div className="space-y-1.5">
                        <span
                          className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-[11px] font-semibold whitespace-nowrap ${statusMeta.pillClass}`}
                        >
                          {isCompleted ? (
                            <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                          ) : isFailed ? (
                            <XCircle className="w-3.5 h-3.5 shrink-0" />
                          ) : (
                            <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" />
                          )}
                          {statusMeta.label}
                        </span>

                        {statusMeta.isActive && (
                          <div className="flex items-center gap-2 max-w-[140px]">
                            <div className="flex-1 h-1.5 rounded-full bg-slate-900 overflow-hidden border border-white/10">
                              <div
                                className={`h-full rounded-full bg-gradient-to-r ${statusMeta.barClass} progress-shimmer transition-all duration-300`}
                                style={{ width: `${Math.max(6, pct)}%` }}
                              />
                            </div>
                            <span className="text-[10px] font-mono text-slate-300 font-bold w-7 text-right">
                              {pct}%
                            </span>
                          </div>
                        )}
                      </div>
                    </td>

                    {/* 2. Jeu / Fichier */}
                    <td className="py-3.5 px-3 align-middle max-w-[290px]">
                      <div className="flex items-center gap-2.5 min-w-0">
                        <div className="w-8 h-10 rounded-md bg-slate-900 border border-white/10 overflow-hidden flex items-center justify-center shrink-0">
                          {job.preview_box_art ? (
                            <img
                              src={job.preview_box_art}
                              alt={job.detected_title || job.original_filename}
                              className="w-full h-full object-cover"
                            />
                          ) : (
                            <Gamepad2
                              className="w-4 h-4 opacity-50"
                              style={{ color: sysInfo?.accent_color || '#94a3b8' }}
                            />
                          )}
                        </div>
                        <div className="min-w-0">
                          <div
                            className="font-bold text-white truncate"
                            title={job.detected_title || job.original_filename}
                          >
                            {job.detected_title || job.original_filename}
                          </div>
                          <div
                            className="text-[11px] font-mono text-slate-400 truncate mt-0.5"
                            title={job.original_filename}
                          >
                            {job.original_filename}
                          </div>
                        </div>
                      </div>
                    </td>

                    {/* 3. Type + version + title_id */}
                    <td className="py-3.5 px-3 align-middle">
                      <div className="flex flex-col items-start gap-1">
                        {job.content_kind === 'update' ? (
                          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-cyan-500/20 border border-cyan-400/30 text-cyan-200 text-[10px] font-bold uppercase whitespace-nowrap">
                            <ArrowUpCircle className="w-3 h-3 shrink-0" />
                            Update{job.version ? ` ${job.version}` : ''}
                          </span>
                        ) : job.content_kind === 'dlc' ? (
                          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-fuchsia-500/20 border border-fuchsia-400/30 text-fuchsia-200 text-[10px] font-bold uppercase whitespace-nowrap">
                            <Package className="w-3 h-3 shrink-0" />
                            DLC{job.version ? ` ${job.version}` : ''}
                          </span>
                        ) : (
                          <span className="inline-flex items-center px-2 py-0.5 rounded-md bg-violet-500/20 border border-violet-400/30 text-violet-200 text-[10px] font-bold uppercase">
                            Jeu
                          </span>
                        )}

                        {job.title_id && (
                          <span
                            className="px-1.5 py-0.5 rounded bg-slate-900/90 border border-white/8 text-[10px] font-mono text-slate-400 max-w-[125px] truncate"
                            title={`Title ID : ${job.title_id}`}
                          >
                            {job.title_id}
                          </span>
                        )}
                      </div>
                    </td>

                    {/* 4. Console */}
                    <td className="py-3.5 px-3 align-middle">
                      {sysInfo ? (
                        <span
                          className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11px] font-bold text-white border whitespace-nowrap"
                          style={{
                            backgroundColor: `${sysInfo.accent_color}26`,
                            borderColor: `${sysInfo.accent_color}66`,
                          }}
                          title={sysInfo.name}
                        >
                          <span
                            className="w-2 h-2 rounded-full shrink-0"
                            style={{ backgroundColor: sysInfo.accent_color }}
                          />
                          {sysInfo.short_name}
                        </span>
                      ) : job.detected_system ? (
                        <span className="px-2 py-0.5 rounded-md bg-white/5 border border-white/10 text-[11px] font-mono text-slate-300">
                          {job.detected_system}
                        </span>
                      ) : (
                        <span className="text-slate-500">—</span>
                      )}
                    </td>

                    {/* 5. Taille */}
                    <td className="py-3.5 px-3 align-middle text-right font-mono text-slate-300 whitespace-nowrap">
                      {formatBytes(job.file_size)}
                    </td>

                    {/* 6. Détection & Empreinte */}
                    <td className="py-3.5 px-3 align-middle max-w-[180px]">
                      <div className="space-y-1">
                        {job.detection_method ? (
                          <div
                            className="text-[11px] text-slate-300 truncate"
                            title={job.detection_method}
                          >
                            {job.detection_method}
                          </div>
                        ) : (
                          <div className="text-[11px] text-slate-500">—</div>
                        )}
                        {job.crc32 && (
                          <div
                            className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-slate-900/90 border border-white/8 text-[10px] font-mono text-cyan-300/90"
                            title={`CRC32 : ${job.crc32}`}
                          >
                            <Hash className="w-2.5 h-2.5 text-slate-500" />
                            {job.crc32}
                          </div>
                        )}
                      </div>
                    </td>

                    {/* 7. Détail / Résultat */}
                    <td className="py-3.5 px-3 align-middle max-w-[280px]">
                      {isFailed ? (
                        (() => {
                          const failMeta = classifyJobFailure(job.error);
                          const purged = isStagingPurged(job);
                          return (
                            <div className="space-y-1.5">
                              <div className="flex flex-wrap items-center gap-1.5">
                                <span
                                  className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded border text-[10px] font-bold uppercase tracking-wide ${failMeta.badgeClass}`}
                                >
                                  {failMeta.category === 'duplicate' ? (
                                    <Copy className="w-2.5 h-2.5 shrink-0" />
                                  ) : failMeta.category === 'disk_space' ? (
                                    <HardDrive className="w-2.5 h-2.5 shrink-0" />
                                  ) : failMeta.category === 'interrupted' ? (
                                    <AlertTriangle className="w-2.5 h-2.5 shrink-0" />
                                  ) : (
                                    <XCircle className="w-2.5 h-2.5 shrink-0" />
                                  )}
                                  {failMeta.label}
                                </span>
                                {purged && (
                                  <span
                                    className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-emerald-500/12 border border-emerald-400/30 text-emerald-300 text-[10px] font-medium"
                                    title="Le fichier temporaire a été supprimé de la zone tampon (/data/staging)"
                                  >
                                    <ShieldCheck className="w-2.5 h-2.5 shrink-0" />
                                    Zone tampon purgée
                                  </span>
                                )}
                              </div>
                              <div
                                className="text-xs text-rose-300 line-clamp-2 leading-relaxed"
                                title={job.error || job.stage_detail || ''}
                              >
                                {job.error || job.stage_detail || 'Échec de l’importation'}
                              </div>
                            </div>
                          );
                        })()
                      ) : (
                        <div
                          className="text-xs text-slate-400 line-clamp-2 leading-relaxed"
                          title={job.stage_detail || ''}
                        >
                          {job.stage_detail || '—'}
                        </div>
                      )}
                    </td>

                    {/* 8. Date */}
                    <td
                      className="py-3.5 px-3 align-middle text-[11px] font-mono text-slate-400 whitespace-nowrap"
                      title={formatFrenchFullDate(dateRaw)}
                    >
                      {formatFrenchShortDate(dateRaw)}
                    </td>

                    {/* 9. Actions */}
                    <td className="py-3.5 pl-3 pr-5 align-middle text-right">
                      <div className="inline-flex items-center justify-end gap-1.5">
                        {(isCompleted || (isFailed && classifyJobFailure(job.error).category === 'duplicate')) &&
                          job.game_id && (
                            <button
                              type="button"
                              onClick={() => onOpenGame(job.game_id!)}
                              className={`px-2.5 py-1.5 rounded-lg border text-[11px] font-semibold inline-flex items-center gap-1 transition cursor-pointer ${
                                isCompleted
                                  ? 'bg-emerald-500/15 hover:bg-emerald-500/25 border-emerald-500/35 text-emerald-300'
                                  : 'bg-indigo-500/15 hover:bg-indigo-500/25 border-indigo-400/35 text-indigo-200'
                              }`}
                              title={
                                isCompleted
                                  ? 'Ouvrir la fiche du jeu'
                                  : 'Ouvrir le jeu existant déjà présent dans la bibliothèque'
                              }
                            >
                              <Eye className="w-3.5 h-3.5" />
                              {isCompleted ? 'Voir' : 'Existant'}
                            </button>
                          )}
                        <button
                          type="button"
                          onClick={() => onDeleteJob(job.id)}
                          className="p-1.5 rounded-lg bg-white/5 hover:bg-rose-500/20 border border-transparent hover:border-rose-500/30 text-slate-400 hover:text-rose-300 transition cursor-pointer"
                          title="Supprimer cette entrée"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>
    </section>
  );
};
