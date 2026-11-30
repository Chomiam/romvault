import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowUpCircle,
  CheckCircle2,
  Cpu,
  Eye,
  FileUp,
  Fingerprint,
  FolderInput,
  HardDrive,
  Layers,
  Loader2,
  Package,
  Play,
  Sparkles,
  Trash2,
  Trophy,
  UploadCloud,
  X,
  XCircle,
} from 'lucide-react';
import { api, formatBytes } from '../api';
import { analyzeFileLocally, type StagedImportFile } from '../romPreview';
import type { ConsoleSummary, ImportJob } from '../types';
import { ConsoleArtwork } from './ConsoleArtwork';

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

  // Staging / Preview state (before user confirms launch!)
  const [stagedFiles, setStagedFiles] = useState<StagedImportFile[]>([]);
  const [analyzing, setAnalyzing] = useState(false);

  // Active upload state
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

  const consoleMap = useMemo(() => new Map(consoles.map((c) => [c.id, c])), [consoles]);

  // Poll jobs while any job is active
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

  // Step 1: Stage & pre-analyze dropped/selected files locally (NO upload yet!)
  const handleStageFiles = async (fileList: FileList | null) => {
    if (!fileList || fileList.length === 0) return;
    setError(null);
    setAnalyzing(true);
    try {
      const incoming = Array.from(fileList);
      const analyzed: StagedImportFile[] = [];
      for (const f of incoming) {
        const res = await analyzeFileLocally(f, preselectedSystem || null, consoles);
        analyzed.push(res);
      }
      setStagedFiles((prev) => {
        // Avoid duplicate filename+size in staging
        const existingKeys = new Set(prev.map((x) => `${x.file.name}::${x.file.size}`));
        const deduped = analyzed.filter(
          (a) => !existingKeys.has(`${a.file.name}::${a.file.size}`)
        );
        return [...prev, ...deduped];
      });
    } finally {
      setAnalyzing(false);
      if (fileInputRef.current) fileInputRef.current.value = '';
    }
  };

  const removeStaged = (id: string) => {
    setStagedFiles((prev) => prev.filter((f) => f.id !== id));
  };

  const setStagedOverride = (id: string, sysId: string) => {
    setStagedFiles((prev) =>
      prev.map((f) => (f.id === id ? { ...f, overrideSystemId: sysId || null } : f))
    );
  };

  // Computed preview statistics & console groupings
  const previewStats = useMemo(() => {
    let totalBytes = 0;
    let baseCount = 0;
    let updateCount = 0;
    let dlcCount = 0;
    const groups = new Map<
      string,
      { systemId: string | null; files: StagedImportFile[]; bytes: number }
    >();

    for (const sf of stagedFiles) {
      totalBytes += sf.file.size;
      if (sf.contentKind === 'base') baseCount++;
      else if (sf.contentKind === 'update') updateCount++;
      else dlcCount++;

      const effSys = sf.overrideSystemId || sf.detectedSystemId;
      const key = effSys || '__auto__';
      const existing = groups.get(key) || { systemId: effSys, files: [], bytes: 0 };
      existing.files.push(sf);
      existing.bytes += sf.file.size;
      groups.set(key, existing);
    }

    // Sort files inside each group: Base -> Update -> DLC
    const kindRank = { base: 0, update: 1, dlc: 2 };
    const sortedGroups = Array.from(groups.values())
      .map((g) => ({
        ...g,
        files: [...g.files].sort(
          (a, b) => kindRank[a.contentKind] - kindRank[b.contentKind] || a.file.name.localeCompare(b.file.name)
        ),
      }))
      .sort((a, b) => {
        if (a.systemId === null) return 1;
        if (b.systemId === null) return -1;
        return b.bytes - a.bytes;
      });

    const detectedConsolesCount = sortedGroups.filter((g) => g.systemId !== null).length;
    return {
      totalBytes,
      baseCount,
      updateCount,
      dlcCount,
      detectedConsolesCount,
      groups: sortedGroups,
    };
  }, [stagedFiles]);

  // Step 2: Launch validated batch upload (sorted Base -> Update -> DLC, 32MB chunks)
  const handleLaunchImport = async () => {
    if (stagedFiles.length === 0 || uploading) return;
    const kindRank = { base: 0, update: 1, dlc: 2 };
    const ordered = [...stagedFiles].sort(
      (a, b) => kindRank[a.contentKind] - kindRank[b.contentKind]
    );

    const totalBatchBytes = ordered.reduce((acc, s) => acc + s.file.size, 0);
    let completedBatchBytes = 0;

    setError(null);
    setUploading(true);
    setUploadPct(0);
    setOverallPct(0);

    const errors: string[] = [];

    for (let i = 0; i < ordered.length; i++) {
      const item = ordered[i];
      const targetSys = item.overrideSystemId || item.detectedSystemId;
      setCurrentFileLabel(`Fichier ${i + 1} / ${ordered.length} : ${item.file.name}`);
      setUploadPct(0);
      setUploadStats(`0 o / ${formatBytes(item.file.size)}`);

      try {
        await api.uploadFileChunked(item.file, targetSys, (loaded, total) => {
          const pct = Math.round((loaded / Math.max(total, 1)) * 100);
          setUploadPct(pct);
          setUploadStats(`${formatBytes(loaded)} / ${formatBytes(total)} (${pct}%)`);
          const batchLoaded = completedBatchBytes + loaded;
          setOverallPct(Math.round((batchLoaded / Math.max(totalBatchBytes, 1)) * 100));
        });
        completedBatchBytes += item.file.size;
        setStagedFiles((prev) => prev.filter((x) => x.id !== item.id));
        onJobsChanged();
      } catch (e) {
        const msg = e instanceof Error ? e.message : 'Erreur upload';
        errors.push(`${item.file.name} : ${msg}`);
        completedBatchBytes += item.file.size;
      }
    }

    if (errors.length > 0) {
      setError(`Certains fichiers ont échoué : ${errors.join(' • ')}`);
    }

    setUploading(false);
    setUploadPct(0);
    setOverallPct(0);
    setCurrentFileLabel('');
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
      {/* Header */}
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl sm:text-3xl font-bold text-white">Centre d’importation</h1>
          <p className="text-sm text-slate-400 mt-1">
            Déposez vos fichiers pour prévisualiser le tri par console et le volume, ajustez si besoin, puis validez le lancement.
          </p>
        </div>

        {counts.done > 0 && (
          <button
            onClick={handleClearFinished}
            className="px-3.5 py-2 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-300 text-xs font-medium flex items-center gap-1.5 cursor-pointer w-fit"
          >
            <Trash2 className="w-3.5 h-3.5" />
            Nettoyer l’historique
          </button>
        )}
      </div>

      {/* Top 2-Column Workspace: Dropzone (Left) + Staged Preview & Stats (Right) */}
      <div className="grid grid-cols-1 xl:grid-cols-12 gap-6 items-start">
        {/* LEFT COLUMN: Dropzone + Upload Progress */}
        <div className="xl:col-span-5 glass-card rounded-3xl p-5 space-y-4">
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-bold uppercase tracking-wider text-slate-400">
              1. Sélection des fichiers
            </span>
            <select
              value={preselectedSystem}
              onChange={(e) => setPreselectedSystem(e.target.value)}
              className="px-3 py-1.5 rounded-xl bg-slate-950/80 border border-white/10 text-xs text-slate-200 focus:outline-none focus:border-violet-500/60 max-w-[220px]"
            >
              <option value="">✨ Détection auto</option>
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
              handleStageFiles(e.dataTransfer.files);
            }}
            onClick={() => !uploading && fileInputRef.current?.click()}
            className={`relative rounded-2xl border-2 border-dashed p-8 text-center transition-all cursor-pointer ${
              dragging
                ? 'border-violet-400 bg-violet-500/15 scale-[1.01]'
                : 'border-white/15 hover:border-violet-500/50 bg-slate-950/45 hover:bg-slate-950/75'
            }`}
          >
            <input
              ref={fileInputRef}
              type="file"
              multiple
              className="hidden"
              onChange={(e) => handleStageFiles(e.target.files)}
            />

            <div className="w-14 h-14 rounded-2xl bg-violet-500/15 border border-violet-500/30 flex items-center justify-center mx-auto mb-3.5">
              {analyzing ? (
                <Loader2 className="w-7 h-7 text-violet-400 animate-spin" />
              ) : (
                <UploadCloud className="w-7 h-7 text-violet-400" />
              )}
            </div>
            <h3 className="text-base font-bold text-white">
              {analyzing ? 'Pré-analyse locale...' : 'Glissez-déposez vos ROMs, Updates & DLC'}
            </h3>
            <p className="text-xs text-slate-400 mt-1 leading-relaxed">
              Aucun fichier n’est envoyé avant votre validation.
              <br />
              Supporte .nsp, .xci, .iso, .rvz, .chd, .zip, .7z, .rar...
            </p>
          </div>

          {/* Live Upload Progress Card */}
          {uploading && (
            <div className="rounded-2xl bg-violet-500/10 border border-violet-500/35 p-4 space-y-3">
              <div className="flex items-center justify-between gap-2 text-xs text-violet-200 font-semibold">
                <span className="flex items-center gap-1.5 truncate">
                  <Loader2 className="w-4 h-4 animate-spin shrink-0 text-violet-400" />
                  <span className="truncate">{currentFileLabel || 'Envoi vers le NAS...'}</span>
                </span>
                <span className="font-mono shrink-0">{uploadStats}</span>
              </div>
              <div className="h-2.5 rounded-full bg-slate-950 overflow-hidden border border-white/10">
                <div
                  className="h-full bg-gradient-to-r from-violet-500 to-cyan-400 transition-all duration-150"
                  style={{ width: `${uploadPct}%` }}
                />
              </div>
              <div className="flex items-center justify-between text-[11px] text-slate-300">
                <span>Progression globale du lot (blocs 32 Mo)</span>
                <span className="font-mono font-bold text-cyan-300">{overallPct}%</span>
              </div>
            </div>
          )}

          {error && (
            <div className="px-4 py-3 rounded-xl bg-rose-500/10 border border-rose-500/30 text-rose-300 text-xs">
              {error}
            </div>
          )}
        </div>

        {/* RIGHT COLUMN: Staged Preview, Volume Evaluation & Console Grouping */}
        <div className="xl:col-span-7 glass-card rounded-3xl p-5 space-y-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <span className="text-xs font-bold uppercase tracking-wider text-cyan-300">
                2. Prévisualisation & Évaluation du lot
              </span>
              <p className="text-xs text-slate-400 mt-0.5">
                Vérifiez le volume, les consoles détectées et le regroupement Jeux / Updates / DLC avant de lancer.
              </p>
            </div>
            {stagedFiles.length > 0 && !uploading && (
              <button
                onClick={() => setStagedFiles([])}
                className="px-3 py-1.5 rounded-lg bg-white/5 hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 text-xs font-medium transition cursor-pointer"
              >
                Vider
              </button>
            )}
          </div>

          {stagedFiles.length === 0 ? (
            <div className="rounded-2xl border border-dashed border-white/10 bg-slate-950/35 py-12 px-6 text-center">
              <Layers className="w-9 h-9 text-slate-600 mx-auto mb-2.5" />
              <p className="text-sm font-medium text-slate-300">Aucun fichier en attente de validation</p>
              <p className="text-xs text-slate-500 mt-1">
                Déposez un ou plusieurs fichiers à gauche pour voir le récapitulatif par console et l’estimation du volume.
              </p>
            </div>
          ) : (
            <>
              {/* Batch Evaluation KPI Bar */}
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
                <PreviewStat
                  icon={<HardDrive className="w-4 h-4 text-emerald-400" />}
                  label="Volume total"
                  value={formatBytes(previewStats.totalBytes)}
                />
                <PreviewStat
                  icon={<FileUp className="w-4 h-4 text-violet-400" />}
                  label="Jeux de base"
                  value={String(previewStats.baseCount)}
                />
                <PreviewStat
                  icon={<Package className="w-4 h-4 text-fuchsia-400" />}
                  label="Updates / DLC"
                  value={`${previewStats.updateCount} / ${previewStats.dlcCount}`}
                />
                <PreviewStat
                  icon={<Cpu className="w-4 h-4 text-cyan-400" />}
                  label="Consoles"
                  value={String(previewStats.detectedConsolesCount)}
                />
              </div>

              {/* Grouped by Console */}
              <div className="space-y-3 max-h-[380px] overflow-y-auto pr-1">
                {previewStats.groups.map((grp) => {
                  const cInfo = grp.systemId ? consoleMap.get(grp.systemId) : null;
                  const accent = cInfo?.accent_color || '#f59e0b';
                  return (
                    <div
                      key={grp.systemId || '__auto__'}
                      className="rounded-2xl bg-slate-950/70 border border-white/10 overflow-hidden"
                    >
                      {/* Console Group Header */}
                      <div
                        className="px-4 py-2.5 flex items-center justify-between gap-3 border-b border-white/8"
                        style={{
                          background: `linear-gradient(90deg, ${accent}22, transparent 70%)`,
                        }}
                      >
                        <div className="flex items-center gap-3 min-w-0">
                          {cInfo ? (
                            <div className="w-11 h-8 rounded-lg bg-slate-950/80 border border-white/10 p-1 flex items-center justify-center shrink-0">
                              <ConsoleArtwork
                                systemId={cInfo.id}
                                accentColor={cInfo.accent_color}
                                className="w-full h-full"
                              />
                            </div>
                          ) : (
                            <div className="w-11 h-8 rounded-lg bg-amber-500/15 border border-amber-500/30 flex items-center justify-center shrink-0">
                              <Cpu className="w-4 h-4 text-amber-400" />
                            </div>
                          )}
                          <div className="min-w-0">
                            <div className="text-sm font-bold text-white truncate">
                              {cInfo ? cInfo.name : 'Détection serveur (7zz / Hasheous)'}
                            </div>
                            <div className="text-[11px] text-slate-400 font-mono">
                              {grp.files.length} fichier{grp.files.length > 1 ? 's' : ''} •{' '}
                              {formatBytes(grp.bytes)}
                            </div>
                          </div>
                        </div>
                      </div>

                      {/* Files inside Console Group */}
                      <div className="divide-y divide-white/6">
                        {grp.files.map((sf) => (
                          <div
                            key={sf.id}
                            className="px-4 py-2.5 flex flex-wrap items-center justify-between gap-2 text-xs"
                          >
                            <div className="min-w-0 flex-1">
                              <div className="flex flex-wrap items-center gap-1.5">
                                {sf.contentKind === 'update' ? (
                                  <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-cyan-500/20 text-cyan-300 text-[10px] font-bold uppercase">
                                    <ArrowUpCircle className="w-3 h-3" />
                                    Update {sf.version || ''}
                                  </span>
                                ) : sf.contentKind === 'dlc' ? (
                                  <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-fuchsia-500/20 text-fuchsia-300 text-[10px] font-bold uppercase">
                                    <Package className="w-3 h-3" />
                                    DLC
                                  </span>
                                ) : (
                                  <span className="px-1.5 py-0.5 rounded bg-violet-500/20 text-violet-200 text-[10px] font-bold uppercase">
                                    Jeu
                                  </span>
                                )}
                                <span className="font-medium text-white truncate max-w-xs sm:max-w-sm">
                                  {sf.file.name}
                                </span>
                              </div>
                              <div className="text-[10px] text-slate-500 mt-0.5 flex items-center gap-2 font-mono">
                                <span>{formatBytes(sf.file.size)}</span>
                                <span>•</span>
                                <span>{sf.detectionHint}</span>
                                {sf.titleId && <span>• [{sf.titleId}]</span>}
                              </div>
                            </div>

                            <div className="flex items-center gap-2 shrink-0">
                              <select
                                disabled={uploading}
                                value={sf.overrideSystemId || sf.detectedSystemId || ''}
                                onChange={(e) => setStagedOverride(sf.id, e.target.value)}
                                className="px-2 py-1 rounded-lg bg-slate-900 border border-white/10 text-[11px] text-slate-200 max-w-[140px]"
                              >
                                <option value="">Auto (serveur)</option>
                                {consoles.map((c) => (
                                  <option key={c.id} value={c.id}>
                                    {c.short_name} (/{c.id})
                                  </option>
                                ))}
                              </select>
                              <button
                                type="button"
                                disabled={uploading}
                                onClick={() => removeStaged(sf.id)}
                                className="p-1 rounded-lg hover:bg-rose-500/20 text-slate-500 hover:text-rose-300 cursor-pointer disabled:opacity-40"
                                title="Retirer du lot"
                              >
                                <X className="w-3.5 h-3.5" />
                              </button>
                            </div>
                          </div>
                        ))}
                      </div>
                    </div>
                  );
                })}
              </div>

              {/* Validation & Launch Button */}
              <div className="pt-2 border-t border-white/10 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
                <div className="text-xs text-slate-400">
                  Ordre d’envoi automatique : <span className="text-slate-200 font-medium">Jeux de base → Updates → DLC</span> + scraping auto.
                </div>
                <button
                  type="button"
                  disabled={uploading || stagedFiles.length === 0}
                  onClick={handleLaunchImport}
                  className="px-6 py-3 rounded-xl bg-gradient-to-r from-violet-600 via-indigo-600 to-cyan-600 hover:from-violet-500 hover:via-indigo-500 hover:to-cyan-500 disabled:opacity-50 text-white font-bold text-sm shadow-lg shadow-violet-600/25 flex items-center justify-center gap-2 transition cursor-pointer shrink-0"
                >
                  {uploading ? (
                    <Loader2 className="w-4 h-4 animate-spin" />
                  ) : (
                    <Play className="w-4 h-4 fill-current" />
                  )}
                  Valider & Lancer l’import ({stagedFiles.length} • {formatBytes(previewStats.totalBytes)})
                </button>
              </div>
            </>
          )}
        </div>
      </div>

      {/* Bottom Section: Live Import & Scraping Queue */}
      <div className="space-y-4 pt-2">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-lg font-bold text-white flex items-center gap-2">
            <Sparkles className="w-5 h-5 text-violet-400" />
            Suivi d’importation & Scraping
          </h2>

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
                className={`px-3 py-1.5 rounded-xl text-xs font-semibold border transition cursor-pointer ${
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
        </div>

        <div className="space-y-3">
          {visibleJobs.length === 0 ? (
            <div className="glass-card rounded-2xl p-8 text-center text-slate-400 text-sm">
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
                  className={`glass-card rounded-2xl p-4 sm:p-5 space-y-3.5 border transition ${
                    isManual
                      ? 'border-amber-500/45 shadow-lg shadow-amber-500/10'
                      : isFailed
                      ? 'border-rose-500/35'
                      : isCompleted
                      ? 'border-emerald-500/25'
                      : 'border-white/10'
                  }`}
                >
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

                        {job.detection_method && (
                          <span className="px-2 py-0.5 rounded-md text-[11px] bg-white/8 text-slate-300">
                            {job.detection_method}
                          </span>
                        )}
                      </div>

                      <p className="text-xs text-slate-400 mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1">
                        <span
                          className={
                            isManual
                              ? 'text-amber-300 font-medium'
                              : isFailed
                              ? 'text-rose-300'
                              : 'text-slate-300'
                          }
                        >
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
                  <div className="space-y-2">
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
                            Choisissez la console ES-DE correspondante pour finaliser le placement et le scraping.
                          </p>
                        </div>
                      </div>

                      {job.candidates.length > 0 && (
                        <div className="flex flex-wrap gap-2">
                          {job.candidates.slice(0, 6).map((cand) => (
                            <button
                              key={cand.system_id}
                              disabled={resolvingId === job.id}
                              onClick={() => handleResolveManual(job, cand.system_id)}
                              className="px-3 py-1.5 rounded-lg bg-amber-500/20 hover:bg-amber-500/35 border border-amber-400/40 text-amber-100 text-xs font-medium flex items-center gap-1.5 transition cursor-pointer"
                            >
                              <span>{cand.system_name}</span>
                              <span className="text-[10px] opacity-75">({cand.reason})</span>
                            </button>
                          ))}
                        </div>
                      )}

                      <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 pt-1">
                        <select
                          value={manualSystems[job.id] || job.candidates[0]?.system_id || ''}
                          onChange={(e) =>
                            setManualSystems((prev) => ({ ...prev, [job.id]: e.target.value }))
                          }
                          className="px-3 py-2 rounded-xl bg-slate-950/90 border border-white/15 text-sm text-white"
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
                          className="px-3 py-2 rounded-xl bg-slate-950/90 border border-white/15 text-sm text-white placeholder-slate-500"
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
    </div>
  );
};

const PreviewStat: React.FC<{ icon: React.ReactNode; label: string; value: string }> = ({
  icon,
  label,
  value,
}) => (
  <div className="p-3 rounded-xl bg-slate-950/65 border border-white/8">
    <div className="flex items-center gap-1.5 text-[11px] text-slate-400">
      {icon}
      <span>{label}</span>
    </div>
    <div className="text-lg font-bold text-white font-display mt-1">{value}</div>
  </div>
);
