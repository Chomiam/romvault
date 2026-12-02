import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Archive,
  ArrowDown,
  ArrowRight,
  ArrowUp,
  ArrowUpDown,
  CheckCircle2,
  Clock,
  Cpu,
  Database,
  Disc,
  ExternalLink,
  FileArchive,
  FolderOpen,
  HardDrive,
  Info,
  Layers,
  Loader2,
  Lock,
  Pause,
  PieChart,
  Play,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldAlert,
  ShieldCheck,
  SkipForward,
  SlidersHorizontal,
  Sparkles,
  Square,
  Trash2,
  Wrench,
  X,
  XCircle,
  Zap,
} from 'lucide-react';
import { api, formatBytes } from '../api';
import type {
  CandidatesResponse,
  CompressionBatchState,
  CompressionCandidate,
  CompressionStrategy,
  CpuProfile,
  StorageConsoleBreakdown,
  StorageOverviewResponse,
  VolumeInfo,
} from '../types';
import { ConsoleArtwork } from './ConsoleArtwork';

interface Props {
  isAdmin: boolean;
  batchState: CompressionBatchState | null;
  onBatchStateChange: (s: CompressionBatchState) => void;
  onOpenGame: (gameId: number) => void;
  onLibraryChanged: () => void;
}

type SubTab = 'overview' | 'compressor';
type ConsoleSortKey = 'total_bytes' | 'files_count' | 'estimated_savings_bytes';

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

function strategyBadge(strategy: CompressionStrategy, targetFormat: string): {
  label: string;
  className: string;
} {
  switch (strategy) {
    case 'chd_cd':
    case 'chd_dvd':
      return {
        label: 'CHD',
        className: 'bg-cyan-500/15 border-cyan-500/35 text-cyan-300',
      };
    case 'rvz':
      return {
        label: 'RVZ',
        className: 'bg-violet-500/15 border-violet-500/35 text-violet-300',
      };
    case 'zip_ultra':
      return {
        label: 'ZIP Ultra',
        className: 'bg-emerald-500/15 border-emerald-500/35 text-emerald-300',
      };
    case 'seven_zip_max':
      return {
        label: '7z LZMA2',
        className: 'bg-amber-500/15 border-amber-500/35 text-amber-300',
      };
    case 'switch_nsz_or7z':
      if (targetFormat.includes('nsz')) {
        return {
          label: 'NSZ',
          className: 'bg-rose-500/15 border-rose-500/35 text-rose-300',
        };
      }
      return {
        label: '7z LZMA2',
        className: 'bg-amber-500/15 border-amber-500/35 text-amber-300',
      };
    case 'skip':
      return {
        label: 'Natif',
        className: 'bg-slate-800/80 border-white/10 text-slate-400',
      };
    default:
      return {
        label: targetFormat || '—',
        className: 'bg-slate-800/80 border-white/10 text-slate-300',
      };
  }
}

function statusPillMeta(status: string): { label: string; className: string } {
  switch (status) {
    case 'optimizable':
      return {
        label: 'À optimiser',
        className: 'bg-emerald-500/15 border-emerald-500/35 text-emerald-300',
      };
    case 'optimal':
      return {
        label: 'Optimal',
        className: 'bg-cyan-500/10 border-cyan-500/25 text-cyan-300',
      };
    case 'skipped_no_gain':
      return {
        label: 'Gain nul',
        className: 'bg-slate-800/80 border-white/10 text-slate-400',
      };
    case 'skipped':
      return {
        label: 'Ignoré',
        className: 'bg-slate-800/80 border-white/10 text-slate-400',
      };
    case 'tool_missing':
      return {
        label: 'Outil manquant',
        className: 'bg-amber-500/15 border-amber-500/35 text-amber-300',
      };
    default:
      return {
        label: status,
        className: 'bg-slate-800/80 border-white/10 text-slate-300',
      };
  }
}

function gaugeGradient(alertLevel: string): string {
  switch (alertLevel) {
    case 'critical':
      return 'from-rose-600 via-rose-500 to-pink-400';
    case 'warning':
      return 'from-amber-600 via-amber-500 to-yellow-400';
    default:
      return 'from-violet-500 via-cyan-500 to-emerald-400';
  }
}

function alertBadgeMeta(alertLevel: string): { label: string; className: string } {
  switch (alertLevel) {
    case 'critical':
      return {
        label: 'Critique (≥ 90 %)',
        className: 'bg-rose-500/15 border-rose-500/35 text-rose-300',
      };
    case 'warning':
      return {
        label: 'Attention (≥ 75 %)',
        className: 'bg-amber-500/15 border-amber-500/35 text-amber-300',
      };
    default:
      return {
        label: 'Sain',
        className: 'bg-emerald-500/15 border-emerald-500/30 text-emerald-300',
      };
  }
}

function cpuProfileLabel(profile?: string): string {
  switch (profile) {
    case 'eco':
      return 'Éco • Silencieux';
    case 'performance':
      return 'Performance';
    default:
      return 'Équilibré • nice +19';
  }
}

function errorCategoryBadge(category?: string | null): { label: string; className: string } {
  switch (category) {
    case 'disk_full':
      return {
        label: 'Disque plein',
        className: 'bg-rose-600/25 border-rose-500/50 text-rose-200',
      };
    case 'interrupted':
      return {
        label: 'Interrompu',
        className: 'bg-amber-500/20 border-amber-500/45 text-amber-200',
      };
    case 'corrupted_source':
      return {
        label: 'Source corrompue',
        className: 'bg-orange-500/20 border-orange-500/45 text-orange-200',
      };
    case 'verification_failed':
      return {
        label: 'Intégrité',
        className: 'bg-fuchsia-500/20 border-fuchsia-500/45 text-fuchsia-200',
      };
    case 'timeout':
      return {
        label: 'Timeout',
        className: 'bg-yellow-500/20 border-yellow-500/45 text-yellow-200',
      };
    case 'missing_file':
      return {
        label: 'Fichier manquant',
        className: 'bg-slate-700/70 border-slate-500/40 text-slate-200',
      };
    case 'io_error':
      return {
        label: 'E/S Disque',
        className: 'bg-red-500/20 border-red-500/45 text-red-200',
      };
    default:
      return {
        label: 'Outil',
        className: 'bg-rose-500/15 border-rose-500/35 text-rose-300',
      };
  }
}

