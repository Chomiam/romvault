import React, { useEffect, useRef, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Eye,
  FileUp,
  Fingerprint,
  FolderInput,
  Loader2,
  Sparkles,
  Trash2,
  Trophy,
  UploadCloud,
  XCircle,
} from 'lucide-react';
import { api, formatBytes } from '../api';
import type { ConsoleSummary, ImportJob } from '../types';

interface Props {
  consoles: ConsoleSummary[];
  jobs: ImportJob[];
  onJobsChanged: () => void;
  onOpenGame: (gameId: number) => void;
}

const PIPELINE_STEPS = [
  { key: 'hashing', label: 'Empreinte', icon: Fingerprint, minProgress: 20 },
  { key: 'detecting', label: 'Détection', icon: Cpu, minProgress: 38 },
  { key: 'moving', label: 'ES-DE', icon: FolderInput, minProgress: 60 },
  { key: 'scraping', label: 'Scraping', icon: Sparkles, minProgress: 76 },
  { key: 'checking_ra', label: 'Succès RA', icon: Trophy, minProgress: 92 },
];

export const ImportView: React.FC<Props> = ({
  consoles,
  jobs,
  onJobsChanged,
  onOpenGame,
}) => {
  const [dragging, setDragging] = useState(false);
  const [preselectedSystem, setPreselectedSystem] = useState<string>('');
  const [uploading, setUploading] = useState(false);
  const [uploadPct, setUploadPct] = useState(0);
  const [uploadStats, setUploadStats] = useState('');
  const [currentFileLabel, setCurrentFileLabel] = useState('');
  const [overallPct, setOverallPct] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [filter, setFilter] = useState<'all' | 'active' | 'manual' | 'done'>('all');
  const fileInputRef = useRef<HTMLInputElement>(null);

  // Per-job manual selection state
  const [manualSystems, setManualSystems] = useState<Record<string, string>>({});
  const [manualTitles, setManualTitles] = useState<Record<string, string>>({});
  const [resolvingId, setResolvingId] = useState<string | null>(null);

  // Poll jobs faster while any job is active
  const hasActiveJobs = jobs.some(
    (j) => !['completed', 'failed', 'needs_manual'].includes(j.status)
  );

  useEffect(() => {
    if (!hasActiveJobs) return;
    const t = setInterval(() => {
      onJobsChanged();
    }, 1500);
    return () => clearInterval(t);
  }, [hasActiveJobs, onJobsChanged]);

  const sortFilesBaseFirst = (files: File[]): File[] => {
    const rank = (name: string): number => {
      const lower = name.toLowerCase();
      const tidMatch = name.match(/(?:^|[^0-9a-fA-F])(0100[0-9a-fA-F]{12})(?:$|[^0-9a-fA-F])/);
      if (tidMatch) {
        const suffix = tidMatch[1].slice(13).toUpperCase();
        if (suffix === '000') return 0; // Base
        if (suffix === '800') return 1; // Update
        return 2; // DLC
      }
      if (lower.includes('[dlc]') || lower.includes('(dlc)') || lower.includes(' dlc')) return 2;
      if (lower.includes('[upd]') || lower.includes('[update]') || lower.includes('(update)')) return 1;
      return 0;
    };
    return [...files].sort((a, b) => rank(a.name) - rank(b.name));
  };

  const handleFiles = async (fileList: FileList | null) => {
    if (!fileList || fileList.length === 0) return;
    const files = sortFilesBaseFirst(Array.from(fileList));
    const totalBatchBytes = files.reduce((acc, f) => acc + f.size, 0);
    let completedBatchBytes = 0;

    setError(null);
    setUploading(true);
    setUploadPct(0);
    setOverallPct(0);

    const errors: string[] = [];

    for (let i = 0; i < files.length; i++) {
      const file = files[i];
      setCurrentFileLabel(`Fichier ${i + 1} / ${files.length} : ${file.name}`);
      setUploadPct(0);
      setUploadStats(`0 o / ${formatBytes(file.size)}`);

      try {
        await api.uploadFileChunked(file, preselectedSystem || null, (loaded, total) => {
          const pct = Math.round((loaded / Math.max(total, 1)) * 100);
          setUploadPct(pct);
          setUploadStats(`${formatBytes(loaded)} / ${formatBytes(total)} (${pct}%)`);
          const batchLoaded = completedBatchBytes + loaded;
          setOverallPct(Math.round((batchLoaded / Math.max(totalBatchBytes, 1)) * 100));
        });
        completedBatchBytes += file.size;
        onJobsChanged();
      } catch (e) {
        const msg = e instanceof Error ? e.message : 'Erreur upload';
        errors.push(`${file.name} : ${msg}`);
        completedBatchBytes += file.size;
      }
    }

    if (errors.length > 0) {
      setError(`Certains fichiers ont échoué : ${errors.join(' • ')}`);
    }

    setUploading(false);
    setUploadPct(0);
    setOverallPct(0);
    setCurrentFileLabel('');
    if (fileInputRef.current) fileInputRef.current.value = '';
  };

  const handleResolveManual = async (job: ImportJob, systemOverride?: string) => {
    const sysId = systemOverride || manualSystems[job.id] || job.candidates[0]?.system_id;
    if (!sysId) return;
    setResolvingId(job.id);
    setError(null);
    try {
      await api.resolveImportJob(job.id, sysId, manualTitles[job.id]);
      onJobsChanged();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Impossible de reprendre l’importation');
    } finally {
      setResolvingId(null);
    }
  };

  const handleDeleteJob = async (id: string) => {
    await api.deleteImportJob(id);
    onJobsChanged();
  };

  const handleClearFinished = async () => {
    await api.clearFinishedJobs();
    onJobsChanged();
  };

  const consoleMap = new Map(consoles.map((c) => [c.id, c]));

  const counts = {
    all: jobs.length,
    active: jobs.filter((j) => !['completed', 'failed', 'needs_manual'].includes(j.status)).length,
    manual: jobs.filter((j) => j.status === 'needs_manual').length,
    done: jobs.filter((j) => j.status === 'completed' || j.status === 'failed').length,
  };

  const visibleJobs = jobs.filter((j) => {
    if (filter === 'active') return !['completed', 'failed', 'needs_manual'].includes(j.status);
    if (filter === 'manual') return j.status === 'needs_manual';
    if (filter === 'done') return j.status === 'completed' || j.status === 'failed';
    return true;
  });

  return (
    <div className="space-y-6">
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl sm:text-3xl font-bold text-white">Importation intelligente</h1>
          <p className="text-sm text-slate-400 mt-1">
            Déposez vos ROMs : détection automatique de la console (extension, ZIP, en-têtes binaires, ScreenScraper), placement ES-DE, scraping et RetroAchievements.
          </p>
        </div>

        {counts.done > 0 && (
          <button
            onClick={handleClearFinished}
            className="px-3.5 py-2 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-300 text-xs font-medium flex items-center gap-1.5 cursor-pointer w-fit"
          >
            <Trash2 className="w-3.5 h-3.5" />
            Nettoyer les terminés
          </button>
        )}
      </div>

      {/* Dropzone Card */}
      <div className="glass-card rounded-3xl p-6 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="text-xs font-semibold uppercase tracking-wider text-slate-400">
            Console cible (optionnel)
          </div>
          <select
            value={preselectedSystem}
            onChange={(e) => setPreselectedSystem(e.target.value)}
            className="px-3.5 py-2 rounded-xl bg-slate-950/80 border border-white/10 text-sm text-slate-200 focus:outline-none focus:border-violet-500/60"
          >
            <option value="">✨ Détection automatique (recommandé)</option>
            {consoles.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name} (/{c.id})
              </option>
            ))}
          </select>
        </div>

        <div
          onDragOver={(e) => {
            e.preventDefault();
            setDragging(true);
          }}
          onDragLeave={() => setDragging(false)}
          onDrop={(e) => {
            e.preventDefault();
            setDragging(false);
            handleFiles(e.dataTransfer.files);
          }}
          onClick={() => !uploading && fileInputRef.current?.click()}
          className={`relative rounded-2xl border-2 border-dashed p-10 text-center transition-all cursor-pointer ${
            dragging
              ? 'border-violet-400 bg-violet-500/15 scale-[1.01]'
              : 'border-white/15 hover:border-violet-500/50 bg-slate-950/40 hover:bg-slate-950/70'
          }`}
        >
          <input
            ref={fileInputRef}
            type="file"
            multiple
            className="hidden"
            onChange={(e) => handleFiles(e.target.files)}
          />

          <div className="w-16 h-16 rounded-2xl bg-violet-500/15 border border-violet-500/30 flex items-center justify-center mx-auto mb-4">
            <UploadCloud className="w-8 h-8 text-violet-400" />
          </div>
          <h3 className="text-lg font-bold text-white">
            Glissez-déposez vos fichiers ROM ici
          </h3>
          <p className="text-sm text-slate-400 mt-1">
            ou cliquez pour sélectionner plusieurs fichiers (.nes, .sfc, .gba, .nds, .z64, .chd, .iso, .zip, .7z...)
          </p>

          {uploading && (
            <div className="mt-6 max-w-lg mx-auto space-y-3 text-left" onClick={(e) => e.stopPropagation()}>
              <div className="space-y-1.5">
                <div className="flex items-center justify-between gap-2 text-xs text-violet-200 font-medium">
                  <span className="flex items-center gap-1.5 truncate">
                    <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" />
                    <span className="truncate">{currentFileLabel || 'Transfert vers le NAS...'}</span>
                  </span>
                  <span className="font-mono shrink-0">{uploadStats}</span>
                </div>
                <div className="h-2.5 rounded-full bg-slate-900 overflow-hidden border border-white/10">
                  <div
                    className="h-full bg-gradient-to-r from-violet-500 to-cyan-400 transition-all duration-150"
                    style={{ width: `${uploadPct}%` }}
                  />
                </div>
              </div>
              <div className="flex items-center justify-between text-[11px] text-slate-400">
                <span>Progression globale du lot (blocs 32 Mo)</span>
                <span className="font-mono text-slate-300">{overallPct}%</span>
              </div>
            </div>
          )}
        </div>

        {error && (
          <div className="px-4 py-3 rounded-xl bg-rose-500/10 border border-rose-500/30 text-rose-300 text-sm">
            {error}
          </div>
        )}
      </div>

      {/* Filter Tabs */}
      <div className="flex flex-wrap items-center gap-2">
        {[
          { id: 'all', label: `Toutes (${counts.all})` },
          { id: 'active', label: `En cours (${counts.active})` },
          { id: 'manual', label: `Sélection manuelle (${counts.manual})` },
          { id: 'done', label: `Terminées (${counts.done})` },
        ].map((tab) => (
          <button
            key={tab.id}
            onClick={() => setFilter(tab.id as typeof filter)}
            className={`px-3.5 py-2 rounded-xl text-xs font-semibold border transition cursor-pointer ${
              filter === tab.id
                ? tab.id === 'manual' && counts.manual > 0
                  ? 'bg-amber-500/20 border-amber-500/40 text-amber-300'
                  : 'bg-violet-600/25 border-violet-500/40 text-violet-200'
                : 'bg-slate-950/60 border-white/10 text-slate-400 hover:text-white'
            }`}
          >
            {tab.label}
          </button>
        ))}
      </div>

      {/* Detailed Import Queue */}
      <div className="space-y-4">
        {visibleJobs.length === 0 ? (
          <div className="glass-card rounded-2xl p-10 text-center text-slate-400 text-sm">
            <FileUp className="w-8 h-8 text-slate-600 mx-auto mb-2" />
            Aucune tâche d’importation dans cette catégorie.
          </div>
        ) : (
          visibleJobs.map((job) => {
            const sysInfo = job.detected_system ? consoleMap.get(job.detected_system) : null;
            const isManual = job.status === 'needs_manual';
            const isFailed = job.status === 'failed';
            const isCompleted = job.status === 'completed';

            return (
              <div
                key={job.id}
                className={`glass-card rounded-2xl p-5 space-y-4 border transition ${
                  isManual
                    ? 'border-amber-500/45 shadow-lg shadow-amber-500/10'
                    : isFailed
                    ? 'border-rose-500/35'
                    : isCompleted
                    ? 'border-emerald-500/25'
                    : 'border-white/10'
                }`}
              >
                {/* Header Row */}
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      {isCompleted ? (
                        <CheckCircle2 className="w-5 h-5 text-emerald-400 shrink-0" />
                      ) : isFailed ? (
                        <XCircle className="w-5 h-5 text-rose-400 shrink-0" />
                      ) : isManual ? (
                        <AlertTriangle className="w-5 h-5 text-amber-400 shrink-0" />
                      ) : (
                        <Loader2 className="w-5 h-5 text-violet-400 animate-spin shrink-0" />
                      )}

                      <h3 className="font-bold text-white truncate">{job.original_filename}</h3>

                      <span className="text-xs font-mono text-slate-400">
                        {formatBytes(job.file_size)}
                      </span>

                      {sysInfo && (
                        <span
                          className="px-2.5 py-0.5 rounded-md text-[11px] font-bold uppercase text-white"
                          style={{ backgroundColor: sysInfo.accent_color }}
                        >
                          {sysInfo.short_name}
                        </span>
                      )}

                      {job.content_kind === 'update' && (
                        <span className="px-2 py-0.5 rounded-md text-[11px] font-bold uppercase bg-cyan-500/20 border border-cyan-500/40 text-cyan-300">
                          Mise à jour {job.version ? `(${job.version})` : ''}
                        </span>
                      )}

                      {job.content_kind === 'dlc' && (
                        <span className="px-2 py-0.5 rounded-md text-[11px] font-bold uppercase bg-fuchsia-500/20 border border-fuchsia-500/40 text-fuchsia-300">
                          DLC
                        </span>
                      )}

                      {job.title_id && (
                        <span className="px-2 py-0.5 rounded-md text-[10px] font-mono bg-slate-900 border border-white/10 text-slate-400">
                          {job.title_id}
                        </span>
                      )}

                      {job.detection_method && (
                        <span className="px-2 py-0.5 rounded-md text-[11px] bg-white/8 text-slate-300">
                          {job.detection_method}
                        </span>
                      )}
                    </div>

                    <p className="text-xs text-slate-400 mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1">
                      <span className={isManual ? 'text-amber-300 font-medium' : isFailed ? 'text-rose-300' : 'text-slate-300'}>
                        {job.error || job.stage_detail}
                      </span>
                      {job.crc32 && (
                        <span className="font-mono text-[11px] text-slate-500">
                          CRC32: {job.crc32}
                        </span>
                      )}
                    </p>
                  </div>

                  <div className="flex items-center gap-2 shrink-0">
                    {isCompleted && job.game_id && (
                      <button
                        onClick={() => onOpenGame(job.game_id!)}
                        className="px-3.5 py-1.5 rounded-xl bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/30 text-emerald-300 text-xs font-semibold flex items-center gap-1.5 cursor-pointer"
                      >
                        <Eye className="w-3.5 h-3.5" />
                        Voir le jeu
                      </button>
                    )}
                    <button
                      onClick={() => handleDeleteJob(job.id)}
                      className="p-2 rounded-lg bg-white/5 hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 transition cursor-pointer"
                      title="Supprimer cette tâche"
                    >
                      <Trash2 className="w-4 h-4" />
                    </button>
                  </div>
                </div>

                {/* Progress Bar + 5-Step Pipeline */}
                <div className="space-y-2.5">
                  <div className="h-2 rounded-full bg-slate-950 overflow-hidden border border-white/8">
                    <div
                      className={`h-full transition-all duration-500 ${
                        isFailed
                          ? 'bg-rose-500'
                          : isManual
                          ? 'bg-amber-400'
                          : isCompleted
                          ? 'bg-emerald-500'
                          : 'bg-gradient-to-r from-violet-500 via-indigo-500 to-cyan-400'
                      }`}
                      style={{ width: `${job.progress}%` }}
                    />
                  </div>

                  <div className="grid grid-cols-5 gap-2">
                    {PIPELINE_STEPS.map((step) => {
                      const Icon = step.icon;
                      const reached = job.progress >= step.minProgress;
                      const current = job.status === step.key;
                      return (
                        <div
                          key={step.key}
                          className={`flex items-center justify-center sm:justify-start gap-1.5 px-2.5 py-1.5 rounded-lg text-[11px] font-medium border ${
                            current
                              ? 'bg-violet-500/20 border-violet-500/40 text-violet-200'
                              : reached
                              ? 'bg-emerald-500/10 border-emerald-500/20 text-emerald-300'
                              : 'bg-slate-950/50 border-white/5 text-slate-500'
                          }`}
                        >
                          <Icon className="w-3.5 h-3.5 shrink-0" />
                          <span className="hidden sm:inline truncate">{step.label}</span>
                        </div>
                      );
                    })}
                  </div>
                </div>

                {/* Manual Fallback Panel */}
                {isManual && (
                  <div className="rounded-xl bg-amber-500/10 border border-amber-500/30 p-4 space-y-3">
                    <div className="flex items-start gap-2.5">
                      <AlertTriangle className="w-5 h-5 text-amber-400 shrink-0 mt-0.5" />
                      <div>
                        <h4 className="text-sm font-bold text-amber-200">
                          Sélection manuelle de la console requise
                        </h4>
                        <p className="text-xs text-amber-200/80 mt-0.5">
                          L’extension ou les en-têtes du fichier sont ambigus. Choisissez la console ES-DE correspondante pour finaliser le placement et le scraping.
                        </p>
                      </div>
                    </div>

                    {job.candidates.length > 0 && (
                      <div className="space-y-1.5">
                        <div className="text-[11px] font-semibold uppercase tracking-wider text-amber-300/80">
                          Suggestions détectées :
                        </div>
                        <div className="flex flex-wrap gap-2">
                          {job.candidates.slice(0, 6).map((cand) => (
                            <button
                              key={cand.system_id}
                              disabled={resolvingId === job.id}
                              onClick={() => handleResolveManual(job, cand.system_id)}
                              className="px-3 py-1.5 rounded-lg bg-amber-500/20 hover:bg-amber-500/35 border border-amber-400/40 text-amber-100 text-xs font-medium flex items-center gap-1.5 transition cursor-pointer"
                            >
                              <span>{cand.system_name}</span>
                              <span className="text-[10px] opacity-75">
                                ({cand.reason})
                              </span>
                            </button>
                          ))}
                        </div>
                      </div>
                    )}

                    <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 pt-1">
                      <select
                        value={manualSystems[job.id] || job.candidates[0]?.system_id || ''}
                        onChange={(e) =>
                          setManualSystems((prev) => ({ ...prev, [job.id]: e.target.value }))
                        }
                        className="px-3 py-2 rounded-xl bg-slate-950/90 border border-white/15 text-sm text-white focus:outline-none focus:border-amber-400"
                      >
                        <option value="">-- Choisir une console ES-DE --</option>
                        {consoles.map((c) => (
                          <option key={c.id} value={c.id}>
                            {c.name} (/{c.id})
                          </option>
                        ))}
                      </select>

                      <input
                        type="text"
                        value={manualTitles[job.id] ?? job.detected_title ?? ''}
                        onChange={(e) =>
                          setManualTitles((prev) => ({ ...prev, [job.id]: e.target.value }))
                        }
                        placeholder="Titre du jeu (optionnel)"
                        className="px-3 py-2 rounded-xl bg-slate-950/90 border border-white/15 text-sm text-white placeholder-slate-500 focus:outline-none focus:border-amber-400"
                      />

                      <button
                        disabled={
                          resolvingId === job.id ||
                          !(manualSystems[job.id] || job.candidates[0]?.system_id)
                        }
                        onClick={() => handleResolveManual(job)}
                        className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-50 text-slate-950 font-bold text-sm transition cursor-pointer flex items-center justify-center gap-2"
                      >
                        {resolvingId === job.id ? (
                          <Loader2 className="w-4 h-4 animate-spin" />
                        ) : (
                          <CheckCircle2 className="w-4 h-4" />
                        )}
                        Confirmer & Importer
                      </button>
                    </div>
                  </div>
                )}
              </div>
            );
          })
        )}
      </div>
    </div>
  );
};
