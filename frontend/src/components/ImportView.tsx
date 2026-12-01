import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowUpCircle,
  Check,
  CheckCircle2,
  Clock,
  Cpu,
  FileArchive,
  Gamepad2,
  HardDrive,
  Layers,
  Loader2,
  Lock,
  Package,
  Play,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Trash2,
  Unlock,
  UploadCloud,
  Wifi,
  X,
  XCircle,
} from 'lucide-react';
import { api, formatBytes } from '../api';
import type { ConsoleSummary, ImportJob, StagingStatus } from '../types';
import { ConsoleArtwork } from './ConsoleArtwork';
import { ImportHistoryTable } from './ImportHistoryTable';
import {
  UploadSpeedChart,
  formatSpeed,
  type SpeedSample,
  type UploadTelemetrySnapshot,
} from './UploadSpeedChart';

interface Props {
  consoles: ConsoleSummary[];
  jobs: ImportJob[];
  onJobsChanged: () => void | Promise<void>;
  onOpenGame: (gameId: number) => void;
}

interface LocalUploadItem {
  id: string;
  name: string;
  size: number;
  status: 'pending' | 'uploading' | 'sent' | 'error' | 'cancelled';
  loaded: number;
  pct: number;
  error?: string;
}

type UploadErrorCategory =
  | 'empty'
  | 'duplicate'
  | 'corrupted'
  | 'interrupted'
  | 'disk_space'
  | 'network'
  | 'cancelled'
  | 'other';

interface UploadErrorEntry {
  id: string;
  filename?: string;
  category: UploadErrorCategory;
  message: string;
}

interface RetryStatus {
  filename: string;
  attempt: number;
  maxAttempts: number;
  reason: string;
}

const UPLOAD_ERROR_CATEGORY_META: Record<
  UploadErrorCategory,
  { label: string; badgeClass: string }
> = {
  empty: {
    label: 'Fichier vide',
    badgeClass: 'bg-amber-500/20 border-amber-400/40 text-amber-200',
  },
  duplicate: {
    label: 'Doublon',
    badgeClass: 'bg-indigo-500/20 border-indigo-400/45 text-indigo-200',
  },
  corrupted: {
    label: 'Archive corrompue',
    badgeClass: 'bg-rose-500/20 border-rose-400/45 text-rose-200',
  },
  interrupted: {
    label: 'Transfert interrompu',
    badgeClass: 'bg-amber-500/20 border-amber-400/45 text-amber-200',
  },
  disk_space: {
    label: 'Espace disque',
    badgeClass: 'bg-orange-500/20 border-orange-400/45 text-orange-200',
  },
  network: {
    label: 'Erreur réseau',
    badgeClass: 'bg-sky-500/20 border-sky-400/40 text-sky-200',
  },
  cancelled: {
    label: 'Annulé',
    badgeClass: 'bg-slate-500/25 border-slate-400/40 text-slate-200',
  },
  other: {
    label: 'Erreur',
    badgeClass: 'bg-rose-500/20 border-rose-400/40 text-rose-200',
  },
};

function isAbortError(err: unknown): boolean {
  return (
    (err instanceof DOMException && err.name === 'AbortError') ||
    (err instanceof Error && err.name === 'AbortError')
  );
}

function classifyUploadError(message: string, aborted = false): UploadErrorCategory {
  if (aborted) return 'cancelled';
  const lower = message.toLowerCase();
  if (lower.includes('0 octet') || lower.includes('fichier vide') || lower.includes('archive vide')) {
    return 'empty';
  }
  if (lower.includes('doublon')) {
    return 'duplicate';
  }
  if (
    lower.includes('espace disque') ||
    lower.includes('507') ||
    lower.includes('enospc') ||
    lower.includes('no space')
  ) {
    return 'disk_space';
  }
  if (
    lower.includes('corrompu') ||
    lower.includes('tronqu') ||
    lower.includes('pfs0') ||
    lower.includes('mot de passe') ||
    lower.includes('en-tête') ||
    lower.includes('archive')
  ) {
    return 'corrupted';
  }
  if (lower.includes('annul')) {
    return 'cancelled';
  }
  if (
    lower.includes('interrompu') ||
    lower.includes('incomplet') ||
    lower.includes('délai') ||
    lower.includes('timeout') ||
    lower.includes('redémarrage')
  ) {
    return 'interrupted';
  }
  if (
    lower.includes('réseau') ||
    lower.includes('network') ||
    lower.includes('connexion') ||
    lower.includes('fetch')
  ) {
    return 'network';
  }
  return 'other';
}

const ANALYZING_STATUSES = new Set([
  'uploading',
  'queued',
  'hashing',
  'detecting',
  'prescraping',
]);

const COMMITTING_STATUSES = new Set(['moving', 'scraping', 'checking_ra']);

const ANALYSIS_STEPS = [
  { key: 'queued', label: 'En attente' },
  { key: 'hashing', label: 'Hachage' },
  { key: 'detecting', label: 'Détection' },
  { key: 'prescraping', label: 'Pré-scraping' },
] as const;

function getAnalysisStepIndex(status: string): number {
  switch (status) {
    case 'uploading':
    case 'queued':
      return 0;
    case 'hashing':
      return 1;
    case 'detecting':
      return 2;
    case 'prescraping':
      return 3;
    default:
      return 0;
  }
}

function getAnalysisStatusLabel(status: string): string {
  switch (status) {
    case 'uploading':
      return 'Réception';
    case 'queued':
      return 'En file';
    case 'hashing':
      return 'Hachage';
    case 'detecting':
      return 'Détection';
    case 'prescraping':
      return 'Pré-scraping';
    default:
      return status;
  }
}

const EMPTY_TELEMETRY: UploadTelemetrySnapshot = {
  samples: [],
  currentBps: 0,
  averageBps: 0,
  peakBps: 0,
  elapsedSec: 0,
  etaSec: null,
  transferredBytes: 0,
  totalBytes: 0,
  completedSession: false,
};

const MAX_CHART_SAMPLES = 90;