export const StorageView: React.FC<Props> = ({
  isAdmin,
  batchState,
  onBatchStateChange,
  onOpenGame,
  onLibraryChanged,
}) => {
  const [overview, setOverview] = useState<StorageOverviewResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [analyzing, setAnalyzing] = useState(false);
  const [purgingStaging, setPurgingStaging] = useState(false);

  const [subTab, setSubTab] = useState<SubTab>('overview');
  const [feedTab, setFeedTab] = useState<'live' | 'errors'>('live');

  // Feedback banners
  const [bannerMsg, setBannerMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  // Overview tab state
  const [overviewConsoleFilter, setOverviewConsoleFilter] = useState<string | null>(null);
  const [hoveredConsoleId, setHoveredConsoleId] = useState<string | null>(null);
  const [consoleSortKey, setConsoleSortKey] = useState<ConsoleSortKey>('total_bytes');
  const [consoleSortAsc, setConsoleSortAsc] = useState(false);

  // Compressor tab filters & options
  const [candSystem, setCandSystem] = useState<string>('all');
  const [candStatus, setCandStatus] = useState<string>('optimizable');
  const [candKind, setCandKind] = useState<string>('all');
  const [candReason, setCandReason] = useState<string>('all');
  const [candSearch, setCandSearch] = useState<string>('');
  const [debouncedSearch, setDebouncedSearch] = useState<string>('');

  const [includeDeflate, setIncludeDeflate] = useState<boolean>(true);
  const [includeArcade, setIncludeArcade] = useState<boolean>(false);
  const [includeVitaVpk, setIncludeVitaVpk] = useState<boolean>(false);
  const [rvzMaxCompression, setRvzMaxCompression] = useState<boolean>(false);
  const [minSavingsPct, setMinSavingsPct] = useState<number>(1);
  const [cpuProfile, setCpuProfile] = useState<CpuProfile>('balanced');

  const [candidatesData, setCandidatesData] = useState<CandidatesResponse | null>(null);
  const [loadingCandidates, setLoadingCandidates] = useState(false);
  const [selectedKeys, setSelectedKeys] = useState<Set<string>>(new Set());

  // Batch action state
  const [launching, setLaunching] = useState(false);
  const [actionBusy, setActionBusy] = useState(false);
  const [recoveryBusy, setRecoveryBusy] = useState(false);
  const [confirmCancel, setConfirmCancel] = useState(false);

  // Debounce candidate search
  useEffect(() => {
    const t = window.setTimeout(() => setDebouncedSearch(candSearch), 250);
    return () => window.clearTimeout(t);
  }, [candSearch]);

  const loadOverview = useCallback(async (forceRefresh = false) => {
    if (forceRefresh) {
      setRefreshing(true);
    }
    try {
      const ov = await api.getStorageOverview(forceRefresh);
      setOverview(ov);
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur chargement du stockage');
    } finally {
      setLoading(false);
      setRefreshing(false);
    }
  }, []);

  const loadCandidates = useCallback(async () => {
    setLoadingCandidates(true);
    try {
      const res = await api.getStorageCandidates({
        system: candSystem,
        status: candStatus,
        kind: candKind,
        reason: candReason,
        include_deflate_recompress: includeDeflate,
        include_arcade_recompress: includeArcade,
        include_vita_vpk: includeVitaVpk,
        search: debouncedSearch,
      });
      setCandidatesData(res);
      // Prune selection to only still-present optimizable keys
      const validOptimizable = new Set(
        res.candidates.filter((c) => c.status === 'optimizable').map((c) => c.item_key)
      );
      setSelectedKeys((prev) => {
        const next = new Set<string>();
        prev.forEach((k) => {
          if (validOptimizable.has(k)) next.add(k);
        });
        return next;
      });
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur chargement des candidats');
    } finally {
      setLoadingCandidates(false);
    }
  }, [
    candSystem,
    candStatus,
    candKind,
    candReason,
    includeDeflate,
    includeArcade,
    includeVitaVpk,
    debouncedSearch,
  ]);

  useEffect(() => {
    loadOverview(false);
    api
      .getCompressionStatus()
      .then(onBatchStateChange)
      .catch(() => {});
  }, [loadOverview, onBatchStateChange]);

  useEffect(() => {
    if (subTab === 'compressor') {
      loadCandidates();
    }
  }, [subTab, loadCandidates]);

  const isRunning = batchState?.status === 'running';
  const isPaused = batchState?.status === 'paused';
  const isBatchActive = isRunning || isPaused;

  // Refresh storage overview periodically while compression is running
  useEffect(() => {
    if (!isBatchActive) return;
    const t = window.setInterval(() => {
      loadOverview(false);
    }, 6000);
    return () => window.clearInterval(t);
  }, [isBatchActive, loadOverview]);

  // Refresh overview + candidates when a batch completes or is cancelled
  const prevBatchStatus = useRef<string | undefined>(undefined);
  useEffect(() => {
    const st = batchState?.status;
    if (
      prevBatchStatus.current &&
      (prevBatchStatus.current === 'running' || prevBatchStatus.current === 'paused') &&
      (st === 'completed' || st === 'cancelled')
    ) {
      loadOverview(true);
      if (subTab === 'compressor') {
        loadCandidates();
      }
      onLibraryChanged();
      setConfirmCancel(false);
    }
    prevBatchStatus.current = st;
  }, [batchState?.status, loadOverview, loadCandidates, subTab, onLibraryChanged]);

  // Auto-reset cancel confirmation after 5s
  useEffect(() => {
    if (!confirmCancel) return;
    const t = window.setTimeout(() => setConfirmCancel(false), 5000);
    return () => window.clearTimeout(t);
  }, [confirmCancel]);

  const handleAnalyze = async () => {
    if (!isAdmin) return;
    setAnalyzing(true);
    setErrorMsg(null);
    setBannerMsg(null);
    try {
      const res = await api.analyzeStorage({
        force_recheck: true,
        include_deflate_recompress: includeDeflate,
        include_arcade_recompress: includeArcade,
        include_vita_vpk: includeVitaVpk,
      });
      setBannerMsg(
        `Analyse terminée : ${res.analyzed_count} fichier${
          res.analyzed_count > 1 ? 's' : ''
        } inspecté${res.analyzed_count > 1 ? 's' : ''}, ${res.optimizable_count} optimisable${
          res.optimizable_count > 1 ? 's' : ''
        } (gain estimé : ${formatBytes(res.estimated_savings_bytes)}).`
      );
      await loadOverview(true);
      if (subTab === 'compressor') {
        await loadCandidates();
      }
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : "Erreur lors de l'analyse");
    } finally {
      setAnalyzing(false);
    }
  };

  const handlePurgeStaging = async () => {
    if (!isAdmin) return;
    setPurgingStaging(true);
    setErrorMsg(null);
    setBannerMsg(null);
    try {
      const report = await api.cleanupStaging();
      setBannerMsg(
        `Zone tampon purgée : ${formatBytes(report.freed_bytes)} libérés (${
          report.cleaned_jobs + report.removed_orphan_dirs
        } élément${report.cleaned_jobs + report.removed_orphan_dirs > 1 ? 's' : ''} nettoyé${
          report.cleaned_jobs + report.removed_orphan_dirs > 1 ? 's' : ''
        }).`
      );
      await loadOverview(true);
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur lors de la purge de la zone tampon');
    } finally {
      setPurgingStaging(false);
    }
  };

  const handleStartCompression = async (payloadOverride?: {
    system_id?: string | null;
    item_keys?: string[];
  }) => {
    if (!isAdmin || isBatchActive) return;
    setLaunching(true);
    setErrorMsg(null);
    setBannerMsg(null);
    try {
      const res = await api.startCompressionBatch({
        system_id: payloadOverride?.system_id ?? (candSystem === 'all' ? null : candSystem),
        item_keys: payloadOverride
          ? payloadOverride.item_keys
          : selectedKeys.size > 0
          ? Array.from(selectedKeys)
          : undefined,
        cpu_profile: cpuProfile,
        include_deflate_recompress: includeDeflate,
        include_arcade_recompress: includeArcade,
        include_vita_vpk: includeVitaVpk,
        rvz_max_compression: rvzMaxCompression,
        min_savings_pct: Number.isFinite(minSavingsPct) ? Math.max(0, minSavingsPct) : 1,
        allow_format_conversion_even_if_small_gain: true,
      });
      if (res.state) {
        onBatchStateChange(res.state);
      }
      if (res.queued === 0) {
        setBannerMsg(res.message || 'Aucun fichier optimisable correspondant à lancer.');
      } else {
        setBannerMsg(
          `Compression intelligente lancée pour ${res.queued} fichier${
            res.queued > 1 ? 's' : ''
          } !`
        );
        setFeedTab('live');
      }
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Impossible de lancer la compression');
    } finally {
      setLaunching(false);
    }
  };

  const handlePauseToggle = async () => {
    if (!isAdmin) return;
    setActionBusy(true);
    try {
      const next = await api.togglePauseCompression();
      onBatchStateChange(next);
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur pause/reprise');
    } finally {
      setActionBusy(false);
    }
  };

  const handleCancelBatch = async () => {
    if (!isAdmin) return;
    if (!confirmCancel) {
      setConfirmCancel(true);
      return;
    }
    setActionBusy(true);
    setConfirmCancel(false);
    try {
      const next = await api.cancelCompressionBatch();
      onBatchStateChange(next);
      await loadOverview(true);
      onLibraryChanged();
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : "Erreur lors de l'arrêt");
    } finally {
      setActionBusy(false);
    }
  };

  const handleRetryErrors = async () => {
    if (!isAdmin) return;
    setLaunching(true);
    setErrorMsg(null);
    setBannerMsg(null);
    try {
      const res = await api.retryCompressionErrors();
      if (res.state) {
        onBatchStateChange(res.state);
      }
      setBannerMsg(
        res.queued > 0
          ? `Relance de ${res.queued} fichier${res.queued > 1 ? 's' : ''} en erreur.`
          : res.message || 'Aucune erreur à relancer.'
      );
      setFeedTab('live');
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur lors de la relance');
    } finally {
      setLaunching(false);
    }
  };

  const handleDismissBatch = async () => {
    if (!isAdmin) return;
    setActionBusy(true);
    try {
      const next = await api.dismissCompressionBatch();
      onBatchStateChange(next);
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : 'Erreur fermeture du panneau');
    } finally {
      setActionBusy(false);
    }
  };

  const handleResumeInterrupted = async () => {
    if (!isAdmin || isBatchActive) return;
    setRecoveryBusy(true);
    setErrorMsg(null);
    setBannerMsg(null);
    try {
      const res = await api.resumeInterruptedCompression();
      if (res.state) {
        onBatchStateChange(res.state);
      } else {
        const refreshed = await api.getCompressionStatus();
        onBatchStateChange(refreshed);
      }
      if (res.queued > 0) {
        setBannerMsg(
          `Reprise du lot interrompu lancée pour ${res.queued} fichier${
            res.queued > 1 ? 's' : ''
          }.`
        );
        setFeedTab('live');
      } else {
        setBannerMsg(res.message || 'Aucun fichier interrompu à reprendre.');
      }
    } catch (e) {
      setErrorMsg(
        e instanceof Error ? e.message : 'Impossible de reprendre le lot interrompu'
      );
    } finally {
      setRecoveryBusy(false);
    }
  };

  const handleDismissRecovery = async () => {
    if (!isAdmin) return;
    setRecoveryBusy(true);
    setErrorMsg(null);
    try {
      const next = await api.dismissCompressionRecovery();
      onBatchStateChange(next);
    } catch (e) {
      setErrorMsg(
        e instanceof Error ? e.message : 'Erreur lors de la fermeture de la bannière'
      );
    } finally {
      setRecoveryBusy(false);
    }
  };

  const openCompressorForConsole = (systemId: string) => {
    setCandSystem(systemId);
    setCandStatus('optimizable');
    setCandKind('all');
    setCandReason('all');
    setCandSearch('');
    setSubTab('compressor');
  };

  // Sorted consoles for overview table
  const sortedConsoles = useMemo(() => {
    const list = [...(overview?.consoles ?? [])];
    const filtered = overviewConsoleFilter
      ? list.filter((c) => c.system_id === overviewConsoleFilter)
      : list;
    filtered.sort((a, b) => {
      let diff = 0;
      if (consoleSortKey === 'total_bytes') {
        diff = a.total_bytes - b.total_bytes;
      } else if (consoleSortKey === 'files_count') {
        diff = a.games_count + a.extras_count - (b.games_count + b.extras_count);
      } else {
        diff = a.estimated_savings_bytes - b.estimated_savings_bytes;
      }
      return consoleSortAsc ? diff : -diff;
    });
    return filtered;
  }, [overview?.consoles, overviewConsoleFilter, consoleSortKey, consoleSortAsc]);

  const filteredLargestFiles = useMemo(() => {
    const list = overview?.largest_files ?? [];
    if (!overviewConsoleFilter) return list;
    return list.filter((f) => f.system_id === overviewConsoleFilter);
  }, [overview?.largest_files, overviewConsoleFilter]);

  const toggleSort = (key: ConsoleSortKey) => {
    if (consoleSortKey === key) {
      setConsoleSortAsc((prev) => !prev);
    } else {
      setConsoleSortKey(key);
      setConsoleSortAsc(false);
    }
  };

  // Selection summary for compressor tab
  const optimizableCandidates = useMemo(
    () => (candidatesData?.candidates ?? []).filter((c) => c.status === 'optimizable'),
    [candidatesData?.candidates]
  );

  const selectedSummary = useMemo(() => {
    const items = (candidatesData?.candidates ?? []).filter((c) => selectedKeys.has(c.item_key));
    let totalSource = 0;
    let totalEstimatedSavings = 0;
    let maxTempRequired = 0;
    for (const item of items) {
      totalSource += item.source_size;
      totalEstimatedSavings += item.estimated_savings_bytes;
      if (item.temp_space_required_bytes > maxTempRequired) {
        maxTempRequired = item.temp_space_required_bytes;
      }
    }
    return {
      count: items.length,
      totalSource,
      totalEstimatedSavings,
      maxTempRequired,
    };
  }, [candidatesData?.candidates, selectedKeys]);

  const toggleCandidate = (itemKey: string) => {
    setSelectedKeys((prev) => {
      const next = new Set(prev);
      if (next.has(itemKey)) {
        next.delete(itemKey);
      } else {
        next.add(itemKey);
      }
      return next;
    });
  };

  const selectAllOptimizable = () => {
    setSelectedKeys(new Set(optimizableCandidates.map((c) => c.item_key)));
  };

  const selectNone = () => {
    setSelectedKeys(new Set());
  };

  if (loading && !overview) {
    return (
      <div className="py-24 flex flex-col items-center justify-center gap-3 text-slate-400">
        <Loader2 className="w-8 h-8 animate-spin text-emerald-400" />
        <span className="text-sm">Analyse des volumes et de la bibliothèque...</span>
      </div>
    );
  }

  const tools = overview?.tools;
  const totals = overview?.totals;
  const romsVol = overview?.roms_volume;
  const dataVol = overview?.data_volume;
  const dataBd = overview?.data_breakdown;
  const totalConsolesBytes = (overview?.consoles ?? []).reduce(
    (acc, c) => acc + Math.max(0, c.total_bytes),
    0
  );

  const batchProgressPct =
    batchState && batchState.total > 0
      ? Math.min(100, Math.round((batchState.processed / batchState.total) * 100))
      : 0;
  const currentItemPct = batchState?.current_item
    ? Math.max(0, Math.min(100, Math.round(batchState.current_item.progress_pct)))
    : 0;

  const availableRomsBytes = romsVol?.available_bytes ?? 0;
  const hasEnoughTempSpace =
    selectedSummary.count === 0 ||
    !romsVol?.exists ||
    selectedSummary.maxTempRequired <= availableRomsBytes;

  return (
    <div className="space-y-6 pb-12">
      {/* 1. Hero Header, Quick Actions & Tool Status Pills */}
      <div className="relative overflow-hidden rounded-3xl glass-card p-6 sm:p-8 border border-white/10">
        <div className="pointer-events-none absolute -top-28 -right-20 w-96 h-96 rounded-full bg-emerald-500/18 blur-[110px]" />
        <div className="pointer-events-none absolute -bottom-24 left-1/4 w-80 h-80 rounded-full bg-violet-600/20 blur-[100px]" />

        <div className="relative z-10 flex flex-col xl:flex-row xl:items-start justify-between gap-6">
          <div className="space-y-3">
            <div className="flex flex-wrap items-center gap-2">
              <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-gradient-to-r from-emerald-500/20 to-cyan-500/20 border border-emerald-400/30 text-emerald-200 text-xs font-semibold">
                <HardDrive className="w-3.5 h-3.5 text-emerald-300" />
                Optimisation Sans Perte ES-DE
              </div>
              {!isAdmin && (
                <div className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-slate-800/80 border border-white/10 text-slate-300 text-[11px] font-medium">
                  <Lock className="w-3 h-3 text-amber-400" />
                  Actions réservées aux administrateurs
                </div>
              )}
            </div>

            <h1 className="text-2xl sm:text-3xl font-bold text-white tracking-tight">
              Stockage &amp; Compression intelligente
            </h1>
            <p className="text-sm text-slate-400 max-w-2xl">
              Surveillez l&apos;espace de vos disques en temps réel et convertissez automatiquement
              vos ROMs vers le meilleur format sans perte par console (
              <span className="text-cyan-300 font-medium">.chd</span>,{' '}
              <span className="text-violet-300 font-medium">.rvz</span>,{' '}
              <span className="text-emerald-300 font-medium">.zip Ultra</span>,{' '}
              <span className="text-amber-300 font-medium">.7z LZMA2</span>) avec vérification
              d&apos;intégrité atomique.
            </p>

            {/* CLI Tools Status Pills */}
            {tools && (
              <div className="flex flex-wrap items-center gap-2 pt-1">
                <ToolPill
                  name="7zz"
                  status={tools.sevenzip.available ? 'ok' : 'missing'}
                  detail={tools.sevenzip.available ? 'Prêt (ZIP / 7z)' : 'Non installé'}
                  tooltip={tools.sevenzip.version || tools.sevenzip.binary_path || undefined}
                />
                <ToolPill
                  name="chdman"
                  status={
                    !tools.chdman.available
                      ? 'missing'
                      : tools.chdman.supports_createdvd
                      ? 'ok'
                      : 'warn'
                  }
                  detail={
                    !tools.chdman.available
                      ? 'Non installé'
                      : tools.chdman.supports_createdvd
                      ? 'CD+DVD'
                      : 'CD seul'
                  }
                  tooltip={tools.chdman.version || tools.chdman.binary_path || undefined}
                />
                <ToolPill
                  name="dolphin-tool"
                  status={tools.dolphin_tool.available ? 'ok' : 'missing'}
                  detail={tools.dolphin_tool.available ? 'Prêt (RVZ)' : 'Non installé'}
                  tooltip={tools.dolphin_tool.version || tools.dolphin_tool.binary_path || undefined}
                />
                <ToolPill
                  name="nsz"
                  status={
                    tools.nsz.ready
                      ? 'ok'
                      : tools.nsz.available || tools.nsz.prod_keys_present
                      ? 'warn'
                      : 'missing'
                  }
                  detail={
                    tools.nsz.ready
                      ? 'Prêt • prod.keys OK'
                      : tools.nsz.available && !tools.nsz.prod_keys_present
                      ? 'prod.keys manquant'
                      : !tools.nsz.available && tools.nsz.prod_keys_present
                      ? 'Binaire absent (prod.keys OK)'
                      : 'Optionnel (repli .7z)'
                  }
                  tooltip={
                    tools.nsz.version ||
                    'Placez prod.keys dans /data/keys/prod.keys pour compresser les jeux Switch en .nsz/.xcz'
                  }
                />
              </div>
            )}
          </div>

          {/* Header Quick Actions */}
          <div className="flex flex-wrap items-center gap-2.5 shrink-0">
            <button
              type="button"
              onClick={() => {
                loadOverview(true);
                if (subTab === 'compressor') {
                  loadCandidates();
                }
              }}
              disabled={refreshing}
              className="px-3.5 py-2.5 rounded-xl bg-white/5 hover:bg-white/10 border border-white/12 text-xs font-semibold text-slate-200 flex items-center gap-2 transition cursor-pointer disabled:opacity-50"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${refreshing ? 'animate-spin' : ''}`} />
              Actualiser
            </button>

            {isAdmin && (
              <button
                type="button"
                onClick={handleAnalyze}
                disabled={analyzing || isBatchActive}
                className="px-4 py-2.5 rounded-xl bg-gradient-to-r from-emerald-600 via-teal-600 to-cyan-600 hover:from-emerald-500 hover:via-teal-500 hover:to-cyan-500 text-white text-xs font-semibold shadow-lg shadow-emerald-600/20 flex items-center gap-2 transition cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
              >
                {analyzing ? (
                  <Loader2 className="w-4 h-4 animate-spin" />
                ) : (
                  <Sparkles className="w-4 h-4" />
                )}
                {analyzing ? 'Analyse en cours...' : 'Analyser la bibliothèque'}
              </button>
            )}
          </div>
        </div>
      </div>

      {/* Feedback Banners */}
      {bannerMsg && (
        <div className="px-4 py-3 rounded-2xl bg-emerald-500/10 border border-emerald-500/30 text-emerald-200 text-sm flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
            <span>{bannerMsg}</span>
          </div>
          <button
            type="button"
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
            type="button"
            onClick={() => setErrorMsg(null)}
            className="text-xs text-rose-300/70 hover:text-white cursor-pointer"
          >
            Fermer
          </button>
        </div>
      )}

      {/* Crash / Interrupted Batch Recovery Banner */}
      {batchState?.recovery?.has_interrupted_batch && (
        <div className="relative overflow-hidden rounded-3xl bg-amber-500/10 border border-amber-500/40 p-5 sm:p-6 space-y-3">
          <div className="flex flex-col lg:flex-row lg:items-start justify-between gap-4">
            <div className="flex items-start gap-3.5">
              <div className="w-10 h-10 rounded-2xl bg-amber-500/20 border border-amber-400/40 flex items-center justify-center text-amber-300 shrink-0 mt-0.5">
                <ShieldCheck className="w-5 h-5" />
              </div>
              <div className="space-y-1.5">
                <div className="flex flex-wrap items-center gap-2">
                  <h2 className="text-sm sm:text-base font-bold text-amber-100">
                    Lot de compression interrompu récupéré après redémarrage
                  </h2>
                  <span className="px-2 py-0.5 rounded-full bg-amber-500/20 border border-amber-400/35 text-amber-200 text-[11px] font-mono font-bold">
                    {batchState.recovery.interrupted_count} fichier
                    {batchState.recovery.interrupted_count > 1 ? 's' : ''} en attente
                  </span>
                </div>
                <p className="text-xs text-amber-100/85 leading-relaxed">
                  Un arrêt brutal du conteneur a interrompu le lot précédent.{' '}
                  <strong className="text-emerald-300">
                    Tous vos fichiers originaux ont été vérifiés intacts
                  </strong>
                  {batchState.recovery.restored_backups > 0 && (
                    <>
                      {' '}
                      ({batchState.recovery.restored_backups} sauvegarde
                      {batchState.recovery.restored_backups > 1 ? 's' : ''} atomique
                      {batchState.recovery.restored_backups > 1 ? 's' : ''} restaurée
                      {batchState.recovery.restored_backups > 1 ? 's' : ''})
                    </>
                  )}
                  {batchState.recovery.freed_temp_bytes > 0 && (
                    <>
                      {' '}
                      et{' '}
                      <strong className="font-mono text-white">
                        {formatBytes(batchState.recovery.freed_temp_bytes)}
                      </strong>{' '}
                      de fichiers temporaires ont été nettoyés.
                    </>
                  )}
                </p>
                {batchState.recovery.items_preview.length > 0 && (
                  <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                    {batchState.recovery.items_preview.map((title, i) => (
                      <span
                        key={`${title}-${i}`}
                        className="px-2 py-0.5 rounded-md bg-slate-950/60 border border-amber-500/25 text-[11px] text-amber-100/90 truncate max-w-[220px]"
                      >
                        {title}
                      </span>
                    ))}
                    {batchState.recovery.interrupted_count >
                      batchState.recovery.items_preview.length && (
                      <span className="text-[11px] text-amber-200/75">
                        +
                        {batchState.recovery.interrupted_count -
                          batchState.recovery.items_preview.length}{' '}
                        autre
                        {batchState.recovery.interrupted_count -
                          batchState.recovery.items_preview.length >
                        1
                          ? 's'
                          : ''}
                      </span>
                    )}
                  </div>
                )}
              </div>
            </div>

            {isAdmin && (
              <div className="flex flex-wrap items-center gap-2 shrink-0">
                <button
                  type="button"
                  onClick={handleResumeInterrupted}
                  disabled={recoveryBusy || isBatchActive}
                  className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 text-xs font-bold shadow-lg shadow-amber-500/20 flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
                >
                  {recoveryBusy ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <RotateCcw className="w-3.5 h-3.5" />
                  )}
                  Reprendre le lot interrompu
                </button>
                <button
                  type="button"
                  onClick={handleDismissRecovery}
                  disabled={recoveryBusy}
                  className="px-3.5 py-2 rounded-xl bg-white/8 hover:bg-white/15 border border-white/15 text-amber-100 text-xs font-semibold transition cursor-pointer disabled:opacity-50"
                >
                  Ignorer
                </button>
              </div>
            )}
          </div>
        </div>
      )}

      {/* 2. Disk Volume Cards (/roms and /data) */}
      {overview && romsVol && dataVol && dataBd && totals && (
        <>
          {overview.same_filesystem ? (
            <UnifiedVolumeCard
              romsVolume={romsVol}
              dataVolume={dataVol}
              totals={totals}
              dataBreakdown={dataBd}
              isAdmin={isAdmin}
              purgingStaging={purgingStaging}
              onPurgeStaging={handlePurgeStaging}
            />
          ) : (
            <div className="grid grid-cols-1 lg:grid-cols-2 gap-5">
              <RomsVolumeCard volume={romsVol} totals={totals} />
              <DataVolumeCard
                volume={dataVol}
                breakdown={dataBd}
                isAdmin={isAdmin}
                purgingStaging={purgingStaging}
                onPurgeStaging={handlePurgeStaging}
              />
            </div>
          )}

          {/* 4 Compact KPIs */}
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-4">
            <StorageKpi
              icon={<HardDrive className="w-4 h-4 text-violet-400" />}
              label="Espace ROMs total"
              value={formatBytes(totals.total_roms_bytes)}
              sub={`${totals.games_count} jeu${totals.games_count > 1 ? 'x' : ''}${
                totals.extras_count > 0
                  ? ` + ${totals.extras_count} extra${totals.extras_count > 1 ? 's' : ''}`
                  : ''
              }`}
              accentClass="text-white"
            />
            <StorageKpi
              icon={<Sparkles className="w-4 h-4 text-emerald-400" />}
              label="Gain potentiel estimé"
              value={
                totals.estimated_savings_bytes > 0
                  ? `−${formatBytes(totals.estimated_savings_bytes)}`
                  : '0 o'
              }
              sub={
                totals.total_roms_bytes > 0 && totals.estimated_savings_bytes > 0
                  ? `~${Math.round(
                      (totals.estimated_savings_bytes / totals.total_roms_bytes) * 100
                    )} % récupérable`
                  : 'Bibliothèque optimisée'
              }
              accentClass="text-emerald-300"
            />
            <StorageKpi
              icon={<CheckCircle2 className="w-4 h-4 text-cyan-400" />}
              label="Déjà économisé"
              value={
                totals.already_saved_bytes > 0
                  ? `−${formatBytes(totals.already_saved_bytes)}`
                  : '0 o'
              }
              sub="Cumul des compressions RomVault"
              accentClass="text-cyan-300"
            />
            <StorageKpi
              icon={<FileArchive className="w-4 h-4 text-amber-400" />}
              label="Fichiers optimisables"
              value={String(totals.optimizable_count)}
              sub={
                totals.optimizable_bytes > 0
                  ? `${formatBytes(totals.optimizable_bytes)} à traiter`
                  : 'Aucun candidat en attente'
              }
              accentClass="text-amber-300"
            />
          </div>
        </>
      )}

      {/* 3. Live Compression Progress Panel (shown whenever batch.status !== 'idle') */}
      {batchState && batchState.status !== 'idle' && (
        <div
          className={`relative overflow-hidden rounded-3xl glass-card p-6 border transition-all space-y-5 ${
            isRunning
              ? 'border-emerald-500/45 shadow-[0_0_40px_rgba(16,185,129,0.16)]'
              : isPaused
              ? 'border-amber-500/40'
              : batchState.status === 'completed'
              ? 'border-cyan-500/35'
              : 'border-white/15'
          }`}
        >
          {/* Header & Controls */}
          <div className="flex flex-col lg:flex-row lg:items-center justify-between gap-4">
            <div className="flex items-center gap-3">
              <div
                className={`w-11 h-11 rounded-2xl flex items-center justify-center shrink-0 ${
                  isRunning
                    ? 'bg-emerald-500/20 border border-emerald-500/40 text-emerald-300'
                    : isPaused
                    ? 'bg-amber-500/20 border border-amber-500/40 text-amber-300'
                    : batchState.status === 'completed'
                    ? 'bg-cyan-500/20 border border-cyan-500/40 text-cyan-300'
                    : 'bg-slate-800 border border-white/10 text-slate-300'
                }`}
              >
                {isRunning ? (
                  <Loader2 className="w-5 h-5 animate-spin" />
                ) : isPaused ? (
                  <Pause className="w-5 h-5" />
                ) : batchState.status === 'completed' ? (
                  <CheckCircle2 className="w-5 h-5" />
                ) : (
                  <Square className="w-5 h-5" />
                )}
              </div>
              <div>
                <div className="flex flex-wrap items-center gap-2">
                  <h2 className="text-base font-bold text-white">
                    {isRunning
                      ? 'Compression intelligente en cours...'
                      : isPaused
                      ? 'Compression en pause'
                      : batchState.status === 'completed'
                      ? 'Compression terminée'
                      : 'Compression arrêtée'}
                  </h2>
                  {batchState.system_filter && (
                    <span className="px-2 py-0.5 rounded-md bg-white/8 text-[11px] font-mono uppercase text-cyan-300">
                      {batchState.system_filter}
                    </span>
                  )}
                  {batchState.cpu_profile && (
                    <span
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-violet-500/15 border border-violet-500/30 text-[11px] text-violet-200 font-medium"
                      title="Profil CPU/I/O actif pour protéger la réactivité du NAS"
                    >
                      <Cpu className="w-3 h-3 text-violet-300" />
                      {cpuProfileLabel(batchState.cpu_profile)}
                      {batchState.max_threads ? ` (${batchState.max_threads} thr.)` : ''}
                    </span>
                  )}
                  {batchState.total_saved_bytes > 0 && (
                    <span className="px-2.5 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 text-xs font-mono font-bold">
                      −{formatBytes(batchState.total_saved_bytes)} libérés
                    </span>
                  )}
                </div>
                <p className="text-xs text-slate-400 mt-0.5">
                  {batchState.processed} / {batchState.total} fichier
                  {batchState.total > 1 ? 's' : ''} ({batchProgressPct}%)
                  {batchState.total_source_bytes > 0 && (
                    <>
                      {' '}
                      • {formatBytes(batchState.processed_source_bytes)} /{' '}
                      {formatBytes(batchState.total_source_bytes)}
                    </>
                  )}
                  {isBatchActive && batchState.eta_seconds != null && batchState.eta_seconds > 0 && (
                    <>
                      {' '}
                      • ETA :{' '}
                      <strong className="text-slate-200">
                        {formatDuration(batchState.eta_seconds)}
                      </strong>
                    </>
                  )}
                </p>
              </div>
            </div>

            {/* Admin Controls */}
            {isAdmin ? (
              <div className="flex flex-wrap items-center gap-2">
                {isBatchActive ? (
                  <>
                    <button
                      type="button"
                      onClick={handlePauseToggle}
                      disabled={actionBusy}
                      className="px-3.5 py-2 rounded-xl bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/35 text-amber-200 text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50"
                    >
                      {isPaused ? (
                        <Play className="w-3.5 h-3.5" />
                      ) : (
                        <Pause className="w-3.5 h-3.5" />
                      )}
                      {isPaused ? 'Reprendre' : 'Pause'}
                    </button>
                    <button
                      type="button"
                      onClick={handleCancelBatch}
                      disabled={actionBusy}
                      className={`px-3.5 py-2 rounded-xl border text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50 ${
                        confirmCancel
                          ? 'bg-rose-600 hover:bg-rose-500 border-rose-400 text-white shadow-lg shadow-rose-600/30'
                          : 'bg-rose-500/15 hover:bg-rose-500/25 border-rose-500/35 text-rose-200'
                      }`}
                    >
                      <Square className="w-3.5 h-3.5" />
                      {confirmCancel ? "Confirmer l'arrêt" : 'Arrêter'}
                    </button>
                    {confirmCancel && (
                      <button
                        type="button"
                        onClick={() => setConfirmCancel(false)}
                        className="p-2 rounded-xl bg-white/5 hover:bg-white/10 text-slate-400 hover:text-white transition cursor-pointer"
                        title="Ne pas arrêter"
                      >
                        <X className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </>
                ) : (
                  <>
                    {batchState.failed > 0 && (
                      <button
                        type="button"
                        onClick={handleRetryErrors}
                        disabled={launching}
                        className="px-3.5 py-2 rounded-xl bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/35 text-amber-200 text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50"
                      >
                        <RotateCcw className="w-3.5 h-3.5" />
                        Relancer les erreurs ({batchState.failed})
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={handleDismissBatch}
                      disabled={actionBusy}
                      className="px-3 py-2 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-300 text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer"
                    >
                      <X className="w-3.5 h-3.5" />
                      Fermer
                    </button>
                  </>
                )}
              </div>
            ) : (
              <span className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-slate-900/80 border border-white/10 text-[11px] text-slate-400">
                <Lock className="w-3 h-3 text-amber-400" />
                Contrôle réservé aux administrateurs
              </span>
            )}
          </div>

          {/* Double Progress Bar */}
          <div className="space-y-3">
            {/* Bar 1: Global batch progress */}
            <div className="space-y-1.5">
              <div className="flex items-center justify-between text-xs">
                <span className="text-slate-300 font-medium">Progression globale du lot</span>
                <span className="font-mono font-bold text-white">{batchProgressPct}%</span>
              </div>
              <div className="h-3 rounded-full bg-slate-950/90 border border-white/10 overflow-hidden">
                <div
                  className={`h-full rounded-full transition-all duration-500 ${
                    isPaused
                      ? 'bg-amber-500'
                      : batchState.status === 'completed'
                      ? 'bg-gradient-to-r from-emerald-500 to-teal-400'
                      : 'bg-gradient-to-r from-emerald-500 via-cyan-400 to-violet-500 progress-shimmer'
                  }`}
                  style={{ width: `${batchProgressPct}%` }}
                />
              </div>
            </div>

            {/* Bar 2: Current file progress */}
            {batchState.current_item && (
              <div className="p-3.5 rounded-2xl bg-slate-950/65 border border-white/10 space-y-2">
                <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2 text-[11px]">
                      <span className="px-1.5 py-0.5 rounded bg-cyan-500/15 border border-cyan-500/30 font-mono uppercase text-cyan-300 font-semibold">
                        {batchState.current_item.system_id}
                      </span>
                      <span className="text-emerald-300 font-semibold">
                        {stageLabelFr(batchState.current_item.stage)}
                      </span>
                      <span className="text-slate-500">•</span>
                      <span className="font-mono text-slate-300">
                        {formatBytes(batchState.current_item.source_size)} →{' '}
                        <span className="text-cyan-300">
                          {batchState.current_item.target_format}
                        </span>
                      </span>
                    </div>
                    <div className="text-sm font-semibold text-white truncate mt-1">
                      {batchState.current_item.title}
                    </div>
                    <div className="text-[11px] font-mono text-slate-400 truncate">
                      {batchState.current_item.filename}
                    </div>
                  </div>
                  <div className="text-lg font-mono font-bold text-emerald-300 shrink-0">
                    {currentItemPct}%
                  </div>
                </div>
                <div className="h-2 rounded-full bg-slate-900 border border-white/5 overflow-hidden">
                  <div
                    className="h-full rounded-full bg-gradient-to-r from-cyan-500 to-emerald-400 transition-all duration-300"
                    style={{ width: `${currentItemPct}%` }}
                  />
                </div>
              </div>
            )}
          </div>

          {/* Counters + Compact Live Feed / Errors Tabs */}
          <div className="space-y-3 pt-1 border-t border-white/8">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-1.5 bg-slate-950/70 border border-white/10 rounded-xl p-1">
                <button
                  type="button"
                  onClick={() => setFeedTab('live')}
                  className={`px-3 py-1.5 rounded-lg text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer ${
                    feedTab === 'live'
                      ? 'bg-emerald-600 text-white shadow'
                      : 'text-slate-400 hover:text-white'
                  }`}
                >
                  <Zap className="w-3.5 h-3.5" />
                  Flux en direct ({batchState.recent_items.length})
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
                  Erreurs ({batchState.errors.length})
                </button>
              </div>

              <div className="flex flex-wrap items-center gap-2 text-xs font-semibold">
                <span className="px-2.5 py-1 rounded-lg bg-emerald-500/15 border border-emerald-500/30 text-emerald-300 flex items-center gap-1.5">
                  <CheckCircle2 className="w-3.5 h-3.5" />
                  {batchState.succeeded} optimisé{batchState.succeeded > 1 ? 's' : ''}
                </span>
                <span className="px-2.5 py-1 rounded-lg bg-amber-500/15 border border-amber-500/30 text-amber-300 flex items-center gap-1.5">
                  <SkipForward className="w-3.5 h-3.5" />
                  {batchState.skipped} ignoré{batchState.skipped > 1 ? 's' : ''}
                </span>
                <span className="px-2.5 py-1 rounded-lg bg-rose-500/15 border border-rose-500/30 text-rose-300 flex items-center gap-1.5">
                  <XCircle className="w-3.5 h-3.5" />
                  {batchState.failed} erreur{batchState.failed > 1 ? 's' : ''}
                </span>
              </div>
            </div>

            <div className="space-y-1.5 max-h-[240px] overflow-y-auto pr-1">
              {feedTab === 'live' ? (
                batchState.recent_items.length > 0 ? (
                  batchState.recent_items.map((item, idx) => (
                    <div
                      key={`${item.item_key}-${item.timestamp}-${idx}`}
                      className="px-3 py-2 rounded-xl bg-slate-950/60 border border-white/8 flex flex-col sm:flex-row sm:items-center justify-between gap-2 text-xs"
                    >
                      <div className="flex items-center gap-2.5 min-w-0">
                        {item.status === 'ok' ? (
                          <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
                        ) : item.status === 'skipped_no_gain' ? (
                          <SkipForward className="w-4 h-4 text-amber-400 shrink-0" />
                        ) : (
                          <XCircle className="w-4 h-4 text-rose-400 shrink-0" />
                        )}
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            <button
                              type="button"
                              onClick={() => onOpenGame(item.game_id)}
                              className="font-semibold text-white hover:text-cyan-300 truncate transition cursor-pointer"
                            >
                              {item.title}
                            </button>
                            <span className="text-[10px] font-mono uppercase text-slate-400 shrink-0">
                              {item.system_id}
                            </span>
                          </div>
                          <div className="text-[11px] text-slate-400 truncate">
                            {item.new_filename && item.new_filename !== item.old_filename ? (
                              <span className="font-mono">
                                {item.old_filename} →{' '}
                                <span className="text-cyan-300">{item.new_filename}</span>
                              </span>
                            ) : (
                              item.message
                            )}
                          </div>
                        </div>
                      </div>
                      <div className="flex items-center gap-2 shrink-0 font-mono text-[11px]">
                        <span className="text-slate-400">{formatBytes(item.source_size)}</span>
                        {item.new_size != null && (
                          <>
                            <ArrowRight className="w-3 h-3 text-slate-500" />
                            <span className="text-white">{formatBytes(item.new_size)}</span>
                          </>
                        )}
                        {item.saved_bytes > 0 && (
                          <span className="px-2 py-0.5 rounded bg-emerald-500/15 border border-emerald-500/30 text-emerald-300 font-bold">
                            −{formatBytes(item.saved_bytes)}
                          </span>
                        )}
                      </div>
                    </div>
                  ))
                ) : (
                  <div className="py-6 text-center text-xs text-slate-500">
                    En attente du premier fichier terminé...
                  </div>
                )
              ) : batchState.errors.length > 0 ? (
                batchState.errors.map((err, idx) => {
                  const catBadge = errorCategoryBadge(err.error_category);
                  return (
                    <div
                      key={`${err.item_key}-${err.timestamp}-${idx}`}
                      className="px-3 py-2.5 rounded-xl bg-rose-950/25 border border-rose-500/25 flex flex-col sm:flex-row sm:items-center justify-between gap-2 text-xs"
                    >
                      <div className="min-w-0">
                        <div className="flex flex-wrap items-center gap-2">
                          <XCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
                          <button
                            type="button"
                            onClick={() => onOpenGame(err.game_id)}
                            className="font-semibold text-white hover:text-rose-200 truncate transition cursor-pointer"
                          >
                            {err.title}
                          </button>
                          <span className="text-[10px] font-mono uppercase text-slate-400">
                            {err.system_id}
                          </span>
                          <span
                            className={`px-2 py-0.5 rounded-md border text-[10px] font-semibold ${catBadge.className}`}
                          >
                            {catBadge.label}
                          </span>
                        </div>
                        <div className="text-[11px] text-rose-300/90 mt-0.5 break-words">
                          {err.message}
                        </div>
                      </div>
                      <span className="text-[11px] font-mono text-slate-400 shrink-0">
                        {err.old_filename}
                      </span>
                    </div>
                  );
                })
              ) : (
                <div className="py-6 text-center text-xs text-slate-500">
                  Aucune erreur signalée sur ce lot.
                </div>
              )}
            </div>
          </div>
        </div>
      )}

      {/* 4. Internal Sub-Navigation */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="inline-flex items-center gap-1.5 p-1.5 rounded-2xl bg-slate-950/75 border border-white/10">
          <button
            type="button"
            onClick={() => setSubTab('overview')}
            className={`px-4 py-2 rounded-xl text-xs sm:text-sm font-semibold flex items-center gap-2 transition cursor-pointer ${
              subTab === 'overview'
                ? 'bg-violet-600/30 text-white border border-violet-500/40 shadow'
                : 'text-slate-400 hover:text-white border border-transparent'
            }`}
          >
            <PieChart className="w-4 h-4" />
            Répartition &amp; Gros fichiers
          </button>
          <button
            type="button"
            onClick={() => setSubTab('compressor')}
            className={`px-4 py-2 rounded-xl text-xs sm:text-sm font-semibold flex items-center gap-2 transition cursor-pointer ${
              subTab === 'compressor'
                ? 'bg-emerald-600/25 text-white border border-emerald-500/40 shadow'
                : 'text-slate-400 hover:text-white border border-transparent'
            }`}
          >
            <FileArchive className="w-4 h-4" />
            Compresseur intelligent
            {totals && totals.optimizable_count > 0 && (
              <span className="px-2 py-0.5 rounded-full bg-emerald-500/20 border border-emerald-500/35 text-emerald-300 text-[10px] font-mono font-bold">
                {totals.optimizable_count}
              </span>
            )}
          </button>
        </div>

        {subTab === 'overview' && overviewConsoleFilter && (
          <div className="flex items-center gap-2">
            <span className="text-xs text-slate-400">
              Filtre console :{' '}
              <strong className="text-white uppercase font-mono">{overviewConsoleFilter}</strong>
            </span>
            <button
              type="button"
              onClick={() => openCompressorForConsole(overviewConsoleFilter)}
              className="px-2.5 py-1 rounded-lg bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/30 text-emerald-300 text-xs font-semibold transition cursor-pointer"
            >
              Ouvrir dans le compresseur
            </button>
            <button
              type="button"
              onClick={() => setOverviewConsoleFilter(null)}
              className="px-2.5 py-1 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-slate-300 text-xs flex items-center gap-1 transition cursor-pointer"
            >
              <X className="w-3 h-3" />
              Tout afficher
            </button>
          </div>
        )}
      </div>

      {/* ====================================================================
          SUB-VIEW A: Répartition & Gros fichiers
         ==================================================================== */}
      {subTab === 'overview' && overview && (
        <div className="space-y-6">
          {/* Proportional Stacked Multi-Color Console Bar + Interactive Legend */}
          <div className="glass-card rounded-3xl p-6 border border-white/10 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <h2 className="text-base font-bold text-white flex items-center gap-2">
                  <Layers className="w-4 h-4 text-violet-400" />
                  Répartition de l&apos;espace par console
                </h2>
                <p className="text-xs text-slate-400 mt-0.5">
                  Cliquez sur une console pour filtrer le tableau et les plus gros fichiers.
                </p>
              </div>
              <span className="text-xs font-mono text-slate-400">
                {overview.consoles.length} console{overview.consoles.length > 1 ? 's' : ''} •{' '}
                {formatBytes(totalConsolesBytes)}
              </span>
            </div>

            {overview.consoles.length > 0 && totalConsolesBytes > 0 ? (
              <>
                {/* Stacked bar */}
                <div className="relative">
                  <div className="h-5 rounded-xl bg-slate-950/90 border border-white/10 overflow-hidden flex">
                    {overview.consoles.map((c) => {
                      const pct = (c.total_bytes / totalConsolesBytes) * 100;
                      if (pct <= 0) return null;
                      const isSelected = overviewConsoleFilter === c.system_id;
                      const isDimmed =
                        (overviewConsoleFilter !== null && !isSelected) ||
                        (hoveredConsoleId !== null && hoveredConsoleId !== c.system_id);
                      return (
                        <button
                          key={c.system_id}
                          type="button"
                          onClick={() =>
                            setOverviewConsoleFilter((prev) =>
                              prev === c.system_id ? null : c.system_id
                            )
                          }
                          onMouseEnter={() => setHoveredConsoleId(c.system_id)}
                          onMouseLeave={() => setHoveredConsoleId(null)}
                          style={{
                            width: `${Math.max(pct, 0.5)}%`,
                            backgroundColor: c.accent_color,
                          }}
                          className={`h-full transition-opacity cursor-pointer border-r border-slate-950/60 last:border-r-0 ${
                            isDimmed ? 'opacity-35' : 'opacity-100'
                          }`}
                          title={`${c.name} — ${formatBytes(c.total_bytes)} (${pct.toFixed(1)} %)`}
                        />
                      );
                    })}
                  </div>

                  {/* Hover info line */}
                  {hoveredConsoleId &&
                    (() => {
                      const hc = overview.consoles.find((x) => x.system_id === hoveredConsoleId);
                      if (!hc) return null;
                      const pct = ((hc.total_bytes / totalConsolesBytes) * 100).toFixed(1);
                      return (
                        <div className="mt-2 text-xs text-slate-300 flex items-center gap-2">
                          <span
                            className="w-2.5 h-2.5 rounded-full inline-block shrink-0"
                            style={{ backgroundColor: hc.accent_color }}
                          />
                          <strong className="text-white">{hc.name}</strong>
                          <span className="font-mono text-slate-300">
                            {formatBytes(hc.total_bytes)} ({pct} %)
                          </span>
                          {hc.estimated_savings_bytes > 0 && (
                            <span className="text-emerald-300 font-mono">
                              • Gain estimé : −{formatBytes(hc.estimated_savings_bytes)}
                            </span>
                          )}
                        </div>
                      );
                    })()}
                </div>

                {/* Interactive Legend */}
                <div className="flex flex-wrap gap-2">
                  {overview.consoles.map((c) => {
                    const pct = ((c.total_bytes / totalConsolesBytes) * 100).toFixed(1);
                    const active = overviewConsoleFilter === c.system_id;
                    return (
                      <button
                        key={c.system_id}
                        type="button"
                        onClick={() =>
                          setOverviewConsoleFilter((prev) =>
                            prev === c.system_id ? null : c.system_id
                          )
                        }
                        onMouseEnter={() => setHoveredConsoleId(c.system_id)}
                        onMouseLeave={() => setHoveredConsoleId(null)}
                        className={`px-2.5 py-1.5 rounded-xl border text-xs flex items-center gap-2 transition cursor-pointer ${
                          active
                            ? 'bg-violet-600/25 border-violet-400/50 text-white shadow'
                            : 'bg-slate-950/60 border-white/8 hover:border-white/20 text-slate-300'
                        }`}
                      >
                        <span
                          className="w-2.5 h-2.5 rounded-full shrink-0"
                          style={{ backgroundColor: c.accent_color }}
                        />
                        <span className="font-semibold">{c.short_name || c.name}</span>
                        <span className="font-mono text-[11px] text-slate-400">
                          {formatBytes(c.total_bytes)} ({pct}%)
                        </span>
                      </button>
                    );
                  })}
                </div>
              </>
            ) : (
              <div className="py-8 text-center text-xs text-slate-500">
                Aucune ROM indexée dans la bibliothèque pour le moment.
              </div>
            )}
          </div>

          {/* Sortable Consoles Table */}
          <div className="glass-card rounded-3xl border border-white/10 overflow-hidden">
            <div className="px-6 py-4 border-b border-white/8 flex flex-wrap items-center justify-between gap-2">
              <h2 className="text-base font-bold text-white">Détail par console</h2>
              <span className="text-xs text-slate-400">
                Cliquez sur les en-têtes pour trier
              </span>
            </div>

            <div className="overflow-x-auto">
              <table className="w-full text-left border-collapse">
                <thead>
                  <tr className="border-b border-white/8 bg-slate-950/60 text-[11px] uppercase tracking-wider text-slate-400">
                    <th className="py-3 px-4 font-semibold">Console</th>
                    <th className="py-3 px-4 font-semibold">
                      <SortHeaderButton
                        label="Jeux de base"
                        active={consoleSortKey === 'files_count'}
                        asc={consoleSortAsc}
                        onClick={() => toggleSort('files_count')}
                      />
                    </th>
                    <th className="py-3 px-4 font-semibold">Updates &amp; DLC</th>
                    <th className="py-3 px-4 font-semibold">
                      <SortHeaderButton
                        label="Total"
                        active={consoleSortKey === 'total_bytes'}
                        asc={consoleSortAsc}
                        onClick={() => toggleSort('total_bytes')}
                      />
                    </th>
                    <th className="py-3 px-4 font-semibold">Format cible</th>
                    <th className="py-3 px-4 font-semibold">
                      <SortHeaderButton
                        label="À optimiser / Gain"
                        active={consoleSortKey === 'estimated_savings_bytes'}
                        asc={consoleSortAsc}
                        onClick={() => toggleSort('estimated_savings_bytes')}
                      />
                    </th>
                    <th className="py-3 px-4 font-semibold text-right">Action</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-white/6 text-xs">
                  {sortedConsoles.map((c: StorageConsoleBreakdown) => {
                    const strat = strategyBadge(c.strategy, c.target_format);
                    const extrasBytes = c.updates_bytes + c.dlcs_bytes;
                    return (
                      <tr
                        key={c.system_id}
                        className="hover:bg-white/[0.03] transition"
                      >
                        <td className="py-3 px-4">
                          <div className="flex items-center gap-3">
                            <div className="w-10 h-8 rounded-lg bg-slate-900/90 border border-white/10 p-1 flex items-center justify-center shrink-0">
                              <ConsoleArtwork
                                systemId={c.system_id}
                                accentColor={c.accent_color}
                                className="w-full h-full"
                              />
                            </div>
                            <div className="min-w-0">
                              <div className="font-bold text-white truncate">{c.name}</div>
                              <div className="text-[10px] font-mono uppercase text-slate-500">
                                {c.system_id}
                              </div>
                            </div>
                          </div>
                        </td>
                        <td className="py-3 px-4 font-mono text-slate-200 whitespace-nowrap">
                          <div>{formatBytes(c.base_bytes)}</div>
                          <div className="text-[10px] text-slate-500">
                            {c.games_count} jeu{c.games_count > 1 ? 'x' : ''}
                          </div>
                        </td>
                        <td className="py-3 px-4 font-mono text-slate-300 whitespace-nowrap">
                          {c.extras_count > 0 ? (
                            <>
                              <div>{formatBytes(extrasBytes)}</div>
                              <div className="text-[10px] text-slate-500">
                                {c.extras_count} fichier{c.extras_count > 1 ? 's' : ''}
                              </div>
                            </>
                          ) : (
                            <span className="text-slate-600">—</span>
                          )}
                        </td>
                        <td className="py-3 px-4 font-mono font-bold text-white whitespace-nowrap">
                          {formatBytes(c.total_bytes)}
                        </td>
                        <td className="py-3 px-4">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span
                              className={`px-2 py-0.5 rounded-md border text-[10px] font-semibold ${strat.className}`}
                            >
                              {strat.label}
                            </span>
                            {!c.playable_directly && c.strategy !== 'skip' && (
                              <span
                                className="px-1.5 py-0.5 rounded-md bg-amber-500/10 border border-amber-500/30 text-amber-300 text-[10px] font-medium"
                                title="Extraction nécessaire avant lancement sur émulateur"
                              >
                                Archivage
                              </span>
                            )}
                            {!c.tool_available && c.strategy !== 'skip' && (
                              <span
                                className="px-1.5 py-0.5 rounded-md bg-rose-500/15 border border-rose-500/30 text-rose-300 text-[10px] font-medium"
                                title={`Outil manquant : ${c.tool_name}`}
                              >
                                {c.tool_name} absent
                              </span>
                            )}
                          </div>
                        </td>
                        <td className="py-3 px-4 whitespace-nowrap">
                          {c.optimizable_count > 0 ? (
                            <div>
                              <div className="font-mono font-bold text-emerald-300">
                                −{formatBytes(c.estimated_savings_bytes)}
                              </div>
                              <div className="text-[10px] text-slate-400">
                                {c.optimizable_count} fichier{c.optimizable_count > 1 ? 's' : ''}
                              </div>
                            </div>
                          ) : (
                            <span className="text-[11px] text-slate-500 flex items-center gap-1">
                              <CheckCircle2 className="w-3.5 h-3.5 text-emerald-500/70" />
                              Optimal
                            </span>
                          )}
                        </td>
                        <td className="py-3 px-4 text-right whitespace-nowrap">
                          {isAdmin ? (
                            <div className="inline-flex items-center gap-1.5">
                              <button
                                type="button"
                                onClick={() => openCompressorForConsole(c.system_id)}
                                className="px-2.5 py-1.5 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-[11px] font-semibold text-slate-200 transition cursor-pointer"
                              >
                                Filtrer
                              </button>
                              {c.optimizable_count > 0 && (
                                <button
                                  type="button"
                                  disabled={isBatchActive || launching || !c.tool_available}
                                  onClick={() =>
                                    handleStartCompression({ system_id: c.system_id })
                                  }
                                  className="px-2.5 py-1.5 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/35 border border-emerald-500/40 text-emerald-200 text-[11px] font-semibold inline-flex items-center gap-1 transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
                                  title={`Optimiser les ${c.optimizable_count} fichiers de ${c.name}`}
                                >
                                  <Zap className="w-3 h-3" />
                                  Optimiser
                                </button>
                              )}
                            </div>
                          ) : (
                            <button
                              type="button"
                              onClick={() => openCompressorForConsole(c.system_id)}
                              className="px-2.5 py-1.5 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-[11px] font-semibold text-slate-300 transition cursor-pointer"
                            >
                              Consulter
                            </button>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                  {sortedConsoles.length === 0 && (
                    <tr>
                      <td colSpan={7} className="py-10 text-center text-slate-500 text-xs">
                        Aucune console à afficher.
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            </div>
          </div>

          {/* Top 25 Largest Files */}
          <div className="glass-card rounded-3xl border border-white/10 overflow-hidden">
            <div className="px-6 py-4 border-b border-white/8 flex flex-wrap items-center justify-between gap-2">
              <div>
                <h2 className="text-base font-bold text-white flex items-center gap-2">
                  <Disc className="w-4 h-4 text-cyan-400" />
                  Top 25 des plus gros fichiers
                </h2>
                <p className="text-xs text-slate-400 mt-0.5">
                  Cliquez sur un titre pour ouvrir la fiche du jeu.
                </p>
              </div>
              <span className="text-xs font-mono text-slate-400">
                {filteredLargestFiles.length} fichier{filteredLargestFiles.length > 1 ? 's' : ''}
              </span>
            </div>

            <div className="overflow-x-auto">
              <table className="w-full text-left border-collapse">
                <thead>
                  <tr className="border-b border-white/8 bg-slate-950/60 text-[11px] uppercase tracking-wider text-slate-400">
                    <th className="py-3 px-4 font-semibold">#</th>
                    <th className="py-3 px-4 font-semibold">Jeu / Fichier</th>
                    <th className="py-3 px-4 font-semibold">Console</th>
                    <th className="py-3 px-4 font-semibold">Taille</th>
                    <th className="py-3 px-4 font-semibold">Format</th>
                    <th className="py-3 px-4 font-semibold">Statut</th>
                    <th className="py-3 px-4 font-semibold">Gain estimé</th>
                    {isAdmin && <th className="py-3 px-4 font-semibold text-right">Action</th>}
                  </tr>
                </thead>
                <tbody className="divide-y divide-white/6 text-xs">
                  {filteredLargestFiles.map((f, idx) => {
                    const st = statusPillMeta(f.compression_status);
                    return (
                      <tr key={f.item_key} className="hover:bg-white/[0.03] transition">
                        <td className="py-3 px-4 font-mono text-slate-500">{idx + 1}</td>
                        <td className="py-3 px-4 max-w-[320px]">
                          <div className="flex items-center gap-1.5">
                            <button
                              type="button"
                              onClick={() => onOpenGame(f.game_id)}
                              className="font-semibold text-white hover:text-cyan-300 truncate transition cursor-pointer flex items-center gap-1 text-left"
                            >
                              <span className="truncate">{f.title}</span>
                              <ExternalLink className="w-3 h-3 text-slate-500 shrink-0" />
                            </button>
                            {f.kind === 'extra' && (
                              <span className="px-1.5 py-0.5 rounded bg-violet-500/20 border border-violet-500/35 text-violet-200 text-[10px] uppercase font-bold shrink-0">
                                {f.extra_kind === 'dlc' ? 'DLC' : 'Update'}
                              </span>
                            )}
                          </div>
                          <div className="text-[11px] font-mono text-slate-500 truncate">
                            {f.filename}
                          </div>
                        </td>
                        <td className="py-3 px-4 whitespace-nowrap">
                          <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-lg bg-slate-900 border border-white/10 text-[11px] text-slate-200">
                            <span
                              className="w-2 h-2 rounded-full"
                              style={{ backgroundColor: f.accent_color }}
                            />
                            {f.system_name}
                          </span>
                        </td>
                        <td className="py-3 px-4 font-mono font-bold text-white whitespace-nowrap">
                          {formatBytes(f.file_size)}
                        </td>
                        <td className="py-3 px-4 whitespace-nowrap font-mono text-[11px]">
                          <span className="text-slate-300">{f.current_format}</span>
                          {f.target_format &&
                            f.target_format !== '—' &&
                            f.compression_status === 'optimizable' && (
                              <>
                                <span className="text-slate-600 mx-1">→</span>
                                <span className="text-cyan-300 font-semibold">
                                  {f.target_format}
                                </span>
                              </>
                            )}
                        </td>
                        <td className="py-3 px-4 whitespace-nowrap">
                          <span
                            className={`px-2 py-0.5 rounded-md border text-[10px] font-semibold ${st.className}`}
                          >
                            {st.label}
                          </span>
                        </td>
                        <td className="py-3 px-4 font-mono whitespace-nowrap">
                          {f.estimated_savings_bytes > 0 ? (
                            <span className="text-emerald-300 font-bold">
                              −{formatBytes(f.estimated_savings_bytes)}
                            </span>
                          ) : (
                            <span className="text-slate-600">—</span>
                          )}
                        </td>
                        {isAdmin && (
                          <td className="py-3 px-4 text-right whitespace-nowrap">
                            {f.compression_status === 'optimizable' && f.tool_available ? (
                              <button
                                type="button"
                                disabled={isBatchActive || launching}
                                onClick={() =>
                                  handleStartCompression({
                                    system_id: f.system_id,
                                    item_keys: [f.item_key],
                                  })
                                }
                                className="px-2.5 py-1 rounded-lg bg-emerald-600/20 hover:bg-emerald-600/35 border border-emerald-500/40 text-emerald-200 text-[11px] font-semibold inline-flex items-center gap-1 transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
                              >
                                <Zap className="w-3 h-3" />
                                Compresser
                              </button>
                            ) : (
                              <span className="text-slate-600 text-[11px]">—</span>
                            )}
                          </td>
                        )}
                      </tr>
                    );
                  })}
                  {filteredLargestFiles.length === 0 && (
                    <tr>
                      <td
                        colSpan={isAdmin ? 8 : 7}
                        className="py-10 text-center text-slate-500 text-xs"
                      >
                        Aucun fichier trouvé.
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            </div>
          </div>
        </div>
      )}

      {/* ====================================================================
          SUB-VIEW B: Compresseur intelligent
         ==================================================================== */}
      {subTab === 'compressor' && (
        <div className="space-y-4">
          {/* Filter Bar + Options */}
          <div className="glass-card rounded-3xl p-5 border border-white/10 space-y-4">
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-5 gap-3">
              {/* Console Filter */}
              <div>
                <label className="block text-[10px] uppercase tracking-wider text-slate-400 font-semibold mb-1">
                  Console
                </label>
                <select
                  value={candSystem}
                  onChange={(e) => setCandSystem(e.target.value)}
                  className="w-full px-3 py-2 rounded-xl bg-slate-950/80 border border-white/12 text-xs text-white focus:outline-none focus:border-emerald-500/50 cursor-pointer"
                >
                  <option value="all" className="bg-slate-900">
                    Toutes les consoles
                  </option>
                  {(overview?.consoles ?? []).map((c) => (
                    <option key={c.system_id} value={c.system_id} className="bg-slate-900">
                      {c.name} ({c.optimizable_count} opt.)
                    </option>
                  ))}
                </select>
              </div>

              {/* Status Filter */}
              <div>
                <label className="block text-[10px] uppercase tracking-wider text-slate-400 font-semibold mb-1">
                  Statut
                </label>
                <select
                  value={candStatus}
                  onChange={(e) => setCandStatus(e.target.value)}
                  className="w-full px-3 py-2 rounded-xl bg-slate-950/80 border border-white/12 text-xs text-white focus:outline-none focus:border-emerald-500/50 cursor-pointer"
                >
                  <option value="optimizable" className="bg-slate-900">
                    À optimiser
                  </option>
                  <option value="all" className="bg-slate-900">
                    Tous
                  </option>
                  <option value="optimal" className="bg-slate-900">
                    Déjà optimal
                  </option>
                  <option value="skipped" className="bg-slate-900">
                    Ignorés (gain nul / exclus)
                  </option>
                  <option value="tool_missing" className="bg-slate-900">
                    Outil manquant
                  </option>
                </select>
              </div>

              {/* Type Filter */}
              <div>
                <label className="block text-[10px] uppercase tracking-wider text-slate-400 font-semibold mb-1">
                  Type
                </label>
                <select
                  value={candKind}
                  onChange={(e) => setCandKind(e.target.value)}
                  className="w-full px-3 py-2 rounded-xl bg-slate-950/80 border border-white/12 text-xs text-white focus:outline-none focus:border-emerald-500/50 cursor-pointer"
                >
                  <option value="all" className="bg-slate-900">
                    Tous
                  </option>
                  <option value="base" className="bg-slate-900">
                    Jeux de base
                  </option>
                  <option value="extra" className="bg-slate-900">
                    Updates &amp; DLC
                  </option>
                </select>
              </div>

              {/* Reason Filter */}
              <div>
                <label className="block text-[10px] uppercase tracking-wider text-slate-400 font-semibold mb-1">
                  Motif
                </label>
                <select
                  value={candReason}
                  onChange={(e) => setCandReason(e.target.value)}
                  className="w-full px-3 py-2 rounded-xl bg-slate-950/80 border border-white/12 text-xs text-white focus:outline-none focus:border-emerald-500/50 cursor-pointer"
                >
                  <option value="all" className="bg-slate-900">
                    Tous les motifs
                  </option>
                  <option value="zip_stored" className="bg-slate-900">
                    ZIP non compressé (Store)
                  </option>
                  <option value="zip_wrong_format" className="bg-slate-900">
                    ZIP format inadapté
                  </option>
                  <option value="zip_suboptimal_deflate" className="bg-slate-900">
                    ZIP Deflate sous-optimal
                  </option>
                  <option value="uncompressed_rom" className="bg-slate-900">
                    ROM brute
                  </option>
                  <option value="optical_to_chd" className="bg-slate-900">
                    Disque → CHD
                  </option>
                  <option value="gc_wii_to_rvz" className="bg-slate-900">
                    Disque → RVZ
                  </option>
                  <option value="modern_to_7z" className="bg-slate-900">
                    Moderne → 7z
                  </option>
                  <option value="switch_to_nsz" className="bg-slate-900">
                    Switch → NSZ
                  </option>
                </select>
              </div>

              {/* Search */}
              <div>
                <label className="block text-[10px] uppercase tracking-wider text-slate-400 font-semibold mb-1">
                  Recherche
                </label>
                <div className="relative">
                  <Search className="w-3.5 h-3.5 text-slate-500 absolute left-3 top-1/2 -translate-y-1/2" />
                  <input
                    type="text"
                    value={candSearch}
                    onChange={(e) => setCandSearch(e.target.value)}
                    placeholder="Titre, fichier, console..."
                    className="w-full pl-8 pr-3 py-2 rounded-xl bg-slate-950/80 border border-white/12 text-xs text-white placeholder:text-slate-500 focus:outline-none focus:border-emerald-500/50"
                  />
                </div>
              </div>
            </div>

            {/* Compression Options Row */}
            <div className="pt-3 border-t border-white/8 space-y-2.5">
              <div className="flex items-center gap-1.5 text-[11px] font-semibold text-slate-300">
                <SlidersHorizontal className="w-3.5 h-3.5 text-cyan-400" />
                Options de détection &amp; compression
              </div>
              <div className="flex flex-wrap items-center gap-x-5 gap-y-2.5 text-xs">
                <label className="inline-flex items-center gap-2 text-slate-300 cursor-pointer select-none">
                  <input
                    type="checkbox"
                    checked={includeDeflate}
                    onChange={(e) => setIncludeDeflate(e.target.checked)}
                    className="rounded border-white/20 bg-slate-900 accent-emerald-500 cursor-pointer"
                  />
                  <span>Recompresser les .zip Deflate existants</span>
                </label>

                <label
                  className="inline-flex items-center gap-2 text-slate-300 cursor-pointer select-none"
                  title="Les sets Arcade (MAME/FBNeo) sont souvent au format TorrentZip : la recompression modifie l'en-tête ZIP sans altérer les CRC internes."
                >
                  <input
                    type="checkbox"
                    checked={includeArcade}
                    onChange={(e) => setIncludeArcade(e.target.checked)}
                    className="rounded border-white/20 bg-slate-900 accent-emerald-500 cursor-pointer"
                  />
                  <span className="inline-flex items-center gap-1">
                    Inclure les sets Arcade (.zip)
                    <Info className="w-3 h-3 text-slate-500" />
                  </span>
                </label>

                <label className="inline-flex items-center gap-2 text-slate-300 cursor-pointer select-none">
                  <input
                    type="checkbox"
                    checked={includeVitaVpk}
                    onChange={(e) => setIncludeVitaVpk(e.target.checked)}
                    className="rounded border-white/20 bg-slate-900 accent-emerald-500 cursor-pointer"
                  />
                  <span>Archiver les .vpk PS Vita en .7z</span>
                </label>

                <label className="inline-flex items-center gap-2 text-slate-300 cursor-pointer select-none">
                  <input
                    type="checkbox"
                    checked={rvzMaxCompression}
                    onChange={(e) => setRvzMaxCompression(e.target.checked)}
                    className="rounded border-white/20 bg-slate-900 accent-violet-500 cursor-pointer"
                  />
                  <span>Compression RVZ maximale (zstd-19, plus lent)</span>
                </label>

                <label className="inline-flex items-center gap-2 text-slate-300">
                  <span>Seuil minimal de gain (%) :</span>
                  <input
                    type="number"
                    min={0}
                    max={50}
                    step={0.5}
                    value={minSavingsPct}
                    onChange={(e) => setMinSavingsPct(parseFloat(e.target.value) || 0)}
                    className="w-16 px-2 py-1 rounded-lg bg-slate-950/90 border border-white/15 text-xs font-mono text-white text-center focus:outline-none focus:border-emerald-500/50"
                  />
                </label>
              </div>

              {/* CPU Profile / NAS Priority Selector */}
              <div className="pt-2.5 border-t border-white/6 flex flex-col lg:flex-row lg:items-center justify-between gap-3">
                <div className="space-y-0.5">
                  <div className="flex items-center gap-1.5 text-[11px] font-semibold text-slate-200">
                    <Cpu className="w-3.5 h-3.5 text-violet-400" />
                    Profil CPU &amp; Priorité NAS
                  </div>
                  <p className="text-[11px] text-slate-400">
                    Plafonne les threads et abaisse la priorité CPU/I/O (<span className="font-mono text-slate-300">nice</span> / <span className="font-mono text-slate-300">ionice</span>) pour ne jamais geler le NAS, Jellyfin ou l&apos;interface RomVault.
                  </p>
                </div>
                <div className="inline-flex flex-wrap items-center gap-1.5 p-1 rounded-xl bg-slate-950/80 border border-white/10 shrink-0">
                  {(
                    [
                      {
                        id: 'eco' as CpuProfile,
                        label: 'Éco • Silencieux',
                        hint: '1–2 threads, nice +19, I/O Idle — impact minimal',
                      },
                      {
                        id: 'balanced' as CpuProfile,
                        label: 'Équilibré • nice +19 (recommandé)',
                        hint: '50 % CPU (max 4 threads), nice +19, I/O Idle',
                      },
                      {
                        id: 'performance' as CpuProfile,
                        label: 'Performance',
                        hint: '75 % CPU (max 6 threads), nice +15, I/O bas',
                      },
                    ] as const
                  ).map((opt) => {
                    const active = cpuProfile === opt.id;
                    return (
                      <button
                        key={opt.id}
                        type="button"
                        onClick={() => setCpuProfile(opt.id)}
                        title={opt.hint}
                        className={`px-3 py-1.5 rounded-lg text-[11px] font-semibold transition cursor-pointer ${
                          active
                            ? opt.id === 'eco'
                              ? 'bg-emerald-600/30 border border-emerald-400/45 text-emerald-200 shadow'
                              : opt.id === 'balanced'
                              ? 'bg-violet-600/35 border border-violet-400/50 text-white shadow'
                              : 'bg-amber-600/30 border border-amber-400/45 text-amber-200 shadow'
                            : 'border border-transparent text-slate-400 hover:text-white'
                        }`}
                      >
                        {opt.label}
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>
          </div>

          {/* Candidates Table */}
          <div className="glass-card rounded-3xl border border-white/10 overflow-hidden">
            {/* Table Toolbar */}
            <div className="px-5 py-3.5 border-b border-white/8 flex flex-wrap items-center justify-between gap-3 bg-slate-950/40">
              <div className="flex flex-wrap items-center gap-3 text-xs">
                <span className="font-semibold text-white">
                  {candidatesData?.total_count ?? 0} résultat
                  {(candidatesData?.total_count ?? 0) > 1 ? 's' : ''}
                </span>
                <span className="text-slate-500">•</span>
                <span className="text-emerald-300 font-medium">
                  {candidatesData?.optimizable_count ?? 0} optimisable
                  {(candidatesData?.optimizable_count ?? 0) > 1 ? 's' : ''} (
                  −{formatBytes(candidatesData?.estimated_savings_bytes ?? 0)} estimés)
                </span>
              </div>

              {isAdmin && optimizableCandidates.length > 0 && (
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={selectAllOptimizable}
                    className="px-2.5 py-1 rounded-lg bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/30 text-emerald-200 text-[11px] font-semibold transition cursor-pointer"
                  >
                    Tout sélectionner ({optimizableCandidates.length})
                  </button>
                  {selectedKeys.size > 0 && (
                    <button
                      type="button"
                      onClick={selectNone}
                      className="px-2.5 py-1 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-slate-300 text-[11px] font-semibold transition cursor-pointer"
                    >
                      Aucun
                    </button>
                  )}
                </div>
              )}
            </div>

            {loadingCandidates ? (
              <div className="py-16 flex items-center justify-center gap-2.5 text-slate-400 text-xs">
                <Loader2 className="w-5 h-5 animate-spin text-emerald-400" />
                Inspection des candidats...
              </div>
            ) : (
              <div className="overflow-x-auto max-h-[560px] overflow-y-auto">
                <table className="w-full text-left border-collapse">
                  <thead className="sticky top-0 z-10 bg-[#0c1120] border-b border-white/10 text-[11px] uppercase tracking-wider text-slate-400">
                    <tr>
                      <th className="py-3 px-4 w-10">
                        {isAdmin && (
                          <input
                            type="checkbox"
                            checked={
                              optimizableCandidates.length > 0 &&
                              selectedKeys.size === optimizableCandidates.length
                            }
                            onChange={(e) =>
                              e.target.checked ? selectAllOptimizable() : selectNone()
                            }
                            disabled={optimizableCandidates.length === 0}
                            className="rounded border-white/20 bg-slate-900 accent-emerald-500 cursor-pointer"
                            title="Tout sélectionner / désélectionner"
                          />
                        )}
                      </th>
                      <th className="py-3 px-3 font-semibold">Jeu / Fichier</th>
                      <th className="py-3 px-3 font-semibold">Console</th>
                      <th className="py-3 px-3 font-semibold">Taille</th>
                      <th className="py-3 px-3 font-semibold">Conversion</th>
                      <th className="py-3 px-3 font-semibold">Motif</th>
                      <th className="py-3 px-3 font-semibold">Gain estimé</th>
                      <th className="py-3 px-4 font-semibold text-right">Statut</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-white/6 text-xs">
                    {(candidatesData?.candidates ?? []).map((c: CompressionCandidate) => {
                      const canSelect = isAdmin && c.status === 'optimizable';
                      const checked = selectedKeys.has(c.item_key);
                      const st = statusPillMeta(c.status);
                      return (
                        <tr
                          key={c.item_key}
                          onClick={() => {
                            if (canSelect) toggleCandidate(c.item_key);
                          }}
                          className={`transition ${
                            checked
                              ? 'bg-emerald-500/[0.07]'
                              : 'hover:bg-white/[0.03]'
                          } ${canSelect ? 'cursor-pointer' : ''}`}
                        >
                          <td
                            className="py-3 px-4"
                            onClick={(e) => e.stopPropagation()}
                          >
                            {canSelect ? (
                              <input
                                type="checkbox"
                                checked={checked}
                                onChange={() => toggleCandidate(c.item_key)}
                                className="rounded border-white/20 bg-slate-900 accent-emerald-500 cursor-pointer"
                              />
                            ) : (
                              <span className="inline-block w-4 h-4 rounded border border-white/8 bg-slate-900/40" />
                            )}
                          </td>
                          <td className="py-3 px-3 max-w-[280px]">
                            <div className="flex items-center gap-1.5">
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  onOpenGame(c.game_id);
                                }}
                                className="font-semibold text-white hover:text-cyan-300 truncate transition cursor-pointer text-left"
                              >
                                {c.title}
                              </button>
                              {c.target_kind === 'extra' && (
                                <span className="px-1.5 py-0.5 rounded bg-violet-500/20 border border-violet-500/35 text-violet-200 text-[10px] uppercase font-bold shrink-0">
                                  {c.extra_kind === 'dlc' ? 'DLC' : 'Update'}
                                </span>
                              )}
                            </div>
                            <div className="flex items-center gap-1.5 mt-0.5">
                              <span className="text-[11px] font-mono text-slate-500 truncate">
                                {c.filename}
                              </span>
                              {c.companion_files.length > 0 && (
                                <span
                                  className="px-1.5 py-0.5 rounded bg-cyan-500/15 border border-cyan-500/30 text-cyan-300 text-[10px] font-mono shrink-0"
                                  title={`Pistes compagnons incluses : ${c.companion_files.join(
                                    ', '
                                  )}`}
                                >
                                  +{c.companion_files.length} piste
                                  {c.companion_files.length > 1 ? 's' : ''}
                                </span>
                              )}
                            </div>
                          </td>
                          <td className="py-3 px-3 whitespace-nowrap">
                            <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-lg bg-slate-900 border border-white/10 text-[11px] text-slate-200">
                              <span
                                className="w-2 h-2 rounded-full shrink-0"
                                style={{ backgroundColor: c.accent_color }}
                              />
                              {c.system_name}
                            </span>
                          </td>
                          <td className="py-3 px-3 font-mono font-semibold text-white whitespace-nowrap">
                            {formatBytes(c.source_size)}
                          </td>
                          <td className="py-3 px-3 whitespace-nowrap">
                            <div className="font-mono text-[11px] flex items-center gap-1">
                              <span className="text-slate-300">{c.current_format}</span>
                              {c.target_format && c.target_format !== '—' && (
                                <>
                                  <ArrowRight className="w-3 h-3 text-slate-500" />
                                  <span className="text-cyan-300 font-semibold">
                                    {c.target_format}
                                  </span>
                                </>
                              )}
                            </div>
                            <div className="mt-1">
                              {c.playable_directly ? (
                                <span className="inline-flex items-center gap-1 text-[10px] text-emerald-400">
                                  <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
                                  Jouable direct
                                </span>
                              ) : (
                                <span className="inline-flex items-center gap-1 text-[10px] text-amber-400">
                                  <span className="w-1.5 h-1.5 rounded-full bg-amber-400" />
                                  Archivage (extraction requise)
                                </span>
                              )}
                            </div>
                          </td>
                          <td className="py-3 px-3 max-w-[260px]">
                            <span className="text-[11px] text-slate-300 line-clamp-2">
                              {c.reason_label}
                            </span>
                          </td>
                          <td className="py-3 px-3 font-mono whitespace-nowrap">
                            {c.estimated_savings_bytes > 0 ? (
                              <div>
                                <div className="text-emerald-300 font-bold">
                                  −{formatBytes(c.estimated_savings_bytes)}
                                </div>
                                <div className="text-[10px] text-emerald-400/75">
                                  (−{c.estimated_savings_pct.toFixed(1)} %)
                                </div>
                              </div>
                            ) : (
                              <span className="text-slate-600">—</span>
                            )}
                          </td>
                          <td className="py-3 px-4 text-right whitespace-nowrap">
                            <span
                              className={`px-2 py-0.5 rounded-md border text-[10px] font-semibold ${st.className}`}
                            >
                              {st.label}
                            </span>
                          </td>
                        </tr>
                      );
                    })}
                    {(candidatesData?.candidates.length ?? 0) === 0 && (
                      <tr>
                        <td colSpan={8} className="py-12 text-center text-slate-500 text-xs">
                          Aucun fichier ne correspond à ces filtres.
                        </td>
                      </tr>
                    )}
                  </tbody>
                </table>
              </div>
            )}

            {/* Sticky Action Footer */}
            <div className="sticky bottom-0 z-20 px-5 py-4 border-t border-white/12 bg-[#0a0f1e]/95 backdrop-blur-xl flex flex-col lg:flex-row lg:items-center justify-between gap-4">
              {isAdmin ? (
                <>
                  <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-xs">
                    <span className="font-bold text-white">
                      {selectedSummary.count} fichier{selectedSummary.count > 1 ? 's' : ''}{' '}
                      sélectionné{selectedSummary.count > 1 ? 's' : ''}
                    </span>
                    <span className="text-slate-400">
                      Source :{' '}
                      <strong className="font-mono text-slate-200">
                        {formatBytes(selectedSummary.totalSource)}
                      </strong>
                    </span>
                    <span className="text-emerald-300">
                      Gain estimé :{' '}
                      <strong className="font-mono">
                        −{formatBytes(selectedSummary.totalEstimatedSavings)}
                      </strong>
                    </span>
                    <span
                      className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border font-mono text-[11px] font-semibold ${
                        hasEnoughTempSpace
                          ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300'
                          : 'bg-rose-500/15 border-rose-500/40 text-rose-300'
                      }`}
                      title={`Espace libre sur /roms : ${formatBytes(availableRomsBytes)}`}
                    >
                      {hasEnoughTempSpace ? (
                        <CheckCircle2 className="w-3.5 h-3.5" />
                      ) : (
                        <AlertTriangle className="w-3.5 h-3.5" />
                      )}
                      Temp. max requis : {formatBytes(selectedSummary.maxTempRequired)} /{' '}
                      {formatBytes(availableRomsBytes)} libre
                    </span>
                  </div>

                  <button
                    type="button"
                    disabled={
                      selectedSummary.count === 0 ||
                      isBatchActive ||
                      launching ||
                      !hasEnoughTempSpace
                    }
                    onClick={() => handleStartCompression()}
                    className="px-5 py-2.5 rounded-xl bg-gradient-to-r from-emerald-600 via-teal-600 to-cyan-600 hover:from-emerald-500 hover:via-teal-500 hover:to-cyan-500 text-white text-xs sm:text-sm font-semibold shadow-lg shadow-emerald-600/25 flex items-center justify-center gap-2 transition cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed shrink-0"
                  >
                    {launching ? (
                      <Loader2 className="w-4 h-4 animate-spin" />
                    ) : (
                      <Play className="w-4 h-4 fill-current" />
                    )}
                    {isBatchActive
                      ? 'Compression en cours...'
                      : !hasEnoughTempSpace
                      ? 'Espace disque insuffisant'
                      : 'Lancer la compression intelligente'}
                  </button>
                </>
              ) : (
                <div className="flex items-center gap-2 text-xs text-slate-400">
                  <Lock className="w-4 h-4 text-amber-400 shrink-0" />
                  <span>
                    Consultation seule — le lancement de compressions et l&apos;analyse disque sont
                    réservés aux administrateurs.
                  </span>
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};

