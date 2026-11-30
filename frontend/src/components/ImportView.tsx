import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowUpCircle,
  CheckCircle2,
  Cpu,
  Eye,
  Gamepad2,
  HardDrive,
  Layers,
  Loader2,
  Package,
  Play,
  Sparkles,
  Trash2,
  UploadCloud,
  X,
  XCircle,
} from 'lucide-react';
import { api, formatBytes } from '../api';
import type { ConsoleSummary, ImportJob } from '../types';
import { ConsoleArtwork } from './ConsoleArtwork';

interface Props {
  consoles: ConsoleSummary[];
  jobs: ImportJob[];
  onJobsChanged: () => void;
  onOpenGame: (gameId: number) => void;
}

export const ImportView: React.FC<Props> = ({
  consoles,
  jobs,
  onJobsChanged,
  onOpenGame,
}) => {
  const [dragging, setDragging] = useState(false);
  const [preselectedSystem, setPreselectedSystem] = useState<string>('');

  // Upload progress state (streaming to staging for server analysis & pre-scrape)
  const [uploading, setUploading] = useState(false);
  const [uploadPct, setUploadPct] = useState(0);
  const [uploadStats, setUploadStats] = useState('');
  const [currentFileLabel, setCurrentFileLabel] = useState('');
  const [overallPct, setOverallPct] = useState(0);

  const [committing, setCommitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);

  // Manual intervention state
  const [manualSystems, setManualSystems] = useState<Record<string, string>>({});
  const [manualTitles, setManualTitles] = useState<Record<string, string>>({});
  const [resolvingId, setResolvingId] = useState<string | null>(null);

  const consoleMap = useMemo(() => new Map(consoles.map((c) => [c.id, c])), [consoles]);

  // Categorize server jobs into Pre-validation vs Finalized/History
  const analyzingJobs = useMemo(
    () =>
      jobs.filter((j) =>
        ['uploading', 'queued', 'hashing', 'detecting', 'prescraping'].includes(j.status)
      ),
    [jobs]
  );
  const manualJobs = useMemo(() => jobs.filter((j) => j.status === 'needs_manual'), [jobs]);
  const readyJobs = useMemo(() => jobs.filter((j) => j.status === 'ready'), [jobs]);
  const committingJobs = useMemo(
    () => jobs.filter((j) => ['moving', 'scraping', 'checking_ra'].includes(j.status)),
    [jobs]
  );
  const finishedJobs = useMemo(
    () => jobs.filter((j) => j.status === 'completed' || j.status === 'failed'),
    [jobs]
  );

  // Poll while any server job is actively analyzing or committing
  const hasBusyJobs = analyzingJobs.length > 0 || committingJobs.length > 0;
  useEffect(() => {
    if (!hasBusyJobs) return;
    const t = setInterval(() => {
      onJobsChanged();
    }, 1400);
    return () => clearInterval(t);
  }, [hasBusyJobs, onJobsChanged]);

  // Group `ready` jobs by console for visual preview before validation
  const previewSummary = useMemo(() => {
    const pendingAll = [...readyJobs, ...manualJobs, ...analyzingJobs];
    let totalBytes = 0;
    let baseCount = 0;
    let extraCount = 0;

    for (const j of pendingAll) {
      totalBytes += j.file_size;
      if (j.content_kind === 'base') baseCount++;
      else extraCount++;
    }

    const groupsMap = new Map<string, { systemId: string; jobs: ImportJob[]; bytes: number }>();
    for (const j of readyJobs) {
      const sysId = j.detected_system || 'unknown';
      const entry = groupsMap.get(sysId) || { systemId: sysId, jobs: [], bytes: 0 };
      entry.jobs.push(j);
      entry.bytes += j.file_size;
      groupsMap.set(sysId, entry);
    }

    const kindRank: Record<string, number> = { base: 0, update: 1, dlc: 2 };
    const groups = Array.from(groupsMap.values())
      .map((g) => ({
        ...g,
        jobs: [...g.jobs].sort(
          (a, b) =>
            (kindRank[a.content_kind] ?? 2) - (kindRank[b.content_kind] ?? 2) ||
            a.original_filename.localeCompare(b.original_filename)
        ),
      }))
      .sort((a, b) => b.bytes - a.bytes);

    return {
      totalBytes,
      readyBytes: readyJobs.reduce((acc, j) => acc + j.file_size, 0),
      baseCount,
      extraCount,
      groups,
    };
  }, [readyJobs, manualJobs, analyzingJobs]);

  // Drop/select files -> stream to staging so server inspects 7z/ISO/Hasheous & pre-scrapes BEFORE user validates!
  const handleFilesDropped = async (fileList: FileList | null) => {
    if (!fileList || fileList.length === 0) return;
    const files = Array.from(fileList);
    const totalBatchBytes = files.reduce((acc, f) => acc + f.size, 0);
    let completedBatchBytes = 0;

    setError(null);
    setUploading(true);
    setUploadPct(0);
    setOverallPct(0);

    const errs: string[] = [];

    for (let i = 0; i < files.length; i++) {
      const file = files[i];
      setCurrentFileLabel(`Analyse ${i + 1} / ${files.length} : ${file.name}`);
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
        errs.push(`${file.name} : ${e instanceof Error ? e.message : 'Erreur envoi'}`);
        completedBatchBytes += file.size;
      }
    }

    if (errs.length > 0) {
      setError(`Erreurs d'envoi : ${errs.join(' • ')}`);
    }

    setUploading(false);
    setUploadPct(0);
    setOverallPct(0);
    setCurrentFileLabel('');
    if (fileInputRef.current) fileInputRef.current.value = '';
  };

  const handleResolveOrRetarget = async (
    jobId: string,
    systemId: string,
    customTitle?: string
  ) => {
    if (!systemId) return;
    setResolvingId(jobId);
    setError(null);
    try {
      await api.resolveImportJob(jobId, systemId, customTitle);
      onJobsChanged();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Impossible de mettre à jour la console');
    } finally {
      setResolvingId(null);
    }
  };

  const handleCommitAllReady = async () => {
    if (readyJobs.length === 0 || committing) return;
    setCommitting(true);
    setError(null);
    try {
      await api.commitImportJobs(readyJobs.map((j) => j.id));
      onJobsChanged();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Erreur lors de la validation de l'import");
    } finally {
      setCommitting(false);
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

  return (
    <div className="space-y-6">
      {/* Header */}
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl sm:text-3xl font-bold text-white">Centre d’importation</h1>
          <p className="text-sm text-slate-400 mt-1">
            Déposez vos fichiers : RomVault inspecte les archives (7zz), identifie la console, pré-scrape les jaquettes et vous laisse valider avant l’ajout final.
          </p>
        </div>

        {finishedJobs.length > 0 && (
          <button
            onClick={handleClearFinished}
            className="px-3.5 py-2 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-300 text-xs font-medium flex items-center gap-1.5 cursor-pointer w-fit"
          >
            <Trash2 className="w-3.5 h-3.5" />
            Nettoyer l’historique ({finishedJobs.length})
          </button>
        )}
      </div>

      {/* Top 2-Column Workspace: Dropzone (Left) + Server-Analyzed Preview & Validation (Right) */}
      <div className="grid grid-cols-1 xl:grid-cols-12 gap-6 items-start">
        {/* LEFT COLUMN: Dropzone + Transfer Progress */}
        <div className="xl:col-span-4 glass-card rounded-3xl p-5 space-y-4">
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-bold uppercase tracking-wider text-slate-400">
              1. Déposer des ROMs
            </span>
            <select
              value={preselectedSystem}
              onChange={(e) => setPreselectedSystem(e.target.value)}
              className="px-2.5 py-1.5 rounded-xl bg-slate-950/80 border border-white/10 text-xs text-slate-200 max-w-[190px]"
            >
              <option value="">✨ Détection auto</option>
              {consoles.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name}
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
              handleFilesDropped(e.dataTransfer.files);
            }}
            onClick={() => !uploading && fileInputRef.current?.click()}
            className={`relative rounded-2xl border-2 border-dashed p-7 text-center transition-all cursor-pointer ${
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
              onChange={(e) => handleFilesDropped(e.target.files)}
            />

            <div className="w-14 h-14 rounded-2xl bg-violet-500/15 border border-violet-500/30 flex items-center justify-center mx-auto mb-3">
              <UploadCloud className="w-7 h-7 text-violet-400" />
            </div>
            <h3 className="text-base font-bold text-white">
              Glissez-déposez vos fichiers ici
            </h3>
            <p className="text-xs text-slate-400 mt-1 leading-relaxed">
              Les fichiers sont d’abord analysés (7zz, empreinte, pré-scraping) dans la zone de prévisualisation avant d’être ajoutés à ES-DE.
            </p>
          </div>

          {uploading && (
            <div className="rounded-2xl bg-violet-500/10 border border-violet-500/35 p-4 space-y-2.5">
              <div className="flex items-center justify-between gap-2 text-xs text-violet-200 font-semibold">
                <span className="flex items-center gap-1.5 truncate">
                  <Loader2 className="w-4 h-4 animate-spin shrink-0 text-violet-400" />
                  <span className="truncate">{currentFileLabel}</span>
                </span>
                <span className="font-mono shrink-0">{uploadStats}</span>
              </div>
              <div className="h-2 rounded-full bg-slate-950 overflow-hidden border border-white/10">
                <div
                  className="h-full bg-gradient-to-r from-violet-500 to-cyan-400 transition-all duration-150"
                  style={{ width: `${uploadPct}%` }}
                />
              </div>
              <div className="flex justify-between text-[11px] text-slate-400">
                <span>Envoi en zone de transit (blocs 32 Mo)</span>
                <span className="font-mono text-cyan-300 font-bold">{overallPct}%</span>
              </div>
            </div>
          )}

          {/* Active server analysis indicator */}
          {analyzingJobs.length > 0 && (
            <div className="rounded-2xl bg-cyan-500/10 border border-cyan-500/30 p-3.5 space-y-2">
              <div className="text-xs font-bold text-cyan-200 flex items-center gap-2">
                <Loader2 className="w-4 h-4 animate-spin text-cyan-400" />
                Analyse & pré-scraping en cours ({analyzingJobs.length})
              </div>
              <div className="space-y-1.5">
                {analyzingJobs.map((j) => (
                  <div key={j.id} className="text-[11px] text-slate-300 flex items-center justify-between gap-2">
                    <span className="truncate">{j.original_filename}</span>
                    <span className="font-mono text-cyan-300 shrink-0">{j.progress}%</span>
                  </div>
                ))}
              </div>
            </div>
          )}

          {error && (
            <div className="px-4 py-3 rounded-xl bg-rose-500/10 border border-rose-500/30 text-rose-300 text-xs">
              {error}
            </div>
          )}
        </div>

        {/* RIGHT COLUMN: Server-Analyzed Preview, Manual Interventions & Final Validation */}
        <div className="xl:col-span-8 glass-card rounded-3xl p-5 space-y-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <span className="text-xs font-bold uppercase tracking-wider text-cyan-300">
                2. Prévisualisation, Pré-scraping & Validation
              </span>
              <p className="text-xs text-slate-400 mt-0.5">
                Vérifiez les jaquettes pré-scrapées, réglez les éventuelles interventions manuelles puis validez l’importation.
              </p>
            </div>
          </div>

          {readyJobs.length === 0 && manualJobs.length === 0 && analyzingJobs.length === 0 ? (
            <div className="rounded-2xl border border-dashed border-white/10 bg-slate-950/35 py-12 px-6 text-center">
              <Layers className="w-9 h-9 text-slate-600 mx-auto mb-2.5" />
              <p className="text-sm font-medium text-slate-300">
                Aucune ROM en attente de validation
              </p>
              <p className="text-xs text-slate-500 mt-1">
                Déposez vos fichiers à gauche : leurs archives seront inspectées et pré-scrapées ici avant l’import final.
              </p>
            </div>
          ) : (
            <>
              {/* Evaluation KPI Bar */}
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
                <PreviewStat
                  icon={<HardDrive className="w-4 h-4 text-emerald-400" />}
                  label="Volume du lot"
                  value={formatBytes(previewSummary.totalBytes)}
                />
                <PreviewStat
                  icon={<CheckCircle2 className="w-4 h-4 text-violet-400" />}
                  label="Prêts à valider"
                  value={String(readyJobs.length)}
                />
                <PreviewStat
                  icon={<AlertTriangle className="w-4 h-4 text-amber-400" />}
                  label="Interventions"
                  value={String(manualJobs.length)}
                  highlight={manualJobs.length > 0}
                />
                <PreviewStat
                  icon={<Cpu className="w-4 h-4 text-cyan-400" />}
                  label="Consoles"
                  value={String(previewSummary.groups.length)}
                />
              </div>

              {/* Manual Interventions Block (Always shown prominently on top!) */}
              {manualJobs.length > 0 && (
                <div className="rounded-2xl bg-amber-500/10 border border-amber-500/40 p-4 space-y-3">
                  <div className="flex items-center gap-2 text-amber-200 font-bold text-sm">
                    <AlertTriangle className="w-5 h-5 text-amber-400 shrink-0" />
                    Interventions manuelles requises ({manualJobs.length})
                  </div>
                  <p className="text-xs text-amber-200/80">
                    La console n’a pas pu être déterminée automatiquement pour ces fichiers. Sélectionnez la console cible pour lancer leur pré-scraping :
                  </p>

                  <div className="space-y-3">
                    {manualJobs.map((job) => (
                      <div
                        key={job.id}
                        className="p-3.5 rounded-xl bg-slate-950/80 border border-amber-500/25 space-y-2.5"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <div className="min-w-0">
                            <div className="text-sm font-bold text-white truncate">
                              {job.original_filename}
                            </div>
                            <div className="text-[11px] font-mono text-slate-400">
                              {formatBytes(job.file_size)}
                              {job.crc32 ? ` • CRC32: ${job.crc32}` : ''}
                            </div>
                          </div>
                          <button
                            onClick={() => handleDeleteJob(job.id)}
                            className="p-1.5 rounded-lg hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 cursor-pointer"
                            title="Annuler ce fichier"
                          >
                            <X className="w-4 h-4" />
                          </button>
                        </div>

                        {job.candidates.length > 0 && (
                          <div className="flex flex-wrap gap-1.5">
                            {job.candidates.slice(0, 5).map((cand) => (
                              <button
                                key={cand.system_id}
                                disabled={resolvingId === job.id}
                                onClick={() => handleResolveOrRetarget(job.id, cand.system_id)}
                                className="px-2.5 py-1 rounded-lg bg-amber-500/20 hover:bg-amber-500/35 border border-amber-400/40 text-amber-100 text-[11px] font-medium cursor-pointer"
                              >
                                {cand.system_name} ({cand.reason})
                              </button>
                            ))}
                          </div>
                        )}

                        <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                          <select
                            value={manualSystems[job.id] || job.candidates[0]?.system_id || ''}
                            onChange={(e) =>
                              setManualSystems((prev) => ({ ...prev, [job.id]: e.target.value }))
                            }
                            className="px-3 py-2 rounded-xl bg-slate-900 border border-white/15 text-xs text-white"
                          >
                            <option value="">-- Choisir la console ES-DE --</option>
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
                            className="px-3 py-2 rounded-xl bg-slate-900 border border-white/15 text-xs text-white placeholder-slate-500"
                          />

                          <button
                            disabled={
                              resolvingId === job.id ||
                              !(manualSystems[job.id] || job.candidates[0]?.system_id)
                            }
                            onClick={() =>
                              handleResolveOrRetarget(
                                job.id,
                                manualSystems[job.id] || job.candidates[0]?.system_id || '',
                                manualTitles[job.id]
                              )
                            }
                            className="px-3 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 disabled:opacity-40 text-slate-950 font-bold text-xs flex items-center justify-center gap-1.5 cursor-pointer"
                          >
                            {resolvingId === job.id ? (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            ) : (
                              <Sparkles className="w-3.5 h-3.5" />
                            )}
                            Pré-scraper
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              )}

              {/* Ready Jobs Grouped by Console with Pre-scraped Box Art */}
              {previewSummary.groups.length > 0 && (
                <div className="space-y-3 max-h-[440px] overflow-y-auto pr-1">
                  {previewSummary.groups.map((grp) => {
                    const cInfo = consoleMap.get(grp.systemId);
                    const accent = cInfo?.accent_color || '#7c3aed';
                    return (
                      <div
                        key={grp.systemId}
                        className="rounded-2xl bg-slate-950/75 border border-white/10 overflow-hidden"
                      >
                        <div
                          className="px-4 py-2.5 flex items-center justify-between gap-3 border-b border-white/8"
                          style={{
                            background: `linear-gradient(90deg, ${accent}25, transparent 70%)`,
                          }}
                        >
                          <div className="flex items-center gap-3 min-w-0">
                            {cInfo && (
                              <div className="w-11 h-8 rounded-lg bg-slate-950/80 border border-white/10 p-1 flex items-center justify-center shrink-0">
                                <ConsoleArtwork
                                  systemId={cInfo.id}
                                  accentColor={cInfo.accent_color}
                                  className="w-full h-full"
                                />
                              </div>
                            )}
                            <div className="min-w-0">
                              <div className="text-sm font-bold text-white truncate">
                                {cInfo ? cInfo.name : grp.systemId}
                              </div>
                              <div className="text-[11px] font-mono text-slate-400">
                                {grp.jobs.length} fichier{grp.jobs.length > 1 ? 's' : ''} •{' '}
                                {formatBytes(grp.bytes)}
                              </div>
                            </div>
                          </div>
                        </div>

                        <div className="divide-y divide-white/6">
                          {grp.jobs.map((job) => (
                            <div
                              key={job.id}
                              className="p-3 flex items-center justify-between gap-3 hover:bg-white/[0.02] transition"
                            >
                              <div className="flex items-center gap-3 min-w-0 flex-1">
                                {/* Pre-scraped Box Art Thumbnail */}
                                <div className="w-11 h-14 rounded-lg bg-slate-900 border border-white/10 overflow-hidden flex items-center justify-center shrink-0">
                                  {job.preview_box_art ? (
                                    <img
                                      src={job.preview_box_art}
                                      alt={job.detected_title || job.original_filename}
                                      className="w-full h-full object-cover"
                                    />
                                  ) : (
                                    <Gamepad2
                                      className="w-5 h-5 opacity-45"
                                      style={{ color: accent }}
                                    />
                                  )}
                                </div>

                                <div className="min-w-0 flex-1">
                                  <div className="flex flex-wrap items-center gap-1.5">
                                    {job.content_kind === 'update' ? (
                                      <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-cyan-500/20 text-cyan-300 text-[10px] font-bold uppercase">
                                        <ArrowUpCircle className="w-3 h-3" />
                                        Update {job.version || ''}
                                      </span>
                                    ) : job.content_kind === 'dlc' ? (
                                      <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-fuchsia-500/20 text-fuchsia-300 text-[10px] font-bold uppercase">
                                        <Package className="w-3 h-3" />
                                        DLC
                                      </span>
                                    ) : (
                                      <span className="px-1.5 py-0.5 rounded bg-violet-500/20 text-violet-200 text-[10px] font-bold uppercase">
                                        Jeu
                                      </span>
                                    )}
                                    <span className="text-sm font-bold text-white truncate">
                                      {job.detected_title || job.original_filename}
                                    </span>
                                  </div>

                                  <div className="text-[11px] font-mono text-slate-400 truncate mt-0.5">
                                    {job.original_filename} • {formatBytes(job.file_size)}
                                  </div>
                                  {job.detection_method && (
                                    <div className="text-[10px] text-emerald-400/90 mt-0.5">
                                      ✓ {job.detection_method}
                                    </div>
                                  )}
                                </div>
                              </div>

                              <div className="flex items-center gap-2 shrink-0">
                                <select
                                  disabled={resolvingId === job.id || committing}
                                  value={job.detected_system || ''}
                                  onChange={(e) =>
                                    handleResolveOrRetarget(
                                      job.id,
                                      e.target.value,
                                      job.detected_title || undefined
                                    )
                                  }
                                  className="px-2 py-1.5 rounded-lg bg-slate-900 border border-white/10 text-[11px] text-slate-200 max-w-[135px]"
                                  title="Changer la console cible"
                                >
                                  {consoles.map((c) => (
                                    <option key={c.id} value={c.id}>
                                      {c.short_name} (/{c.id})
                                    </option>
                                  ))}
                                </select>

                                <button
                                  type="button"
                                  disabled={committing}
                                  onClick={() => handleDeleteJob(job.id)}
                                  className="p-1.5 rounded-lg hover:bg-rose-500/20 text-slate-500 hover:text-rose-300 cursor-pointer"
                                  title="Retirer avant import"
                                >
                                  <X className="w-4 h-4" />
                                </button>
                              </div>
                            </div>
                          ))}
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}

              {/* Final Validation Action Bar */}
              <div className="pt-3 border-t border-white/10 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
                <div className="text-xs text-slate-400">
                  {manualJobs.length > 0 ? (
                    <span className="text-amber-300">
                      {manualJobs.length} fichier(s) attendent votre choix de console (les {readyJobs.length} fichiers prêts peuvent déjà être validés).
                    </span>
                  ) : (
                    <span>
                      Tout est prêt ! Les jeux de base seront importés avant leurs Updates et DLC.
                    </span>
                  )}
                </div>

                <button
                  type="button"
                  disabled={readyJobs.length === 0 || committing}
                  onClick={handleCommitAllReady}
                  className="px-6 py-3 rounded-xl bg-gradient-to-r from-emerald-600 via-teal-600 to-cyan-600 hover:from-emerald-500 hover:via-teal-500 hover:to-cyan-500 disabled:opacity-40 text-white font-bold text-sm shadow-lg shadow-emerald-600/25 flex items-center justify-center gap-2 transition cursor-pointer shrink-0"
                >
                  {committing ? (
                    <Loader2 className="w-4 h-4 animate-spin" />
                  ) : (
                    <Play className="w-4 h-4 fill-current" />
                  )}
                  Valider & Importer ({readyJobs.length} prêt{readyJobs.length > 1 ? 's' : ''} •{' '}
                  {formatBytes(previewSummary.readyBytes)})
                </button>
              </div>
            </>
          )}
        </div>
      </div>

      {/* Bottom Section: Active Commits & Completed History */}
      {(committingJobs.length > 0 || finishedJobs.length > 0) && (
        <div className="space-y-3 pt-2">
          <h2 className="text-base font-bold text-white flex items-center gap-2">
            <Sparkles className="w-4 h-4 text-emerald-400" />
            Importations validées & Historique
          </h2>

          <div className="space-y-2.5">
            {[...committingJobs, ...finishedJobs].map((job) => {
              const sysInfo = job.detected_system ? consoleMap.get(job.detected_system) : null;
              const isCompleted = job.status === 'completed';
              const isFailed = job.status === 'failed';
              return (
                <div
                  key={job.id}
                  className={`glass-card rounded-2xl p-4 flex flex-wrap items-center justify-between gap-3 border ${
                    isFailed
                      ? 'border-rose-500/35'
                      : isCompleted
                      ? 'border-emerald-500/25'
                      : 'border-violet-500/30'
                  }`}
                >
                  <div className="flex items-center gap-3 min-w-0 flex-1">
                    {isCompleted ? (
                      <CheckCircle2 className="w-5 h-5 text-emerald-400 shrink-0" />
                    ) : isFailed ? (
                      <XCircle className="w-5 h-5 text-rose-400 shrink-0" />
                    ) : (
                      <Loader2 className="w-5 h-5 text-violet-400 animate-spin shrink-0" />
                    )}
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-bold text-sm text-white truncate">
                          {job.detected_title || job.original_filename}
                        </span>
                        {sysInfo && (
                          <span
                            className="px-2 py-0.5 rounded text-[10px] font-bold uppercase text-white"
                            style={{ backgroundColor: sysInfo.accent_color }}
                          >
                            {sysInfo.short_name}
                          </span>
                        )}
                        <span className="text-[11px] font-mono text-slate-400">
                          {formatBytes(job.file_size)}
                        </span>
                      </div>
                      <div className={`text-xs mt-0.5 ${isFailed ? 'text-rose-300' : 'text-slate-400'}`}>
                        {job.error || job.stage_detail}
                      </div>
                    </div>
                  </div>

                  <div className="flex items-center gap-2 shrink-0">
                    {isCompleted && job.game_id && (
                      <button
                        onClick={() => onOpenGame(job.game_id!)}
                        className="px-3 py-1.5 rounded-xl bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/30 text-emerald-300 text-xs font-semibold flex items-center gap-1.5 cursor-pointer"
                      >
                        <Eye className="w-3.5 h-3.5" />
                        Voir le jeu
                      </button>
                    )}
                    <button
                      onClick={() => handleDeleteJob(job.id)}
                      className="p-1.5 rounded-lg bg-white/5 hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 cursor-pointer"
                    >
                      <Trash2 className="w-4 h-4" />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
};

const PreviewStat: React.FC<{
  icon: React.ReactNode;
  label: string;
  value: string;
  highlight?: boolean;
}> = ({ icon, label, value, highlight }) => (
  <div
    className={`p-3 rounded-xl border ${
      highlight
        ? 'bg-amber-500/15 border-amber-500/40'
        : 'bg-slate-950/65 border-white/8'
    }`}
  >
    <div className="flex items-center gap-1.5 text-[11px] text-slate-400">
      {icon}
      <span>{label}</span>
    </div>
    <div
      className={`text-lg font-bold font-display mt-1 ${
        highlight ? 'text-amber-300' : 'text-white'
      }`}
    >
      {value}
    </div>
  </div>
);