export const ImportView: React.FC<Props> = ({
  consoles,
  jobs,
  onJobsChanged,
  onOpenGame,
}) => {
  const [dragging, setDragging] = useState(false);
  const [preselectedSystem, setPreselectedSystem] = useState<string>('');

  // Upload batch state (Panel 1)
  const [uploading, setUploading] = useState(false);
  const [cancellingUpload, setCancellingUpload] = useState(false);
  const [retryInfo, setRetryInfo] = useState<RetryStatus | null>(null);
  const [localQueue, setLocalQueue] = useState<LocalUploadItem[]>([]);
  const [activeFileIndex, setActiveFileIndex] = useState<number>(-1);
  const [currentFileLoaded, setCurrentFileLoaded] = useState(0);
  const [currentFileTotal, setCurrentFileTotal] = useState(0);
  const [currentFilePct, setCurrentFilePct] = useState(0);
  const [batchLoadedBytes, setBatchLoadedBytes] = useState(0);
  const [batchTotalBytes, setBatchTotalBytes] = useState(0);
  const [overallPct, setOverallPct] = useState(0);
  const [telemetry, setTelemetry] = useState<UploadTelemetrySnapshot>(EMPTY_TELEMETRY);

  // Server action & error state
  const [committing, setCommitting] = useState(false);
  const [uploadErrors, setUploadErrors] = useState<UploadErrorEntry[]>([]);
  const [deletingJobId, setDeletingJobId] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const uploadAbortRef = useRef<AbortController | null>(null);

  // Staging status & cleanup state
  const [stagingStatus, setStagingStatus] = useState<StagingStatus | null>(null);
  const [loadingStaging, setLoadingStaging] = useState(false);
  const [cleaningStaging, setCleaningStaging] = useState(false);
  const [stagingNotice, setStagingNotice] = useState<string | null>(null);

  // Manual intervention state
  const [manualSystems, setManualSystems] = useState<Record<string, string>>({});
  const [manualTitles, setManualTitles] = useState<Record<string, string>>({});
  const [resolvingId, setResolvingId] = useState<string | null>(null);

  // Real-time speed sampling refs (immune to high-frequency XHR spikes)
  const samplerRef = useRef<{
    batchStartMs: number;
    lastSampleMs: number;
    lastSampleBytes: number;
    currentLoadedBytes: number;
    totalBatchBytes: number;
    smoothedBps: number;
    peakBps: number;
    samples: SpeedSample[];
  }>({
    batchStartMs: 0,
    lastSampleMs: 0,
    lastSampleBytes: 0,
    currentLoadedBytes: 0,
    totalBatchBytes: 0,
    smoothedBps: 0,
    peakBps: 0,
    samples: [],
  });
  const sampleTimerRef = useRef<number | null>(null);

  // Clean up timer & abort active upload on unmount
  useEffect(() => {
    return () => {
      if (sampleTimerRef.current !== null) {
        window.clearInterval(sampleTimerRef.current);
        sampleTimerRef.current = null;
      }
      if (uploadAbortRef.current) {
        uploadAbortRef.current.abort();
        uploadAbortRef.current = null;
      }
    };
  }, []);

  // Warn user before closing/reloading tab during an active upload
  useEffect(() => {
    if (!uploading) return;
    const handleBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = '';
    };
    window.addEventListener('beforeunload', handleBeforeUnload);
    return () => window.removeEventListener('beforeunload', handleBeforeUnload);
  }, [uploading]);

  const fetchStagingStatus = useCallback(async () => {
    setLoadingStaging(true);
    try {
      const status = await api.getStagingStatus();
      setStagingStatus(status);
    } catch {
      // ignore transient errors
    } finally {
      setLoadingStaging(false);
    }
  }, []);

  const jobsSignature = useMemo(
    () => jobs.map((j) => `${j.id}:${j.status}`).join('|'),
    [jobs]
  );

  useEffect(() => {
    fetchStagingStatus();
  }, [fetchStagingStatus, jobsSignature]);

  const hasStagingResiduals = useMemo(() => {
    if (!stagingStatus) return false;
    return (
      stagingStatus.stale_uploads_count > 0 ||
      stagingStatus.orphan_dirs_count > 0 ||
      stagingStatus.failed_with_staging_count > 0
    );
  }, [stagingStatus]);

  const appendUploadError = useCallback(
    (message: string, filename?: string, explicitCategory?: UploadErrorCategory) => {
      const category = explicitCategory ?? classifyUploadError(message);
      setUploadErrors((prev) => [
        ...prev,
        {
          id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
          filename,
          category,
          message,
        },
      ]);
    },
    []
  );

  const consoleMap = useMemo(() => new Map(consoles.map((c) => [c.id, c])), [consoles]);

  // Categorize server jobs into Analysis / Manual / Ready / Committing / Finished
  const analyzingJobs = useMemo(
    () => jobs.filter((j) => ANALYZING_STATUSES.has(j.status)),
    [jobs]
  );
  const manualJobs = useMemo(() => jobs.filter((j) => j.status === 'needs_manual'), [jobs]);
  const readyJobs = useMemo(() => jobs.filter((j) => j.status === 'ready'), [jobs]);
  const committingJobs = useMemo(
    () => jobs.filter((j) => COMMITTING_STATUSES.has(j.status)),
    [jobs]
  );
  const finishedJobs = useMemo(
    () => jobs.filter((j) => j.status === 'completed' || j.status === 'failed'),
    [jobs]
  );

  // Strict validation lock: forbid commit while ANY upload OR server analysis/pre-scraping is running
  const isValidationLocked = uploading || analyzingJobs.length > 0;
  const canCommit = !isValidationLocked && readyJobs.length > 0 && !committing;

  const remainingLocalUploads = useMemo(
    () => localQueue.filter((item) => item.status === 'pending' || item.status === 'uploading').length,
    [localQueue]
  );

  const lockReason = useMemo(() => {
    if (!isValidationLocked) return null;
    const parts: string[] = [];
    if (uploading) {
      const count = Math.max(remainingLocalUploads, 1);
      parts.push(`${count} fichier${count > 1 ? 's' : ''} en cours d’envoi`);
    }
    if (analyzingJobs.length > 0) {
      parts.push(
        `${analyzingJobs.length} fichier${analyzingJobs.length > 1 ? 's' : ''} en analyse / pré-scraping serveur`
      );
    }
    return `Validation verrouillée : ${parts.join(' et ')}. Attendez la fin complète avant d’importer.`;
  }, [isValidationLocked, uploading, remainingLocalUploads, analyzingJobs.length]);

  // Poll while uploading or any server job is actively analyzing or committing
  const hasBusyJobs = uploading || analyzingJobs.length > 0 || committingJobs.length > 0;
  useEffect(() => {
    if (!hasBusyJobs) return;
    const t = window.setInterval(() => {
      onJobsChanged();
    }, 1400);
    return () => window.clearInterval(t);
  }, [hasBusyJobs, onJobsChanged]);

  // Aggregate server analysis progress
  const analysisAvgPct = useMemo(() => {
    if (analyzingJobs.length === 0) return 0;
    const total = analyzingJobs.reduce(
      (acc, j) => acc + Math.max(0, Math.min(100, j.progress || 0)),
      0
    );
    return Math.round(total / analyzingJobs.length);
  }, [analyzingJobs]);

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

  // Capture a clean speed sample every ~300ms
  const recordSpeedSample = useCallback((isFinal = false) => {
    const s = samplerRef.current;
    const now = performance.now();
    const dtSec = (now - s.lastSampleMs) / 1000;
    const elapsedSec = Math.max(0, (now - s.batchStartMs) / 1000);

    if (!isFinal && dtSec < 0.15) return;

    const deltaBytes = Math.max(0, s.currentLoadedBytes - s.lastSampleBytes);
    const instantBps = dtSec > 0.05 ? deltaBytes / dtSec : 0;

    // Smooth with EMA to avoid artificial sawtooth spikes between 32MB chunks
    const nextSmoothed =
      s.smoothedBps <= 0
        ? instantBps
        : isFinal && deltaBytes === 0
        ? s.smoothedBps
        : s.smoothedBps * 0.55 + instantBps * 0.45;

    s.smoothedBps = nextSmoothed;
    s.peakBps = Math.max(s.peakBps, nextSmoothed);
    s.lastSampleMs = now;
    s.lastSampleBytes = s.currentLoadedBytes;

    const avgBps = elapsedSec > 0.15 ? s.currentLoadedBytes / elapsedSec : nextSmoothed;
    const remainingBytes = Math.max(0, s.totalBatchBytes - s.currentLoadedBytes);
    const effectiveRate = nextSmoothed > 1024 ? nextSmoothed : avgBps;
    const etaSec = isFinal
      ? 0
      : effectiveRate > 1024
      ? remainingBytes / effectiveRate
      : null;

    const nextSamples = [...s.samples, { t: elapsedSec, bps: nextSmoothed }];
    // Keep chart smooth & bounded even on very long multi-GB transfers
    if (nextSamples.length > MAX_CHART_SAMPLES) {
      const compacted: SpeedSample[] = [];
      for (let idx = 0; idx < nextSamples.length; idx += 2) {
        const a = nextSamples[idx];
        const b = nextSamples[idx + 1];
        if (b) {
          compacted.push({ t: (a.t + b.t) / 2, bps: (a.bps + b.bps) / 2 });
        } else {
          compacted.push(a);
        }
      }
      s.samples = compacted;
    } else {
      s.samples = nextSamples;
    }

    setTelemetry({
      samples: s.samples,
      currentBps: isFinal ? 0 : nextSmoothed,
      averageBps: avgBps,
      peakBps: s.peakBps,
      elapsedSec,
      etaSec,
      transferredBytes: s.currentLoadedBytes,
      totalBytes: s.totalBatchBytes,
      completedSession: isFinal,
    });
  }, []);

  const handleCancelUpload = () => {
    if (!uploading || !uploadAbortRef.current) return;
    setCancellingUpload(true);
    uploadAbortRef.current.abort();
  };

  // Drop/select files -> validate client-side, deduplicate, and stream to staging
  const handleFilesDropped = async (fileList: FileList | null) => {
    if (!fileList || fileList.length === 0 || uploading) return;
    const rawFiles = Array.from(fileList);

    // Pre-upload client validation: deduplicate identical files & reject 0-byte files immediately
    const seenKeys = new Set<string>();
    const files: File[] = [];
    const batchErrors: UploadErrorEntry[] = [];

    for (const f of rawFiles) {
      const dedupKey = `${f.name}::${f.size}::${f.lastModified}`;
      if (seenKeys.has(dedupKey)) {
        continue;
      }
      seenKeys.add(dedupKey);

      if (f.size <= 0) {
        batchErrors.push({
          id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
          filename: f.name,
          category: 'empty',
          message: 'Fichier vide (0 octet) — ignoré sans rien envoyer au serveur.',
        });
        continue;
      }
      files.push(f);
    }

    if (files.length === 0) {
      setUploadErrors(batchErrors);
      if (fileInputRef.current) fileInputRef.current.value = '';
      return;
    }

    const totalBatchBytes = files.reduce((acc, f) => acc + f.size, 0);
    let completedBatchBytes = 0;

    const initialQueue: LocalUploadItem[] = files.map((f, idx) => ({
      id: `${Date.now()}-${idx}-${f.name}`,
      name: f.name,
      size: f.size,
      status: 'pending',
      loaded: 0,
      pct: 0,
    }));

    const abortController = new AbortController();
    uploadAbortRef.current = abortController;

    setUploadErrors(batchErrors);
    setStagingNotice(null);
    setCancellingUpload(false);
    setRetryInfo(null);
    setUploading(true);
    setLocalQueue(initialQueue);
    setActiveFileIndex(0);
    setCurrentFileLoaded(0);
    setCurrentFileTotal(files[0]?.size ?? 0);
    setCurrentFilePct(0);
    setBatchLoadedBytes(0);
    setBatchTotalBytes(totalBatchBytes);
    setOverallPct(0);

    const now = performance.now();
    samplerRef.current = {
      batchStartMs: now,
      lastSampleMs: now,
      lastSampleBytes: 0,
      currentLoadedBytes: 0,
      totalBatchBytes,
      smoothedBps: 0,
      peakBps: 0,
      samples: [{ t: 0, bps: 0 }],
    };

    setTelemetry({
      samples: [{ t: 0, bps: 0 }],
      currentBps: 0,
      averageBps: 0,
      peakBps: 0,
      elapsedSec: 0,
      etaSec: null,
      transferredBytes: 0,
      totalBytes: totalBatchBytes,
      completedSession: false,
    });

    if (sampleTimerRef.current !== null) {
      window.clearInterval(sampleTimerRef.current);
    }
    sampleTimerRef.current = window.setInterval(() => {
      recordSpeedSample(false);
    }, 320);

    let lastUiProgressMs = 0;

    for (let i = 0; i < files.length; i++) {
      if (abortController.signal.aborted) {
        setLocalQueue((prev) =>
          prev.map((item, idx) =>
            idx >= i && item.status === 'pending' ? { ...item, status: 'cancelled' } : item
          )
        );
        break;
      }

      const file = files[i];
      setActiveFileIndex(i);
      setCurrentFileLoaded(0);
      setCurrentFileTotal(file.size);
      setCurrentFilePct(0);
      setRetryInfo(null);
      setLocalQueue((prev) =>
        prev.map((item, idx) =>
          idx === i ? { ...item, status: 'uploading', loaded: 0, pct: 0 } : item
        )
      );

      try {
        await api.uploadFileChunked(
          file,
          preselectedSystem || null,
          (loaded, total) => {
            setRetryInfo((prev) => (prev ? null : prev));
            const safeTotal = Math.max(total, 1);
            const clampedLoaded = Math.min(loaded, safeTotal);
            const pct = Math.round((clampedLoaded / safeTotal) * 100);
            const batchLoaded = completedBatchBytes + clampedLoaded;
            samplerRef.current.currentLoadedBytes = batchLoaded;

            const tickNow = performance.now();
            if (tickNow - lastUiProgressMs >= 90 || clampedLoaded >= total) {
              lastUiProgressMs = tickNow;
              setCurrentFileLoaded(clampedLoaded);
              setCurrentFileTotal(total);
              setCurrentFilePct(pct);
              setBatchLoadedBytes(batchLoaded);
              setOverallPct(Math.round((batchLoaded / Math.max(totalBatchBytes, 1)) * 100));
              setLocalQueue((prev) =>
                prev.map((item, idx) =>
                  idx === i ? { ...item, loaded: clampedLoaded, pct } : item
                )
              );
            }
          },
          {
            signal: abortController.signal,
            onRetry: (attempt, maxAttempts, reason) => {
              setRetryInfo({
                filename: file.name,
                attempt,
                maxAttempts,
                reason,
              });
            },
          }
        );

        setRetryInfo(null);
        completedBatchBytes += file.size;
        samplerRef.current.currentLoadedBytes = completedBatchBytes;
        setBatchLoadedBytes(completedBatchBytes);
        setOverallPct(Math.round((completedBatchBytes / Math.max(totalBatchBytes, 1)) * 100));
        setLocalQueue((prev) =>
          prev.map((item, idx) =>
            idx === i ? { ...item, status: 'sent', loaded: file.size, pct: 100 } : item
          )
        );
        // Trigger immediate refresh so Panel 2 picks up the newly staged job right away
        onJobsChanged();
      } catch (e) {
        setRetryInfo(null);
        const aborted = isAbortError(e) || abortController.signal.aborted;
        if (aborted) {
          const msg = 'Envoi annulé — fichier partiel purgé de la zone tampon.';
          batchErrors.push({
            id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
            filename: file.name,
            category: 'cancelled',
            message: msg,
          });
          setUploadErrors([...batchErrors]);
          setLocalQueue((prev) =>
            prev.map((item, idx) =>
              idx === i
                ? { ...item, status: 'cancelled', error: msg }
                : idx > i && item.status === 'pending'
                ? { ...item, status: 'cancelled' }
                : item
            )
          );
          break;
        }

        const msg = e instanceof Error ? e.message : 'Erreur lors de l’envoi';
        batchErrors.push({
          id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
          filename: file.name,
          category: classifyUploadError(msg, false),
          message: msg,
        });
        setUploadErrors([...batchErrors]);
        completedBatchBytes += file.size;
        samplerRef.current.currentLoadedBytes = completedBatchBytes;
        setLocalQueue((prev) =>
          prev.map((item, idx) =>
            idx === i ? { ...item, status: 'error', error: msg } : item
          )
        );
      }
    }

    if (sampleTimerRef.current !== null) {
      window.clearInterval(sampleTimerRef.current);
      sampleTimerRef.current = null;
    }
    recordSpeedSample(true);

    uploadAbortRef.current = null;
    setCancellingUpload(false);
    setRetryInfo(null);

    // Ensure job list is refreshed BEFORE unlocking uploading state (no race condition!)
    await Promise.resolve(onJobsChanged());
    fetchStagingStatus();

    setUploading(false);
    setActiveFileIndex(-1);
    if (fileInputRef.current) fileInputRef.current.value = '';
  };

  const handleResolveOrRetarget = async (
    jobId: string,
    systemId: string,
    customTitle?: string
  ) => {
    if (!systemId) return;
    setResolvingId(jobId);
    try {
      await api.resolveImportJob(jobId, systemId, customTitle);
      onJobsChanged();
    } catch (e) {
      appendUploadError(
        e instanceof Error ? e.message : 'Impossible de mettre à jour la console'
      );
    } finally {
      setResolvingId(null);
    }
  };

  const handleCommitAllReady = async () => {
    if (!canCommit) return;
    setCommitting(true);
    try {
      await api.commitImportJobs(readyJobs.map((j) => j.id));
      await Promise.resolve(onJobsChanged());
      fetchStagingStatus();
    } catch (e) {
      appendUploadError(
        e instanceof Error ? e.message : "Erreur lors de la validation de l'import"
      );
    } finally {
      setCommitting(false);
    }
  };

  const handleDeleteJob = async (id: string) => {
    setDeletingJobId(id);
    try {
      await api.deleteImportJob(id);
      await Promise.resolve(onJobsChanged());
      fetchStagingStatus();
    } catch (e) {
      appendUploadError(
        e instanceof Error ? e.message : 'Impossible de supprimer cette tâche'
      );
    } finally {
      setDeletingJobId(null);
    }
  };

  const handleClearFinished = async () => {
    try {
      await api.clearFinishedJobs();
      await Promise.resolve(onJobsChanged());
      fetchStagingStatus();
    } catch (e) {
      appendUploadError(
        e instanceof Error ? e.message : 'Impossible de nettoyer l’historique'
      );
    }
  };

  const handleCleanupStaging = async () => {
    if (cleaningStaging) return;
    setCleaningStaging(true);
    setStagingNotice(null);
    try {
      const report = await api.cleanupStaging();
      setStagingStatus(report.status);
      if (
        report.freed_bytes > 0 ||
        report.cleaned_jobs > 0 ||
        report.removed_orphan_dirs > 0
      ) {
        const details: string[] = [];
        if (report.cleaned_jobs > 0) {
          details.push(
            `${report.cleaned_jobs} tâche${report.cleaned_jobs > 1 ? 's' : ''}`
          );
        }
        if (report.removed_orphan_dirs > 0) {
          details.push(
            `${report.removed_orphan_dirs} orphelin${report.removed_orphan_dirs > 1 ? 's' : ''}`
          );
        }
        setStagingNotice(
          `${formatBytes(report.freed_bytes)} libérés${
            details.length > 0 ? ` (${details.join(', ')})` : ''
          }`
        );
      } else {
        setStagingNotice('Zone tampon déjà propre (0 o à libérer)');
      }
      await Promise.resolve(onJobsChanged());
    } catch (e) {
      appendUploadError(
        e instanceof Error ? e.message : 'Échec du nettoyage de la zone tampon'
      );
    } finally {
      setCleaningStaging(false);
    }
  };

  // Phase stepper states
  const hasAnyPipelineActivity =
    uploading ||
    analyzingJobs.length > 0 ||
    manualJobs.length > 0 ||
    readyJobs.length > 0 ||
    committingJobs.length > 0;

  const phase1State: 'active' | 'done' | 'idle' = uploading
    ? 'active'
    : hasAnyPipelineActivity
    ? 'done'
    : 'idle';

  const phase2State: 'active' | 'attention' | 'done' | 'idle' =
    analyzingJobs.length > 0
      ? 'active'
      : manualJobs.length > 0
      ? 'attention'
      : readyJobs.length > 0 || committingJobs.length > 0
      ? 'done'
      : 'idle';

  const phase3State: 'locked' | 'ready' | 'committing' | 'idle' = isValidationLocked
    ? 'locked'
    : committing || committingJobs.length > 0
    ? readyJobs.length > 0
      ? 'ready'
      : 'committing'
    : readyJobs.length > 0
    ? 'ready'
    : 'idle';

  const activeFileItem =
    activeFileIndex >= 0 && activeFileIndex < localQueue.length
      ? localQueue[activeFileIndex]
      : null;

  return (
    <div className="space-y-6">
      {/* Page Header */}
      <div className="flex flex-col sm:flex-row sm:items-end justify-between gap-3">
        <div>
          <h1 className="text-2xl sm:text-3xl font-bold text-white">Centre d’importation</h1>
          <p className="text-sm text-slate-400 mt-1">
            Envoyez vos ROMs, suivez l’analyse serveur et le pré-scraping en direct, puis validez l’intégration vers ES-DE une fois tout vérifié.
          </p>
        </div>

        {/* Global Lock / Ready Pill */}
        <div className="shrink-0">
          {isValidationLocked ? (
            <div className="inline-flex items-center gap-2 px-3.5 py-2 rounded-xl bg-amber-500/12 border border-amber-400/35 text-amber-200 text-xs font-semibold">
              <Lock className="w-3.5 h-3.5 text-amber-400 shrink-0" />
              <span>Validation verrouillée</span>
            </div>
          ) : readyJobs.length > 0 ? (
            <div className="inline-flex items-center gap-2 px-3.5 py-2 rounded-xl bg-emerald-500/12 border border-emerald-400/35 text-emerald-200 text-xs font-semibold">
              <Unlock className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
              <span>
                Validation déverrouillée ({readyJobs.length} prêt{readyJobs.length > 1 ? 's' : ''})
              </span>
            </div>
          ) : null}
        </div>
      </div>

      {/* Top 3-Phase Pipeline Stepper */}
      <div className="glass-card rounded-2xl p-4 border border-white/10">
        <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
          {/* Step 1: Upload */}
          <PhaseStepCard
            stepNumber={1}
            title="Envoi (Upload)"
            subtitle={
              uploading && activeFileItem
                ? `Fichier ${activeFileIndex + 1}/${localQueue.length} • ${overallPct}% (${formatSpeed(telemetry.currentBps)})`
                : phase1State === 'done'
                ? 'Transfert terminé vers la zone de transit'
                : 'Déposez vos ROMs ou archives'
            }
            tone={
              phase1State === 'active'
                ? 'violet-active'
                : phase1State === 'done'
                ? 'emerald-done'
                : 'idle'
            }
            icon={
              phase1State === 'active' ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : phase1State === 'done' ? (
                <Check className="w-4 h-4" />
              ) : (
                <UploadCloud className="w-4 h-4" />
              )
            }
          />

          {/* Step 2: Server Analysis & Pre-scraping */}
          <PhaseStepCard
            stepNumber={2}
            title="Analyse & Pré-scraping"
            subtitle={
              analyzingJobs.length > 0
                ? `${analyzingJobs.length} fichier${analyzingJobs.length > 1 ? 's' : ''} en traitement (${analysisAvgPct}%)`
                : manualJobs.length > 0
                ? `${manualJobs.length} intervention${manualJobs.length > 1 ? 's' : ''} manuelle${manualJobs.length > 1 ? 's' : ''} requise${manualJobs.length > 1 ? 's' : ''}`
                : phase2State === 'done'
                ? 'Empreintes, consoles & jaquettes vérifiées'
                : 'Hachage, détection & jaquettes'
            }
            tone={
              phase2State === 'active'
                ? 'cyan-active'
                : phase2State === 'attention'
                ? 'amber-warn'
                : phase2State === 'done'
                ? 'emerald-done'
                : 'idle'
            }
            icon={
              phase2State === 'active' ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : phase2State === 'attention' ? (
                <AlertTriangle className="w-4 h-4" />
              ) : phase2State === 'done' ? (
                <Check className="w-4 h-4" />
              ) : (
                <Sparkles className="w-4 h-4" />
              )
            }
          />

          {/* Step 3: Validation & ES-DE Import */}
          <PhaseStepCard
            stepNumber={3}
            title="Validation & Import ES-DE"
            subtitle={
              phase3State === 'locked'
                ? uploading && analyzingJobs.length > 0
                  ? 'Verrouillée : upload & analyse en cours'
                  : uploading
                  ? 'Verrouillée : attente fin de l’upload'
                  : `Verrouillée : ${analyzingJobs.length} analyse${analyzingJobs.length > 1 ? 's' : ''} en cours`
                : phase3State === 'ready'
                ? `Prêt : ${readyJobs.length} fichier${readyJobs.length > 1 ? 's' : ''} à valider`
                : phase3State === 'committing'
                ? `${committingJobs.length} import${committingJobs.length > 1 ? 's' : ''} en finalisation ES-DE`
                : 'En attente de fichiers prêts'
            }
            tone={
              phase3State === 'locked'
                ? 'locked'
                : phase3State === 'ready'
                ? 'emerald-ready'
                : phase3State === 'committing'
                ? 'violet-active'
                : 'idle'
            }
            icon={
              phase3State === 'locked' ? (
                <Lock className="w-4 h-4" />
              ) : phase3State === 'ready' ? (
                <ShieldCheck className="w-4 h-4" />
              ) : phase3State === 'committing' ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : (
                <Play className="w-4 h-4" />
              )
            }
          />
        </div>
      </div>

      {/* Compact Staging Zone (Zone tampon) Health & Cleanup Bar */}
      {stagingStatus && (
        <div
          className={`rounded-2xl px-4 py-3 border flex flex-col lg:flex-row lg:items-center justify-between gap-3 transition ${
            hasStagingResiduals
              ? 'bg-amber-500/[0.09] border-amber-400/40'
              : 'glass-card border-white/10'
          }`}
        >
          <div className="flex flex-wrap items-center gap-2.5 text-xs min-w-0">
            <div
              className={`w-8 h-8 rounded-xl border flex items-center justify-center shrink-0 ${
                hasStagingResiduals
                  ? 'bg-amber-500/20 border-amber-400/45 text-amber-300'
                  : 'bg-slate-900/90 border-white/10 text-slate-300'
              }`}
            >
              {hasStagingResiduals ? (
                <ShieldAlert className="w-4 h-4" />
              ) : (
                <HardDrive className="w-4 h-4" />
              )}
            </div>

            <div className="flex flex-wrap items-center gap-2 min-w-0">
              <span className="font-bold text-white">Zone tampon (Staging)</span>
              <span className="px-2 py-0.5 rounded-lg bg-slate-950/75 border border-white/10 font-mono text-[11px] text-slate-200">
                {stagingStatus.files_count} fichier{stagingStatus.files_count > 1 ? 's' : ''} •{' '}
                {formatBytes(stagingStatus.total_bytes)}
              </span>

              {stagingStatus.stale_uploads_count > 0 && (
                <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-lg bg-amber-500/20 border border-amber-400/45 text-amber-200 text-[11px] font-semibold">
                  <AlertTriangle className="w-3 h-3 shrink-0" />
                  {stagingStatus.stale_uploads_count} upload
                  {stagingStatus.stale_uploads_count > 1 ? 's' : ''} interrompu
                  {stagingStatus.stale_uploads_count > 1 ? 's' : ''}
                </span>
              )}

              {stagingStatus.orphan_dirs_count > 0 && (
                <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-lg bg-amber-500/20 border border-amber-400/45 text-amber-200 text-[11px] font-semibold">
                  <AlertTriangle className="w-3 h-3 shrink-0" />
                  {stagingStatus.orphan_dirs_count} orphelin
                  {stagingStatus.orphan_dirs_count > 1 ? 's' : ''} (
                  {formatBytes(stagingStatus.orphan_bytes)})
                </span>
              )}

              {stagingStatus.failed_with_staging_count > 0 && (
                <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-lg bg-rose-500/20 border border-rose-400/40 text-rose-200 text-[11px] font-semibold">
                  {stagingStatus.failed_with_staging_count} résidu
                  {stagingStatus.failed_with_staging_count > 1 ? 's' : ''} en échec
                </span>
              )}

              {!hasStagingResiduals && !stagingNotice && (
                <span className="text-[11px] text-slate-400">
                  Aucun résidu orphelin ou transfert expiré
                </span>
              )}

              {stagingNotice && (
                <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-lg bg-emerald-500/15 border border-emerald-400/35 text-emerald-200 text-[11px] font-medium">
                  <CheckCircle2 className="w-3 h-3 text-emerald-400 shrink-0" />
                  {stagingNotice}
                </span>
              )}
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              disabled={loadingStaging || cleaningStaging}
              onClick={fetchStagingStatus}
              className="p-2 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-300 hover:text-white transition cursor-pointer disabled:opacity-40"
              title="Actualiser l’état de la zone tampon"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loadingStaging ? 'animate-spin' : ''}`} />
            </button>

            <button
              type="button"
              disabled={cleaningStaging}
              onClick={handleCleanupStaging}
              className={`px-3 py-1.5 rounded-xl text-xs font-semibold border flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50 ${
                hasStagingResiduals
                  ? 'bg-amber-500 hover:bg-amber-400 border-amber-400 text-slate-950 shadow-sm shadow-amber-500/20'
                  : 'bg-white/5 hover:bg-white/10 border-white/12 text-slate-200 hover:text-white'
              }`}
              title="Supprimer les dossiers orphelins, résidus en échec et transferts expirés (> 15 min) sans toucher aux fichiers prêts"
            >
              {cleaningStaging ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Trash2 className="w-3.5 h-3.5" />
              )}
              Nettoyer la zone tampon
            </button>
          </div>
        </div>
      )}

      {/* Main 2-Panel Separation: Panel 1 (Upload) vs Panel 2 (Server Analysis, Pre-scraping & Validation) */}
      <div className="grid grid-cols-1 xl:grid-cols-12 gap-6 items-start">
        {/* ================================================================ */}
        {/* PANEL 1: ZONE D'ENVOI (UPLOAD)                                   */}
        {/* ================================================================ */}
        <section className="xl:col-span-5 glass-card rounded-3xl overflow-hidden border border-violet-500/20">
          {/* Distinct Panel 1 Header */}
          <div className="px-5 py-4 border-b border-white/8 bg-gradient-to-r from-violet-600/15 via-indigo-600/10 to-transparent flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2.5">
              <div className="w-8 h-8 rounded-xl bg-violet-500/20 border border-violet-400/35 flex items-center justify-center text-violet-300 shrink-0">
                <UploadCloud className="w-4 h-4" />
              </div>
              <div>
                <div className="text-[10px] font-mono uppercase tracking-widest text-violet-300 font-bold">
                  Section 1 • Envoi
                </div>
                <h2 className="text-sm sm:text-base font-bold text-white leading-tight">
                  Zone d’envoi (Upload)
                </h2>
              </div>
            </div>

            <select
              value={preselectedSystem}
              disabled={uploading}
              onChange={(e) => setPreselectedSystem(e.target.value)}
              className="px-2.5 py-1.5 rounded-xl bg-slate-950/85 border border-white/15 text-xs text-slate-200 max-w-[195px] disabled:opacity-50"
              title="Optionnel : forcer une console pour les fichiers déposés"
            >
              <option value="">✨ Détection auto</option>
              {consoles.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name}
                </option>
              ))}
            </select>
          </div>

          <div className="p-5 space-y-4">
            {/* Dropzone */}
            <div
              onDragOver={(e) => {
                e.preventDefault();
                if (!uploading) setDragging(true);
              }}
              onDragLeave={() => setDragging(false)}
              onDrop={(e) => {
                e.preventDefault();
                setDragging(false);
                if (!uploading) handleFilesDropped(e.dataTransfer.files);
              }}
              onClick={() => !uploading && fileInputRef.current?.click()}
              className={`relative rounded-2xl border-2 border-dashed p-6 text-center transition-all ${
                uploading
                  ? 'border-violet-500/30 bg-slate-950/60 cursor-not-allowed opacity-70'
                  : dragging
                  ? 'border-violet-400 bg-violet-500/15 scale-[1.01] cursor-pointer shadow-lg shadow-violet-500/15'
                  : 'border-white/15 hover:border-violet-400/60 bg-slate-950/45 hover:bg-slate-950/75 cursor-pointer'
              }`}
            >
              <input
                ref={fileInputRef}
                type="file"
                multiple
                disabled={uploading}
                className="hidden"
                onChange={(e) => handleFilesDropped(e.target.files)}
              />

              <div
                className={`w-14 h-14 rounded-2xl border flex items-center justify-center mx-auto mb-3 transition ${
                  uploading
                    ? 'bg-violet-500/20 border-violet-400/40'
                    : 'bg-violet-500/15 border-violet-500/30'
                }`}
              >
                {uploading ? (
                  <Loader2 className="w-6 h-6 text-violet-300 animate-spin" />
                ) : (
                  <UploadCloud className="w-6 h-6 text-violet-400" />
                )}
              </div>
              <h3 className="text-sm sm:text-base font-bold text-white">
                {uploading
                  ? 'Transfert du lot en cours…'
                  : 'Glissez-déposez vos ROMs ou archives ici'}
              </h3>
              <p className="text-xs text-slate-400 mt-1 leading-relaxed">
                {uploading
                  ? 'Chaque fichier est envoyé par blocs de 32 Mo puis transmis automatiquement au panneau d’analyse.'
                  : 'Cliquez pour parcourir — formats ROM, ISO, CHD, NSP, XCI, RVZ, 7z, ZIP supportés sans limite de taille.'}
              </p>
            </div>

            {/* Enhanced Visual Progress Bars during Active Upload */}
            {uploading && (
              <div className="rounded-2xl bg-gradient-to-b from-violet-500/12 to-slate-950/80 border border-violet-400/35 p-4 space-y-4">
                {/* 1. Overall Batch Progress + Cancel Action */}
                <div className="space-y-2">
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="text-[10px] font-mono uppercase tracking-wider text-violet-300 font-bold">
                        Progression globale du lot
                      </div>
                      <div className="text-xs text-slate-300 font-medium mt-0.5">
                        Fichier {Math.min(activeFileIndex + 1, localQueue.length)} /{' '}
                        {localQueue.length} •{' '}
                        <span className="font-mono text-slate-200">
                          {formatBytes(batchLoadedBytes)} / {formatBytes(batchTotalBytes)}
                        </span>
                      </div>
                    </div>

                    <div className="flex items-center gap-2.5 shrink-0">
                      <button
                        type="button"
                        disabled={cancellingUpload}
                        onClick={handleCancelUpload}
                        className="px-2.5 py-1 rounded-lg bg-rose-500/15 hover:bg-rose-500/30 border border-rose-400/40 text-rose-200 text-[11px] font-semibold inline-flex items-center gap-1 transition cursor-pointer disabled:opacity-50"
                        title="Interrompre le transfert et supprimer le fichier partiel de la zone tampon"
                      >
                        {cancellingUpload ? (
                          <Loader2 className="w-3 h-3 animate-spin" />
                        ) : (
                          <X className="w-3 h-3" />
                        )}
                        {cancellingUpload ? 'Annulation…' : 'Annuler l’envoi'}
                      </button>
                      <div className="text-2xl font-display font-bold text-transparent bg-clip-text bg-gradient-to-r from-violet-300 via-cyan-300 to-emerald-300 leading-none">
                        {overallPct}%
                      </div>
                    </div>
                  </div>

                  {/* Thick luminous batch bar with 25/50/75% tick markers */}
                  <div className="relative h-3.5 rounded-full bg-slate-950 border border-white/15 overflow-hidden shadow-inner">
                    <div
                      className="h-full rounded-full bg-gradient-to-r from-violet-500 via-indigo-400 to-cyan-400 progress-shimmer transition-all duration-150 shadow-[0_0_16px_rgba(34,211,238,0.45)]"
                      style={{ width: `${Math.max(2, overallPct)}%` }}
                    />
                    <div className="pointer-events-none absolute inset-0 flex justify-evenly">
                      <span className="w-px h-full bg-white/15" />
                      <span className="w-px h-full bg-white/15" />
                      <span className="w-px h-full bg-white/15" />
                    </div>
                  </div>
                </div>

                {/* Live Network Retry Banner */}
                {retryInfo && (
                  <div className="px-3 py-2 rounded-xl bg-amber-500/15 border border-amber-400/40 text-amber-200 text-[11px] flex items-center gap-2">
                    <Wifi className="w-3.5 h-3.5 text-amber-300 animate-pulse shrink-0" />
                    <span className="min-w-0 truncate">
                      Reconnexion / nouvelle tentative {retryInfo.attempt}/{retryInfo.maxAttempts}…{' '}
                      <span className="text-amber-300/80">({retryInfo.reason})</span>
                    </span>
                  </div>
                )}

                {/* 2. Current File Progress */}
                {activeFileItem && (
                  <div className="pt-3 border-t border-white/8 space-y-1.5">
                    <div className="flex items-center justify-between gap-2 text-xs">
                      <span className="flex items-center gap-1.5 text-cyan-200 font-semibold min-w-0">
                        <FileArchive className="w-3.5 h-3.5 text-cyan-400 shrink-0" />
                        <span className="truncate" title={activeFileItem.name}>
                          {activeFileItem.name}
                        </span>
                      </span>
                      <span className="font-mono text-cyan-300 font-bold shrink-0">
                        {currentFilePct}%
                      </span>
                    </div>

                    <div className="h-2.5 rounded-full bg-slate-950 border border-white/10 overflow-hidden">
                      <div
                        className="h-full rounded-full bg-gradient-to-r from-cyan-500 via-sky-400 to-emerald-400 progress-shimmer progress-stripes transition-all duration-150"
                        style={{ width: `${Math.max(2, currentFilePct)}%` }}
                      />
                    </div>

                    <div className="flex items-center justify-between text-[11px] font-mono text-slate-400">
                      <span>Fichier courant</span>
                      <span>
                        {formatBytes(currentFileLoaded)} / {formatBytes(currentFileTotal)}
                      </span>
                    </div>
                  </div>
                )}
              </div>
            )}

            {/* Real-time Upload Speed SVG Chart & Telemetry */}
            <UploadSpeedChart telemetry={telemetry} active={uploading} />

            {/* Local Batch Queue (Current or Last Dropped Batch) */}
            {localQueue.length > 0 && (
              <div className="rounded-2xl bg-slate-950/65 border border-white/10 overflow-hidden">
                <div className="px-3.5 py-2.5 border-b border-white/8 flex items-center justify-between gap-2">
                  <div className="text-xs font-bold text-slate-200 flex items-center gap-2">
                    <span>File d’envoi du lot</span>
                    <span className="px-1.5 py-0.5 rounded-md bg-white/8 text-[10px] font-mono text-slate-300">
                      {localQueue.filter((q) => q.status === 'sent').length}/{localQueue.length}
                    </span>
                  </div>
                  {!uploading && (
                    <button
                      type="button"
                      onClick={() => setLocalQueue([])}
                      className="text-[11px] text-slate-400 hover:text-slate-200 transition cursor-pointer"
                    >
                      Masquer
                    </button>
                  )}
                </div>

                <div className="divide-y divide-white/6 max-h-[210px] overflow-y-auto">
                  {localQueue.map((item) => (
                    <div key={item.id} className="px-3.5 py-2.5 space-y-1.5">
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex items-center gap-2 min-w-0">
                          {item.status === 'sent' ? (
                            <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
                          ) : item.status === 'uploading' ? (
                            <Loader2 className="w-4 h-4 text-cyan-400 animate-spin shrink-0" />
                          ) : item.status === 'error' ? (
                            <XCircle className="w-4 h-4 text-rose-400 shrink-0" />
                          ) : item.status === 'cancelled' ? (
                            <X className="w-4 h-4 text-slate-400 shrink-0" />
                          ) : (
                            <Clock className="w-4 h-4 text-slate-500 shrink-0" />
                          )}
                          <span
                            className="text-xs font-medium text-slate-200 truncate"
                            title={item.name}
                          >
                            {item.name}
                          </span>
                        </div>

                        <div className="flex items-center gap-2 shrink-0">
                          <span className="text-[10px] font-mono text-slate-400">
                            {formatBytes(item.size)}
                          </span>
                          {item.status === 'pending' && (
                            <span className="px-1.5 py-0.5 rounded bg-slate-800 text-slate-400 text-[10px] font-semibold">
                              En attente
                            </span>
                          )}
                          {item.status === 'uploading' && (
                            <span className="px-1.5 py-0.5 rounded bg-cyan-500/20 text-cyan-300 text-[10px] font-mono font-bold">
                              {item.pct}%
                            </span>
                          )}
                          {item.status === 'sent' && (
                            <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 text-[10px] font-semibold">
                              Envoyé
                            </span>
                          )}
                          {item.status === 'error' && (
                            <span className="px-1.5 py-0.5 rounded bg-rose-500/20 text-rose-300 text-[10px] font-semibold">
                              Erreur
                            </span>
                          )}
                          {item.status === 'cancelled' && (
                            <span className="px-1.5 py-0.5 rounded bg-slate-700/70 text-slate-300 text-[10px] font-semibold">
                              Annulé
                            </span>
                          )}
                        </div>
                      </div>

                      {item.status === 'uploading' && (
                        <div className="h-1.5 rounded-full bg-slate-900 overflow-hidden">
                          <div
                            className="h-full rounded-full bg-gradient-to-r from-violet-500 to-cyan-400 progress-shimmer transition-all duration-150"
                            style={{ width: `${Math.max(4, item.pct)}%` }}
                          />
                        </div>
                      )}

                      {(item.status === 'error' || item.status === 'cancelled') && item.error && (
                        <div
                          className={`text-[11px] pl-6 ${
                            item.status === 'cancelled' ? 'text-slate-400' : 'text-rose-300'
                          }`}
                        >
                          {item.error}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              </div>
            )}

            {/* Structured Categorized Errors Panel */}
            {uploadErrors.length > 0 && (
              <div className="rounded-2xl bg-rose-500/[0.08] border border-rose-500/35 overflow-hidden">
                <div className="px-3.5 py-2.5 border-b border-rose-500/20 flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-xs font-bold text-rose-200">
                    <XCircle className="w-4 h-4 text-rose-400 shrink-0" />
                    <span>
                      Incidents d’envoi ({uploadErrors.length})
                    </span>
                  </div>
                  <button
                    type="button"
                    onClick={() => setUploadErrors([])}
                    className="px-2 py-0.5 rounded-lg hover:bg-rose-500/20 text-rose-200/80 hover:text-rose-100 text-[11px] font-medium inline-flex items-center gap-1 transition cursor-pointer"
                    title="Fermer les alertes d’envoi"
                  >
                    <X className="w-3.5 h-3.5" />
                    Fermer
                  </button>
                </div>

                <div className="divide-y divide-rose-500/15 max-h-[200px] overflow-y-auto">
                  {uploadErrors.map((errItem) => {
                    const meta = UPLOAD_ERROR_CATEGORY_META[errItem.category];
                    return (
                      <div key={errItem.id} className="px-3.5 py-2.5 space-y-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <span
                            className={`px-1.5 py-0.5 rounded border text-[10px] font-bold uppercase tracking-wide shrink-0 ${meta.badgeClass}`}
                          >
                            {meta.label}
                          </span>
                          {errItem.filename && (
                            <span
                              className="text-xs font-semibold text-white truncate"
                              title={errItem.filename}
                            >
                              {errItem.filename}
                            </span>
                          )}
                        </div>
                        <p className="text-[11px] text-rose-200/90 leading-relaxed">
                          {errItem.message}
                        </p>
                      </div>
                    );
                  })}
                </div>
              </div>
            )}
          </div>
        </section>

        {/* ================================================================ */}
        {/* PANEL 2: ANALYSE SERVEUR, PRÉ-SCRAPING & VALIDATION              */}
        {/* ================================================================ */}
        <section className="xl:col-span-7 glass-card rounded-3xl overflow-hidden border border-cyan-500/20">
          {/* Distinct Panel 2 Header */}
          <div className="px-5 py-4 border-b border-white/8 bg-gradient-to-r from-cyan-600/15 via-emerald-600/10 to-transparent flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2.5">
              <div className="w-8 h-8 rounded-xl bg-cyan-500/20 border border-cyan-400/35 flex items-center justify-center text-cyan-300 shrink-0">
                <Sparkles className="w-4 h-4" />
              </div>
              <div>
                <div className="text-[10px] font-mono uppercase tracking-widest text-cyan-300 font-bold">
                  Section 2 • Traitement serveur & Validation
                </div>
                <h2 className="text-sm sm:text-base font-bold text-white leading-tight">
                  Analyse serveur, Pré-scraping & Validation
                </h2>
              </div>
            </div>

            {analyzingJobs.length > 0 && (
              <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-cyan-500/15 border border-cyan-400/35 text-cyan-200 text-xs font-semibold">
                <Loader2 className="w-3.5 h-3.5 animate-spin text-cyan-300" />
                {analyzingJobs.length} en analyse
              </span>
            )}
          </div>

          <div className="p-5 space-y-5">
            {readyJobs.length === 0 && manualJobs.length === 0 && analyzingJobs.length === 0 ? (
              <div className="rounded-2xl border border-dashed border-white/10 bg-slate-950/35 py-14 px-6 text-center">
                <Layers className="w-10 h-10 text-slate-600 mx-auto mb-3" />
                <p className="text-sm font-semibold text-slate-300">
                  {uploading
                    ? 'Envoi en cours… les fichiers apparaîtront ici dès réception'
                    : 'Aucun fichier en analyse ou en attente de validation'}
                </p>
                <p className="text-xs text-slate-500 mt-1 max-w-md mx-auto">
                  Les fichiers transférés depuis la zone d’envoi sont inspectés (7zz, empreinte CRC32/MD5, détection de console et pré-scraping des jaquettes) avant votre validation finale.
                </p>
              </div>
            ) : (
              <>
                {/* Evaluation KPI Bar */}
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
                  <PreviewStat
                    icon={<HardDrive className="w-4 h-4 text-emerald-400" />}
                    label="Volume en transit"
                    value={formatBytes(previewSummary.totalBytes)}
                  />
                  <PreviewStat
                    icon={
                      analyzingJobs.length > 0 ? (
                        <Loader2 className="w-4 h-4 text-cyan-400 animate-spin" />
                      ) : (
                        <Cpu className="w-4 h-4 text-cyan-400" />
                      )
                    }
                    label="En analyse"
                    value={String(analyzingJobs.length)}
                    tone={analyzingJobs.length > 0 ? 'cyan' : 'default'}
                  />
                  <PreviewStat
                    icon={<AlertTriangle className="w-4 h-4 text-amber-400" />}
                    label="Interventions"
                    value={String(manualJobs.length)}
                    tone={manualJobs.length > 0 ? 'amber' : 'default'}
                  />
                  <PreviewStat
                    icon={<CheckCircle2 className="w-4 h-4 text-violet-400" />}
                    label="Prêts à valider"
                    value={String(readyJobs.length)}
                    tone={readyJobs.length > 0 && !isValidationLocked ? 'emerald' : 'default'}
                  />
                </div>

                {/* ====================================================== */}
                {/* SUB-ZONE 2A: SERVER ANALYSIS & PRE-SCRAPING IN PROGRESS */}
                {/* ====================================================== */}
                {analyzingJobs.length > 0 && (
                  <div className="rounded-2xl bg-cyan-500/[0.08] border border-cyan-400/35 p-4 space-y-3.5">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-2 text-cyan-100 font-bold text-sm">
                        <Loader2 className="w-4 h-4 animate-spin text-cyan-400 shrink-0" />
                        <span>
                          Analyse serveur & pré-scraping en cours ({analyzingJobs.length})
                        </span>
                      </div>
                      <span className="text-sm font-mono font-bold text-cyan-300">
                        {analysisAvgPct}%
                      </span>
                    </div>

                    {/* Aggregate Analysis Bar */}
                    <div className="h-2.5 rounded-full bg-slate-950/90 border border-cyan-400/25 overflow-hidden">
                      <div
                        className="h-full rounded-full bg-gradient-to-r from-cyan-500 via-sky-400 to-violet-400 progress-shimmer progress-stripes transition-all duration-300"
                        style={{ width: `${Math.max(5, analysisAvgPct)}%` }}
                      />
                    </div>

                    {/* Individual Analyzing File Cards with 4-Step Pipeline */}
                    <div className="space-y-2.5 max-h-[300px] overflow-y-auto pr-1">
                      {analyzingJobs.map((job) => {
                        const activeStep = getAnalysisStepIndex(job.status);
                        const pct = Math.max(0, Math.min(100, Math.round(job.progress || 0)));
                        return (
                          <div
                            key={job.id}
                            className="rounded-xl bg-slate-950/80 border border-cyan-500/20 p-3 space-y-2.5"
                          >
                            <div className="flex items-start justify-between gap-2">
                              <div className="min-w-0 flex-1">
                                <div className="flex items-center gap-2">
                                  <span
                                    className="text-xs font-bold text-white truncate"
                                    title={job.original_filename}
                                  >
                                    {job.detected_title || job.original_filename}
                                  </span>
                                  <span className="px-1.5 py-0.5 rounded bg-cyan-500/20 border border-cyan-400/30 text-[10px] font-semibold text-cyan-200 shrink-0">
                                    {getAnalysisStatusLabel(job.status)}
                                  </span>
                                </div>
                                <div className="text-[11px] text-slate-400 truncate mt-0.5">
                                  {job.stage_detail || job.original_filename} •{' '}
                                  <span className="font-mono">{formatBytes(job.file_size)}</span>
                                </div>
                              </div>

                              <div className="flex items-center gap-2 shrink-0">
                                <span className="text-sm font-mono font-bold text-cyan-300">
                                  {pct}%
                                </span>
                                <button
                                  type="button"
                                  disabled={deletingJobId === job.id}
                                  onClick={() => handleDeleteJob(job.id)}
                                  className="p-1 rounded-lg hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 transition cursor-pointer disabled:opacity-40"
                                  title="Annuler cette tâche et libérer la zone tampon"
                                >
                                  {deletingJobId === job.id ? (
                                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                                  ) : (
                                    <X className="w-3.5 h-3.5" />
                                  )}
                                </button>
                              </div>
                            </div>

                            {/* Individual Visual Progress Bar */}
                            <div className="h-2 rounded-full bg-slate-900 border border-white/10 overflow-hidden">
                              <div
                                className="h-full rounded-full bg-gradient-to-r from-sky-500 via-cyan-400 to-emerald-400 progress-shimmer transition-all duration-300"
                                style={{ width: `${Math.max(5, pct)}%` }}
                              />
                            </div>

                            {/* 4-Step Analysis Pipeline Indicator */}
                            <div className="grid grid-cols-4 gap-1.5 pt-0.5">
                              {ANALYSIS_STEPS.map((st, idx) => {
                                const isDone = idx < activeStep;
                                const isCurrent = idx === activeStep;
                                return (
                                  <div
                                    key={st.key}
                                    className={`px-2 py-1 rounded-lg border text-[10px] font-semibold flex items-center justify-center gap-1 transition ${
                                      isDone
                                        ? 'bg-emerald-500/15 border-emerald-400/35 text-emerald-300'
                                        : isCurrent
                                        ? 'bg-cyan-500/20 border-cyan-400/45 text-cyan-200 shadow-sm shadow-cyan-500/15'
                                        : 'bg-white/[0.02] border-white/8 text-slate-500'
                                    }`}
                                  >
                                    {isDone ? (
                                      <Check className="w-2.5 h-2.5 shrink-0" />
                                    ) : isCurrent ? (
                                      <Loader2 className="w-2.5 h-2.5 animate-spin shrink-0" />
                                    ) : (
                                      <span className="w-1.5 h-1.5 rounded-full bg-slate-600 shrink-0" />
                                    )}
                                    <span className="truncate">{st.label}</span>
                                  </div>
                                );
                              })}
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </div>
                )}

                {/* ====================================================== */}
                {/* SUB-ZONE 2B: MANUAL INTERVENTIONS REQUIRED             */}
                {/* ====================================================== */}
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
                              type="button"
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
                                  type="button"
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
                              type="button"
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

                {/* ====================================================== */}
                {/* SUB-ZONE 2C: READY FILES GROUPED BY CONSOLE            */}
                {/* ====================================================== */}
                {previewSummary.groups.length > 0 && (
                  <div className="space-y-3">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-xs font-bold uppercase tracking-wider text-emerald-300 flex items-center gap-1.5">
                        <CheckCircle2 className="w-3.5 h-3.5" />
                        Fichiers prêts à valider ({readyJobs.length})
                      </span>
                      <span className="text-[11px] font-mono text-slate-400">
                        {previewSummary.groups.length} console
                        {previewSummary.groups.length > 1 ? 's' : ''} •{' '}
                        {formatBytes(previewSummary.readyBytes)}
                      </span>
                    </div>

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
                                          <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-cyan-500/20 border border-cyan-400/30 text-cyan-200 text-[10px] font-bold uppercase">
                                            <ArrowUpCircle className="w-3 h-3" />
                                            Update {job.version || ''}
                                          </span>
                                        ) : job.content_kind === 'dlc' ? (
                                          <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-fuchsia-500/20 border border-fuchsia-400/30 text-fuchsia-200 text-[10px] font-bold uppercase">
                                            <Package className="w-3 h-3" />
                                            DLC{job.version ? ` ${job.version}` : ''}
                                          </span>
                                        ) : (
                                          <span className="px-1.5 py-0.5 rounded bg-violet-500/20 border border-violet-400/30 text-violet-200 text-[10px] font-bold uppercase">
                                            Jeu
                                          </span>
                                        )}

                                        {job.title_id && (
                                          <span
                                            className="px-1.5 py-0.5 rounded bg-slate-900 border border-white/10 text-[10px] font-mono text-slate-300"
                                            title={`Title ID détecté : ${job.title_id}`}
                                          >
                                            {job.title_id}
                                          </span>
                                        )}

                                        <span className="text-sm font-bold text-white truncate">
                                          {job.detected_title || job.original_filename}
                                        </span>
                                      </div>

                                      <div
                                        className="text-[11px] font-mono text-slate-400 truncate mt-0.5"
                                        title={job.original_filename}
                                      >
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
                                      className="px-2 py-1.5 rounded-lg bg-slate-900 border border-white/10 text-[11px] text-slate-200 max-w-[135px] disabled:opacity-50"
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
                                      className="p-1.5 rounded-lg hover:bg-rose-500/20 text-slate-500 hover:text-rose-300 cursor-pointer disabled:opacity-40"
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
                  </div>
                )}

                {/* ====================================================== */}
                {/* SUB-ZONE 2D: FINAL VALIDATION ACTION BAR (STRICT LOCK) */}
                {/* ====================================================== */}
                <div
                  className={`rounded-2xl p-4 border space-y-3 transition ${
                    isValidationLocked
                      ? 'bg-amber-500/[0.08] border-amber-400/35'
                      : readyJobs.length > 0
                      ? 'bg-emerald-500/[0.07] border-emerald-400/30'
                      : 'bg-slate-950/60 border-white/10'
                  }`}
                >
                  <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
                    <div className="flex items-start gap-2.5 text-xs min-w-0">
                      {isValidationLocked ? (
                        <>
                          <div className="w-8 h-8 rounded-xl bg-amber-500/20 border border-amber-400/40 flex items-center justify-center text-amber-300 shrink-0 mt-0.5">
                            <Lock className="w-4 h-4" />
                          </div>
                          <div className="space-y-0.5">
                            <div className="font-bold text-amber-200 flex items-center gap-1.5">
                              <Loader2 className="w-3.5 h-3.5 animate-spin text-amber-300" />
                              Validation temporairement verrouillée
                            </div>
                            <p className="text-amber-100/80 leading-relaxed">{lockReason}</p>
                          </div>
                        </>
                      ) : manualJobs.length > 0 ? (
                        <div className="text-amber-300 leading-relaxed">
                          {manualJobs.length} fichier{manualJobs.length > 1 ? 's' : ''} attendent votre choix de console
                          {readyJobs.length > 0
                            ? ` (les ${readyJobs.length} fichier${readyJobs.length > 1 ? 's' : ''} prêt${readyJobs.length > 1 ? 's' : ''} peuvent être validés).`
                            : '.'}
                        </div>
                      ) : readyJobs.length > 0 ? (
                        <div className="flex items-start gap-2 text-emerald-200">
                          <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
                          <span>
                            Upload et analyse terminés à 100 % ! Les jeux de base seront importés avant leurs Updates et DLC.
                          </span>
                        </div>
                      ) : (
                        <span className="text-slate-400">
                          Aucun fichier prêt à valider pour le moment.
                        </span>
                      )}
                    </div>

                    <button
                      type="button"
                      disabled={!canCommit}
                      onClick={handleCommitAllReady}
                      title={lockReason || undefined}
                      className={`px-6 py-3 rounded-xl font-bold text-sm flex items-center justify-center gap-2 transition shrink-0 ${
                        isValidationLocked
                          ? 'bg-slate-800/90 border border-amber-400/35 text-amber-200/80 cursor-not-allowed'
                          : canCommit
                          ? 'bg-gradient-to-r from-emerald-600 via-teal-600 to-cyan-600 hover:from-emerald-500 hover:via-teal-500 hover:to-cyan-500 text-white shadow-lg shadow-emerald-600/25 cursor-pointer'
                          : 'bg-slate-800/80 border border-white/10 text-slate-500 cursor-not-allowed'
                      }`}
                    >
                      {committing ? (
                        <>
                          <Loader2 className="w-4 h-4 animate-spin" />
                          Validation en cours…
                        </>
                      ) : isValidationLocked ? (
                        <>
                          <Lock className="w-4 h-4 text-amber-300" />
                          Validation verrouillée
                        </>
                      ) : (
                        <>
                          <Play className="w-4 h-4 fill-current" />
                          Valider & Importer ({readyJobs.length} prêt
                          {readyJobs.length > 1 ? 's' : ''} •{' '}
                          {formatBytes(previewSummary.readyBytes)})
                        </>
                      )}
                    </button>
                  </div>
                </div>
              </>
            )}
          </div>
        </section>
      </div>

      {/* Bottom Section: Rich Responsive Import History Table */}
      <ImportHistoryTable
        committingJobs={committingJobs}
        finishedJobs={finishedJobs}
        consoleMap={consoleMap}
        onOpenGame={onOpenGame}
        onDeleteJob={handleDeleteJob}
        onClearFinished={handleClearFinished}
      />
    </div>
  );
};

const PhaseStepCard: React.FC<{
  stepNumber: number;
  title: string;
  subtitle: string;
  icon: React.ReactNode;
  tone: 'idle' | 'violet-active' | 'cyan-active' | 'amber-warn' | 'locked' | 'emerald-done' | 'emerald-ready';
}> = ({ stepNumber, title, subtitle, icon, tone }) => {
  const styles: Record<typeof tone, { card: string; badge: string; title: string; sub: string }> = {
    idle: {
      card: 'bg-slate-950/50 border-white/8',
      badge: 'bg-white/6 border-white/10 text-slate-400',
      title: 'text-slate-300',
      sub: 'text-slate-500',
    },
    'violet-active': {
      card: 'bg-violet-500/12 border-violet-400/45 shadow-sm shadow-violet-500/15',
      badge: 'bg-violet-500/25 border-violet-400/50 text-violet-200',
      title: 'text-white',
      sub: 'text-violet-200/90',
    },
    'cyan-active': {
      card: 'bg-cyan-500/12 border-cyan-400/45 shadow-sm shadow-cyan-500/15',
      badge: 'bg-cyan-500/25 border-cyan-400/50 text-cyan-200',
      title: 'text-white',
      sub: 'text-cyan-200/90',
    },
    'amber-warn': {
      card: 'bg-amber-500/12 border-amber-400/45',
      badge: 'bg-amber-500/25 border-amber-400/50 text-amber-200',
      title: 'text-amber-100',
      sub: 'text-amber-200/85',
    },
    locked: {
      card: 'bg-amber-500/[0.07] border-amber-400/35 border-dashed',
      badge: 'bg-amber-500/20 border-amber-400/40 text-amber-300',
      title: 'text-amber-100',
      sub: 'text-amber-200/80',
    },
    'emerald-done': {
      card: 'bg-emerald-500/[0.08] border-emerald-400/30',
      badge: 'bg-emerald-500/20 border-emerald-400/45 text-emerald-300',
      title: 'text-emerald-100',
      sub: 'text-emerald-300/80',
    },
    'emerald-ready': {
      card: 'bg-emerald-500/15 border-emerald-400/50 shadow-sm shadow-emerald-500/20',
      badge: 'bg-emerald-500/25 border-emerald-300/60 text-emerald-200',
      title: 'text-white',
      sub: 'text-emerald-200',
    },
  };

  const s = styles[tone];

  return (
    <div className={`rounded-xl border px-3.5 py-3 flex items-center gap-3 transition ${s.card}`}>
      <div
        className={`w-9 h-9 rounded-xl border flex items-center justify-center shrink-0 ${s.badge}`}
      >
        {icon}
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          <span className="text-[10px] font-mono uppercase tracking-wider text-slate-500 font-bold">
            Étape {stepNumber}
          </span>
        </div>
        <div className={`text-xs sm:text-sm font-bold truncate ${s.title}`}>{title}</div>
        <div className={`text-[11px] truncate mt-0.5 ${s.sub}`} title={subtitle}>
          {subtitle}
        </div>
      </div>
    </div>
  );
};

const PreviewStat: React.FC<{
  icon: React.ReactNode;
  label: string;
  value: string;
  tone?: 'default' | 'amber' | 'cyan' | 'emerald';
}> = ({ icon, label, value, tone = 'default' }) => {
  const toneClasses = {
    default: 'bg-slate-950/65 border-white/8 text-white',
    amber: 'bg-amber-500/15 border-amber-500/40 text-amber-300',
    cyan: 'bg-cyan-500/12 border-cyan-400/35 text-cyan-200',
    emerald: 'bg-emerald-500/12 border-emerald-400/35 text-emerald-300',
  };

  return (
    <div className={`p-3 rounded-xl border ${toneClasses[tone]}`}>
      <div className="flex items-center gap-1.5 text-[11px] text-slate-400">
        {icon}
        <span className="truncate">{label}</span>
      </div>
      <div className="text-lg font-bold font-display mt-1">{value}</div>
    </div>
  );
};