// ============================================================================
// Sub-components
// ============================================================================

const ToolPill: React.FC<{
  name: string;
  status: 'ok' | 'warn' | 'missing';
  detail: string;
  tooltip?: string;
}> = ({ name, status, detail, tooltip }) => {
  const styles =
    status === 'ok'
      ? 'bg-emerald-500/12 border-emerald-500/35 text-emerald-200'
      : status === 'warn'
      ? 'bg-amber-500/12 border-amber-500/35 text-amber-200'
      : 'bg-slate-900/80 border-white/10 text-slate-400';

  const dot =
    status === 'ok'
      ? 'bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.75)]'
      : status === 'warn'
      ? 'bg-amber-400'
      : 'bg-slate-600';

  return (
    <div
      className={`inline-flex items-center gap-2 px-3 py-1.5 rounded-xl border text-xs ${styles}`}
      title={tooltip}
    >
      <Wrench className="w-3 h-3 opacity-75 shrink-0" />
      <span className={`w-2 h-2 rounded-full shrink-0 ${dot}`} />
      <span className="font-mono font-bold text-white">{name}</span>
      <span className="opacity-80">{detail}</span>
    </div>
  );
};

const StorageKpi: React.FC<{
  icon: React.ReactNode;
  label: string;
  value: string;
  sub: string;
  accentClass: string;
}> = ({ icon, label, value, sub, accentClass }) => (
  <div className="glass-card rounded-2xl p-4 border border-white/10 space-y-1.5">
    <div className="flex items-center justify-between text-xs text-slate-400">
      <span>{label}</span>
      {icon}
    </div>
    <div className={`text-xl font-bold font-display ${accentClass}`}>{value}</div>
    <div className="text-[11px] text-slate-500 truncate">{sub}</div>
  </div>
);

const RomsVolumeCard: React.FC<{
  volume: VolumeInfo;
  totals: StorageOverviewResponse['totals'];
}> = ({ volume, totals }) => {
  const badge = alertBadgeMeta(volume.alert_level);
  const romvaultTotal =
    Math.max(0, totals.total_roms_bytes) + Math.max(0, totals.unindexed_roms_bytes);
  const otherBytes = Math.max(0, volume.used_bytes - romvaultTotal);

  return (
    <div className="glass-card rounded-3xl p-5 sm:p-6 border border-white/10 space-y-4">
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-center gap-3">
          <div className="w-10 h-10 rounded-xl bg-violet-500/15 border border-violet-500/30 flex items-center justify-center text-violet-300 shrink-0">
            <HardDrive className="w-5 h-5" />
          </div>
          <div>
            <h2 className="text-sm font-bold text-white">Volume ROMs</h2>
            <div className="text-[11px] font-mono text-slate-400">{volume.path}</div>
          </div>
        </div>
        <span
          className={`px-2.5 py-1 rounded-full border text-[10px] font-semibold ${badge.className}`}
        >
          {badge.label}
        </span>
      </div>

      {/* Prominent free space */}
      <div className="flex items-baseline justify-between gap-2">
        <div>
          <span className="text-2xl font-bold font-display text-white">
            {formatBytes(volume.available_bytes)}
          </span>
          <span className="text-xs text-slate-400 ml-1.5">libres</span>
        </div>
        <div className="text-xs font-mono text-slate-300">
          {formatBytes(volume.used_bytes)} / {formatBytes(volume.total_bytes)}{' '}
          <span className="text-slate-500">({volume.used_percent.toFixed(1)} %)</span>
        </div>
      </div>

      {/* Visual gauge */}
      <div className="h-3 rounded-full bg-slate-950/90 border border-white/10 overflow-hidden">
        <div
          className={`h-full rounded-full bg-gradient-to-r transition-all duration-700 ${gaugeGradient(
            volume.alert_level
          )}`}
          style={{ width: `${Math.min(100, Math.max(0, volume.used_percent))}%` }}
        />
      </div>

      {/* RomVault vs other breakdown */}
      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 pt-1 text-[11px]">
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">Jeux de base</div>
          <div className="font-mono font-bold text-white mt-0.5">
            {formatBytes(totals.base_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">Updates &amp; DLC</div>
          <div className="font-mono font-bold text-violet-300 mt-0.5">
            {formatBytes(totals.updates_bytes + totals.dlcs_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">Non indexés</div>
          <div className="font-mono font-bold text-amber-300 mt-0.5">
            {formatBytes(totals.unindexed_roms_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">Autres données</div>
          <div className="font-mono font-bold text-slate-300 mt-0.5">
            {formatBytes(otherBytes)}
          </div>
        </div>
      </div>
    </div>
  );
};

const DataVolumeCard: React.FC<{
  volume: VolumeInfo;
  breakdown: StorageOverviewResponse['data_breakdown'];
  isAdmin: boolean;
  purgingStaging: boolean;
  onPurgeStaging: () => void;
}> = ({ volume, breakdown, isAdmin, purgingStaging, onPurgeStaging }) => {
  const badge = alertBadgeMeta(volume.alert_level);

  return (
    <div className="glass-card rounded-3xl p-5 sm:p-6 border border-white/10 space-y-4">
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-center gap-3">
          <div className="w-10 h-10 rounded-xl bg-cyan-500/15 border border-cyan-500/30 flex items-center justify-center text-cyan-300 shrink-0">
            <Database className="w-5 h-5" />
          </div>
          <div>
            <h2 className="text-sm font-bold text-white">Volume Données</h2>
            <div className="text-[11px] font-mono text-slate-400">{volume.path}</div>
          </div>
        </div>
        <span
          className={`px-2.5 py-1 rounded-full border text-[10px] font-semibold ${badge.className}`}
        >
          {badge.label}
        </span>
      </div>

      {/* Prominent free space */}
      <div className="flex items-baseline justify-between gap-2">
        <div>
          <span className="text-2xl font-bold font-display text-white">
            {formatBytes(volume.available_bytes)}
          </span>
          <span className="text-xs text-slate-400 ml-1.5">libres</span>
        </div>
        <div className="text-xs font-mono text-slate-300">
          {formatBytes(volume.used_bytes)} / {formatBytes(volume.total_bytes)}{' '}
          <span className="text-slate-500">({volume.used_percent.toFixed(1)} %)</span>
        </div>
      </div>

      {/* Visual gauge */}
      <div className="h-3 rounded-full bg-slate-950/90 border border-white/10 overflow-hidden">
        <div
          className={`h-full rounded-full bg-gradient-to-r transition-all duration-700 ${gaugeGradient(
            volume.alert_level
          )}`}
          style={{ width: `${Math.min(100, Math.max(0, volume.used_percent))}%` }}
        />
      </div>

      {/* Data Breakdown */}
      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 pt-1 text-[11px]">
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">Base SQLite</div>
          <div className="font-mono font-bold text-white mt-0.5">
            {formatBytes(breakdown.db_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">Médias ({breakdown.media_files_count})</div>
          <div className="font-mono font-bold text-cyan-300 mt-0.5">
            {formatBytes(breakdown.media_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8 flex flex-col justify-between gap-1">
          <div>
            <div className="text-slate-400">Zone tampon ({breakdown.staging_files_count})</div>
            <div className="font-mono font-bold text-amber-300 mt-0.5">
              {formatBytes(breakdown.staging_bytes)}
            </div>
          </div>
          {isAdmin && breakdown.staging_bytes > 0 && (
            <button
              type="button"
              onClick={onPurgeStaging}
              disabled={purgingStaging}
              className="mt-1 px-2 py-0.5 rounded-md bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/35 text-rose-200 text-[10px] font-semibold inline-flex items-center justify-center gap-1 transition cursor-pointer disabled:opacity-50"
            >
              {purgingStaging ? (
                <Loader2 className="w-2.5 h-2.5 animate-spin" />
              ) : (
                <Trash2 className="w-2.5 h-2.5" />
              )}
              Purger
            </button>
          )}
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">Temp. compression</div>
          <div className="font-mono font-bold text-slate-300 mt-0.5">
            {formatBytes(breakdown.temp_compress_bytes)}
          </div>
        </div>
      </div>
    </div>
  );
};

const UnifiedVolumeCard: React.FC<{
  romsVolume: VolumeInfo;
  dataVolume: VolumeInfo;
  totals: StorageOverviewResponse['totals'];
  dataBreakdown: StorageOverviewResponse['data_breakdown'];
  isAdmin: boolean;
  purgingStaging: boolean;
  onPurgeStaging: () => void;
}> = ({
  romsVolume,
  dataVolume,
  totals,
  dataBreakdown,
  isAdmin,
  purgingStaging,
  onPurgeStaging,
}) => {
  const badge = alertBadgeMeta(romsVolume.alert_level);
  const romvaultCombined =
    Math.max(0, totals.total_roms_bytes) +
    Math.max(0, totals.unindexed_roms_bytes) +
    dataBreakdown.db_bytes +
    dataBreakdown.media_bytes +
    dataBreakdown.staging_bytes +
    dataBreakdown.temp_compress_bytes;
  const otherBytes = Math.max(0, romsVolume.used_bytes - romvaultCombined);

  return (
    <div className="glass-card rounded-3xl p-5 sm:p-6 border border-white/10 space-y-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex items-center gap-3">
          <div className="w-10 h-10 rounded-xl bg-gradient-to-br from-violet-500/20 to-cyan-500/20 border border-violet-500/35 flex items-center justify-center text-cyan-300 shrink-0">
            <HardDrive className="w-5 h-5" />
          </div>
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-sm font-bold text-white">Volume Stockage Unifié</h2>
              <span className="px-2 py-0.5 rounded-full bg-cyan-500/15 border border-cyan-500/30 text-cyan-300 text-[10px] font-semibold">
                Même partition
              </span>
            </div>
            <div className="text-[11px] font-mono text-slate-400">
              ROMs : {romsVolume.path} • Données : {dataVolume.path}
            </div>
          </div>
        </div>
        <span
          className={`px-2.5 py-1 rounded-full border text-[10px] font-semibold ${badge.className}`}
        >
          {badge.label}
        </span>
      </div>

      {/* Prominent free space */}
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <div>
          <span className="text-2xl font-bold font-display text-white">
            {formatBytes(romsVolume.available_bytes)}
          </span>
          <span className="text-xs text-slate-400 ml-1.5">libres</span>
        </div>
        <div className="text-xs font-mono text-slate-300">
          {formatBytes(romsVolume.used_bytes)} / {formatBytes(romsVolume.total_bytes)}{' '}
          <span className="text-slate-500">({romsVolume.used_percent.toFixed(1)} %)</span>
        </div>
      </div>

      {/* Visual gauge */}
      <div className="h-3 rounded-full bg-slate-950/90 border border-white/10 overflow-hidden">
        <div
          className={`h-full rounded-full bg-gradient-to-r transition-all duration-700 ${gaugeGradient(
            romsVolume.alert_level
          )}`}
          style={{ width: `${Math.min(100, Math.max(0, romsVolume.used_percent))}%` }}
        />
      </div>

      {/* Combined breakdown */}
      <div className="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-8 gap-2 pt-1 text-[11px]">
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400 flex items-center gap-1">
            <FolderOpen className="w-3 h-3 text-violet-400" />
            Jeux base
          </div>
          <div className="font-mono font-bold text-white mt-0.5">
            {formatBytes(totals.base_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">Updates/DLC</div>
          <div className="font-mono font-bold text-violet-300 mt-0.5">
            {formatBytes(totals.updates_bytes + totals.dlcs_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">Non indexés</div>
          <div className="font-mono font-bold text-amber-300 mt-0.5">
            {formatBytes(totals.unindexed_roms_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">SQLite</div>
          <div className="font-mono font-bold text-white mt-0.5">
            {formatBytes(dataBreakdown.db_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400">Médias ({dataBreakdown.media_files_count})</div>
          <div className="font-mono font-bold text-cyan-300 mt-0.5">
            {formatBytes(dataBreakdown.media_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="flex items-center justify-between gap-1">
            <span className="text-slate-400">Tampon</span>
            {isAdmin && dataBreakdown.staging_bytes > 0 && (
              <button
                type="button"
                onClick={onPurgeStaging}
                disabled={purgingStaging}
                className="px-1.5 py-0.5 rounded bg-rose-500/20 hover:bg-rose-500/30 border border-rose-500/35 text-rose-200 text-[9px] font-semibold cursor-pointer disabled:opacity-50"
                title="Purger la zone tampon"
              >
                {purgingStaging ? '...' : 'Purger'}
              </button>
            )}
          </div>
          <div className="font-mono font-bold text-amber-300 mt-0.5">
            {formatBytes(dataBreakdown.staging_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400 flex items-center gap-1">
            <Archive className="w-3 h-3 text-emerald-400" />
            Temp. comp.
          </div>
          <div className="font-mono font-bold text-slate-300 mt-0.5">
            {formatBytes(dataBreakdown.temp_compress_bytes)}
          </div>
        </div>
        <div className="p-2.5 rounded-xl bg-slate-950/60 border border-white/8">
          <div className="text-slate-400 flex items-center gap-1">
            <Clock className="w-3 h-3 text-slate-500" />
            Autres
          </div>
          <div className="font-mono font-bold text-slate-300 mt-0.5">
            {formatBytes(otherBytes)}
          </div>
        </div>
      </div>
    </div>
  );
};

const SortHeaderButton: React.FC<{
  label: string;
  active: boolean;
  asc: boolean;
  onClick: () => void;
}> = ({ label, active, asc, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className={`inline-flex items-center gap-1 hover:text-white transition cursor-pointer ${
      active ? 'text-white' : ''
    }`}
  >
    {label}
    {active ? (
      asc ? (
        <ArrowUp className="w-3 h-3 text-emerald-400" />
      ) : (
        <ArrowDown className="w-3 h-3 text-emerald-400" />
      )
    ) : (
      <ArrowUpDown className="w-3 h-3 opacity-50" />
    )}
  </button>
);
