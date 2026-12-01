import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Download,
  FileArchive,
  FolderOpen,
  HardDrive,
  Info,
  KeyRound,
  Loader2,
  RefreshCw,
  Search,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  Upload,
  UploadCloud,
  X,
  XCircle,
} from 'lucide-react';
import { api, formatBytes } from '../api';
import type {
  BiosConsoleSummary,
  BiosKind,
  BiosOverviewResponse,
  BiosScanResult,
  BiosSlotSummary,
  BiosUploadItemResult,
  BiosVerificationStatus,
} from '../types';
import { ConsoleArtwork } from './ConsoleArtwork';

interface Props {
  isAdmin: boolean;
  canImport: boolean;
  canDownload: boolean;
}

type FilterMode = 'all' | 'missing' | 'complete' | 'firmwares';

function kindBadge(kind: BiosKind): { label: string; className: string; icon: React.ReactNode } {
  switch (kind) {
    case 'keys':
      return {
        label: 'Clés',
        className: 'bg-amber-500/15 border-amber-500/35 text-amber-300',
        icon: <KeyRound className="w-3 h-3" />,
      };
    case 'firmware':
      return {
        label: 'Firmware',
        className: 'bg-cyan-500/15 border-cyan-500/35 text-cyan-300',
        icon: <FileArchive className="w-3 h-3" />,
      };
    default:
      return {
        label: 'BIOS',
        className: 'bg-violet-500/15 border-violet-500/35 text-violet-300',
        icon: <Cpu className="w-3 h-3" />,
      };
  }
}

function regionBadgeClass(region: string): string {
  switch (region.toUpperCase()) {
    case 'EU':
      return 'bg-blue-500/15 border-blue-500/35 text-blue-300';
    case 'US':
      return 'bg-rose-500/15 border-rose-500/35 text-rose-300';
    case 'JP':
      return 'bg-red-500/15 border-red-500/35 text-red-300';
    default:
      return 'bg-slate-500/15 border-slate-500/35 text-slate-300';
  }
}

function verificationBadge(status: BiosVerificationStatus): {
  label: string;
  className: string;
  icon: React.ReactNode;
} {
  switch (status) {
    case 'verified':
      return {
        label: 'Vérifié',
        className: 'bg-emerald-500/15 border-emerald-500/35 text-emerald-300',
        icon: <CheckCircle2 className="w-3 h-3" />,
      };
    case 'warning':
      return {
        label: 'Attention',
        className: 'bg-rose-500/15 border-rose-500/35 text-rose-300',
        icon: <AlertTriangle className="w-3 h-3" />,
      };
    default:
      return {
        label: 'Non vérifié',
        className: 'bg-amber-500/15 border-amber-500/35 text-amber-300',
        icon: <ShieldAlert className="w-3 h-3" />,
      };
  }
}

function consoleStatusBadge(status: string): { label: string; className: string } {
  switch (status) {
    case 'complete':
      return {
        label: 'Complet',
        className: 'bg-emerald-500/15 border-emerald-500/35 text-emerald-300',
      };
    case 'partial':
      return {
        label: 'Partiel',
        className: 'bg-amber-500/15 border-amber-500/35 text-amber-300',
      };
    default:
      return {
        label: 'Manquant',
        className: 'bg-rose-500/15 border-rose-500/35 text-rose-300',
      };
  }
}

export const BiosView: React.FC<Props> = ({ isAdmin, canImport, canDownload }) => {
  const [overview, setOverview] = useState<BiosOverviewResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const [filter, setFilter] = useState<FilterMode>('all');
  const [search, setSearch] = useState('');

  const [dragActive, setDragActive] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [uploadingSlotKey, setUploadingSlotKey] = useState<string | null>(null);
  const [uploadResults, setUploadResults] = useState<BiosUploadItemResult[]>([]);

  const [scanning, setScanning] = useState(false);
  const [scanReport, setScanReport] = useState<BiosScanResult | null>(null);
  const [deletingId, setDeletingId] = useState<number | null>(null);

  const globalInputRef = useRef<HTMLInputElement | null>(null);
  const slotInputRef = useRef<HTMLInputElement | null>(null);
  const pendingSlotTarget = useRef<{ system_id: string; slot_id: string } | null>(null);

  const loadOverview = useCallback(async () => {
    try {
      setError(null);
      const data = await api.getBiosOverview();
      setOverview(data);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur de chargement des BIOS');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    loadOverview();
  }, [loadOverview]);

  const handleGlobalUpload = async (fileList: FileList | File[]) => {
    const files = Array.from(fileList).filter((f) => f.size > 0);
    if (files.length === 0) return;

    setUploading(true);
    setError(null);
    try {
      const resp = await api.uploadBiosFiles(files);
      setUploadResults(resp.results);
      await loadOverview();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur lors de l’envoi des fichiers BIOS');
    } finally {
      setUploading(false);
    }
  };

  const triggerSlotUpload = (systemId: string, slotId: string) => {
    pendingSlotTarget.current = { system_id: systemId, slot_id: slotId };
    if (slotInputRef.current) {
      slotInputRef.current.value = '';
      slotInputRef.current.click();
    }
  };

  const handleSlotFileChosen = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const target = pendingSlotTarget.current;
    const file = e.target.files?.[0];
    if (!target || !file) return;

    const key = `${target.system_id}:${target.slot_id}`;
    setUploadingSlotKey(key);
    setError(null);
    try {
      const resp = await api.uploadBiosFiles([file], target);
      setUploadResults(resp.results);
      await loadOverview();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur lors de l’import ciblé');
    } finally {
      setUploadingSlotKey(null);
      pendingSlotTarget.current = null;
    }
  };

  const handleDelete = async (biosId: number, filename: string) => {
    if (!window.confirm(`Supprimer définitivement le fichier « ${filename} » du disque ?`)) {
      return;
    }
    setDeletingId(biosId);
    setError(null);
    try {
      await api.deleteBiosFile(biosId);
      await loadOverview();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur lors de la suppression');
    } finally {
      setDeletingId(null);
    }
  };

  const handleScan = async () => {
    setScanning(true);
    setError(null);
    try {
      const report = await api.scanBiosDir();
      setScanReport(report);
      await loadOverview();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Erreur lors du scan du dossier BIOS');
    } finally {
      setScanning(false);
    }
  };

  const filteredConsoles = useMemo<BiosConsoleSummary[]>(() => {
    if (!overview) return [];
    const q = search.trim().toLowerCase();
    return overview.consoles.filter((c) => {
      if (filter === 'missing' && c.status === 'complete') return false;
      if (filter === 'complete' && c.status !== 'complete') return false;
      if (
        filter === 'firmwares' &&
        !c.slots.some((sl) => sl.kind === 'firmware' || sl.kind === 'keys')
      ) {
        return false;
      }
      if (q) {
        const hay = [
          c.name,
          c.short_name,
          c.system_id,
          c.manufacturer,
          c.deployment_path,
          ...c.slots.flatMap((sl) => [
            sl.label,
            sl.expected_filename,
            sl.file?.filename ?? '',
            sl.file?.detected_name ?? '',
            sl.file?.detected_version ?? '',
          ]),
        ]
          .join(' ')
          .toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [overview, filter, search]);

  if (loading) {
    return (
      <div className="flex items-center justify-center py-24">
        <Loader2 className="w-8 h-8 text-violet-400 animate-spin" />
      </div>
    );
  }

  return (
    <div className="space-y-6">
      {/* Hidden targeted upload input */}
      <input
        ref={slotInputRef}
        type="file"
        className="hidden"
        onChange={handleSlotFileChosen}
      />

      {/* Header */}
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
        <div>
          <h1 className="font-display text-2xl sm:text-3xl font-bold text-white flex items-center gap-3">
            <span className="p-2 rounded-xl bg-violet-500/15 border border-violet-500/30 text-violet-300">
              <Cpu className="w-6 h-6" />
            </span>
            BIOS, Firmwares &amp; Clés
          </h1>
          <p className="text-sm text-slate-400 mt-1">
            Catalogue filtré des consoles nécessitant un BIOS, firmware ou fichier de clés, avec
            vérification MD5 et inspection binaire automatique.
          </p>
        </div>

        <div className="flex items-center gap-2">
          {isAdmin && (
            <button
              type="button"
              onClick={handleScan}
              disabled={scanning}
              className="inline-flex items-center gap-2 px-3.5 py-2 rounded-xl text-xs font-semibold bg-white/5 hover:bg-white/10 border border-white/10 text-slate-200 transition cursor-pointer disabled:opacity-50"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${scanning ? 'animate-spin' : ''}`} />
              Rescanner le dossier BIOS
            </button>
          )}
        </div>
      </div>

      {/* Error Banner */}
      {error && (
        <div className="p-4 rounded-2xl bg-rose-500/10 border border-rose-500/30 text-rose-200 text-sm flex items-center justify-between gap-3">
          <span className="flex items-center gap-2">
            <AlertTriangle className="w-4 h-4 shrink-0 text-rose-400" />
            {error}
          </span>
          <button
            type="button"
            onClick={() => setError(null)}
            className="p-1 hover:bg-white/10 rounded-lg cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      )}

      {/* Scan Report */}
      {scanReport && (
        <div className="p-4 rounded-2xl bg-cyan-500/10 border border-cyan-500/30 text-cyan-100 text-sm flex items-center justify-between gap-3">
          <div className="space-y-0.5">
            <div className="font-semibold">
              Scan terminé : {scanReport.scanned_files} fichier(s) analysé(s),{' '}
              {scanReport.indexed_files} indexé(s)
              {scanReport.removed_missing > 0
                ? `, ${scanReport.removed_missing} entrée(s) orpheline(s) nettoyée(s)`
                : ''}
              .
            </div>
            {scanReport.unmatched_files.length > 0 && (
              <div className="text-xs text-cyan-200/80">
                Non identifiés : {scanReport.unmatched_files.join(', ')}
              </div>
            )}
          </div>
          <button
            type="button"
            onClick={() => setScanReport(null)}
            className="p-1 hover:bg-white/10 rounded-lg cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      )}

      {/* KPIs */}
      {overview && (
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
          <div className="p-4 rounded-2xl bg-white/[0.03] border border-white/8">
            <div className="flex items-center justify-between text-xs text-slate-400">
              <span>Consoles prêtes</span>
              <ShieldCheck className="w-4 h-4 text-emerald-400" />
            </div>
            <div className="mt-2 flex items-baseline gap-2">
              <span className="text-2xl font-display font-bold text-white">
                {overview.ready_consoles} / {overview.total_consoles}
              </span>
              {overview.partial_consoles > 0 && (
                <span className="text-xs text-amber-300">
                  +{overview.partial_consoles} partielle(s)
                </span>
              )}
            </div>
          </div>

          <div className="p-4 rounded-2xl bg-white/[0.03] border border-white/8">
            <div className="flex items-center justify-between text-xs text-slate-400">
              <span>Fichiers vérifiés</span>
              <CheckCircle2 className="w-4 h-4 text-violet-400" />
            </div>
            <div className="mt-2 flex items-baseline gap-2">
              <span className="text-2xl font-display font-bold text-white">
                {overview.verified_files}
              </span>
              <span className="text-xs text-slate-400">/ {overview.total_files} présent(s)</span>
            </div>
          </div>

          <div className="p-4 rounded-2xl bg-white/[0.03] border border-white/8">
            <div className="flex items-center justify-between text-xs text-slate-400">
              <span>Emplacements requis manquants</span>
              <AlertTriangle
                className={`w-4 h-4 ${
                  overview.missing_required_slots > 0 ? 'text-rose-400' : 'text-emerald-400'
                }`}
              />
            </div>
            <div className="mt-2 flex items-baseline gap-2">
              <span
                className={`text-2xl font-display font-bold ${
                  overview.missing_required_slots > 0 ? 'text-rose-300' : 'text-emerald-300'
                }`}
              >
                {overview.missing_required_slots}
              </span>
              <span className="text-xs text-slate-400">
                {overview.missing_required_slots === 0 ? 'Tous les requis sont prêts' : 'à importer'}
              </span>
            </div>
          </div>

          <div className="p-4 rounded-2xl bg-white/[0.03] border border-white/8">
            <div className="flex items-center justify-between text-xs text-slate-400">
              <span>Taille totale BIOS</span>
              <HardDrive className="w-4 h-4 text-cyan-400" />
            </div>
            <div className="mt-2 flex items-baseline justify-between gap-2">
              <span className="text-2xl font-display font-bold text-white">
                {formatBytes(overview.total_size_bytes)}
              </span>
              {overview.switch_prod_keys_synced && (
                <span
                  className="text-[10px] px-2 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 font-semibold"
                  title="prod.keys synchronisé dans data/keys/prod.keys pour la compression NSZ"
                >
                  NSZ Keys OK
                </span>
              )}
            </div>
          </div>
        </div>
      )}

      {/* Global Auto-Identification Dropzone */}
      {(canImport || isAdmin) && (
        <div
          onDragOver={(e) => {
            e.preventDefault();
            setDragActive(true);
          }}
          onDragLeave={() => setDragActive(false)}
          onDrop={(e) => {
            e.preventDefault();
            setDragActive(false);
            if (e.dataTransfer.files && e.dataTransfer.files.length > 0) {
              handleGlobalUpload(e.dataTransfer.files);
            }
          }}
          className={`relative rounded-2xl border-2 border-dashed p-6 transition ${
            dragActive
              ? 'border-violet-400 bg-violet-500/15'
              : 'border-white/15 bg-white/[0.02] hover:border-violet-500/40'
          }`}
        >
          <input
            ref={globalInputRef}
            type="file"
            multiple
            className="hidden"
            onChange={(e) => {
              if (e.target.files && e.target.files.length > 0) {
                handleGlobalUpload(e.target.files);
                e.target.value = '';
              }
            }}
          />

          <div className="flex flex-col md:flex-row items-center justify-between gap-4">
            <div className="flex items-center gap-4 text-center md:text-left">
              <div className="w-12 h-12 rounded-2xl bg-violet-500/15 border border-violet-500/30 flex items-center justify-center text-violet-300 shrink-0">
                {uploading ? (
                  <Loader2 className="w-6 h-6 animate-spin" />
                ) : (
                  <UploadCloud className="w-6 h-6" />
                )}
              </div>
              <div>
                <h2 className="text-base font-semibold text-white">
                  Identification automatique (glisser-déposer en vrac)
                </h2>
                <p className="text-xs text-slate-400 mt-0.5">
                  Déposez un ou plusieurs fichiers BIOS (<code>scph5502.bin</code>,{' '}
                  <code>gba_bios.bin</code>, dump PS2 4 Mo…), <code>prod.keys</code>,{' '}
                  <code>Firmware 19.0.1.zip</code> ou <code>PS3UPDAT.PUP</code> — RomVault les
                  identifie par MD5 et inspection binaire et les classe automatiquement.
                </p>
              </div>
            </div>

            <button
              type="button"
              disabled={uploading}
              onClick={() => globalInputRef.current?.click()}
              className="px-4 py-2.5 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-sm font-semibold transition inline-flex items-center gap-2 shrink-0 cursor-pointer disabled:opacity-50"
            >
              <Upload className="w-4 h-4" />
              {uploading ? 'Analyse en cours…' : 'Sélectionner des fichiers'}
            </button>
          </div>

          {/* Upload Identification Results */}
          {uploadResults.length > 0 && (
            <div className="mt-5 pt-4 border-t border-white/10 space-y-2">
              <div className="flex items-center justify-between">
                <span className="text-xs font-semibold uppercase tracking-wider text-slate-400">
                  Résultats d’identification ({uploadResults.length})
                </span>
                <button
                  type="button"
                  onClick={() => setUploadResults([])}
                  className="text-xs text-slate-400 hover:text-white cursor-pointer"
                >
                  Effacer
                </button>
              </div>
              <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
                {uploadResults.map((r, idx) => {
                  const vb = r.file ? verificationBadge(r.file.verification_status) : null;
                  return (
                    <div
                      key={`${r.original_filename}-${idx}`}
                      className={`p-3 rounded-xl border text-xs flex items-start justify-between gap-3 ${
                        r.ok
                          ? 'bg-emerald-500/5 border-emerald-500/25'
                          : 'bg-rose-500/10 border-rose-500/30'
                      }`}
                    >
                      <div className="min-w-0 space-y-1">
                        <div className="font-semibold text-white flex items-center gap-1.5 truncate">
                          {r.ok ? (
                            <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                          ) : (
                            <XCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
                          )}
                          <span className="truncate">{r.original_filename}</span>
                        </div>
                        {r.ok && r.file ? (
                          <>
                            <div className="text-slate-300">
                              <span className="font-medium text-violet-300">
                                {r.system_name || r.system_id}
                              </span>{' '}
                              → {r.slot_label || r.slot_id}
                            </div>
                            <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-slate-400">
                              {r.file.detected_version && (
                                <span className="px-1.5 py-0.5 rounded bg-white/5 text-slate-200">
                                  {r.file.detected_version}
                                </span>
                              )}
                              {r.file.detected_region && (
                                <span
                                  className={`px-1.5 py-0.5 rounded border ${regionBadgeClass(
                                    r.file.detected_region
                                  )}`}
                                >
                                  {r.file.detected_region}
                                </span>
                              )}
                              {r.file.extra_info && (
                                <span className="text-slate-300">{r.file.extra_info}</span>
                              )}
                            </div>
                          </>
                        ) : (
                          <div className="text-rose-200">{r.error}</div>
                        )}
                      </div>
                      {vb && (
                        <span
                          className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full border text-[10px] font-semibold shrink-0 ${vb.className}`}
                        >
                          {vb.icon}
                          {vb.label}
                        </span>
                      )}
                    </div>
                  );
                })}
              </div>
            </div>
          )}
        </div>
      )}

      {/* Filters & Search */}
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              { id: 'all', label: 'Toutes' },
              { id: 'missing', label: 'Manquants' },
              { id: 'complete', label: 'Complets' },
              { id: 'firmwares', label: 'Switch / Firmwares' },
            ] as { id: FilterMode; label: string }[]
          ).map((f) => (
            <button
              key={f.id}
              type="button"
              onClick={() => setFilter(f.id)}
              className={`px-3.5 py-1.5 rounded-xl text-xs font-semibold border transition cursor-pointer ${
                filter === f.id
                  ? 'bg-violet-600/25 border-violet-500/45 text-white'
                  : 'bg-white/[0.03] border-white/8 text-slate-400 hover:text-white hover:bg-white/5'
              }`}
            >
              {f.label}
            </button>
          ))}
        </div>

        <div className="relative w-full sm:w-72">
          <Search className="w-4 h-4 text-slate-500 absolute left-3 top-1/2 -translate-y-1/2" />
          <input
            type="text"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Rechercher une console ou un BIOS…"
            className="w-full pl-9 pr-3 py-2 rounded-xl bg-white/[0.04] border border-white/10 text-sm text-white placeholder:text-slate-500 focus:outline-none focus:border-violet-500/50"
          />
        </div>
      </div>

      {/* Console Cards */}
      {filteredConsoles.length === 0 ? (
        <div className="p-10 rounded-2xl bg-white/[0.02] border border-white/8 text-center text-sm text-slate-400">
          Aucune console ne correspond à ce filtre.
        </div>
      ) : (
        <div className="grid grid-cols-1 xl:grid-cols-2 gap-5">
          {filteredConsoles.map((consoleItem) => {
            const stBadge = consoleStatusBadge(consoleItem.status);
            return (
              <section
                key={consoleItem.system_id}
                className="rounded-2xl bg-white/[0.03] border border-white/8 overflow-hidden flex flex-col"
              >
                {/* Accent bar */}
                <div
                  className="h-1 w-full"
                  style={{ backgroundColor: consoleItem.accent_color }}
                />

                {/* Card Header */}
                <div className="p-5 pb-4 flex items-start justify-between gap-4">
                  <div className="flex items-center gap-3.5 min-w-0">
                    <div
                      className="w-16 h-12 rounded-xl bg-slate-950/70 border border-white/10 flex items-center justify-center shrink-0 p-1.5"
                      style={{
                        boxShadow: `0 0 24px -8px ${consoleItem.accent_color}`,
                      }}
                    >
                      <ConsoleArtwork
                        systemId={consoleItem.system_id}
                        accentColor={consoleItem.accent_color}
                        className="w-full h-full"
                      />
                    </div>
                    <div className="min-w-0">
                      <div className="flex items-center gap-2 flex-wrap">
                        <h2 className="font-display font-bold text-base text-white truncate">
                          {consoleItem.name}
                        </h2>
                        <span
                          className={`px-2 py-0.5 rounded-full text-[10px] font-bold border ${stBadge.className}`}
                        >
                          {stBadge.label}
                        </span>
                      </div>
                      <div className="text-xs text-slate-400 mt-0.5 flex items-center gap-2 flex-wrap">
                        <span>{consoleItem.manufacturer}</span>
                        <span>•</span>
                        <span>
                          {consoleItem.present_count}/{consoleItem.total_slots} fichier(s)
                        </span>
                        {consoleItem.total_size_bytes > 0 && (
                          <>
                            <span>•</span>
                            <span>{formatBytes(consoleItem.total_size_bytes)}</span>
                          </>
                        )}
                      </div>
                    </div>
                  </div>
                </div>

                {/* Deployment Plan Box */}
                <div className="mx-5 mb-4 p-3 rounded-xl bg-slate-950/60 border border-white/8 space-y-1.5">
                  <div className="flex items-center gap-2 text-xs font-semibold text-violet-300">
                    <FolderOpen className="w-3.5 h-3.5 shrink-0" />
                    <span>Plan de déploiement</span>
                  </div>
                  <div className="text-xs font-mono text-slate-200 break-words">
                    {consoleItem.deployment_path}
                  </div>
                  <div className="text-[11px] text-slate-400 flex items-start gap-1.5 leading-relaxed">
                    <Info className="w-3.5 h-3.5 shrink-0 mt-0.5 text-slate-500" />
                    <span>{consoleItem.emulator_notes}</span>
                  </div>
                </div>

                {/* Slots List */}
                <div className="px-5 pb-5 space-y-2.5 flex-1">
                  {consoleItem.slots.map((slot: BiosSlotSummary) => {
                    const kb = kindBadge(slot.kind);
                    const slotKey = `${consoleItem.system_id}:${slot.slot_id}`;
                    const isUploadingThis = uploadingSlotKey === slotKey;
                    const f = slot.file;
                    const vb = f ? verificationBadge(f.verification_status) : null;

                    return (
                      <div
                        key={slot.slot_id}
                        className={`p-3.5 rounded-xl border transition ${
                          f
                            ? 'bg-white/[0.03] border-white/10'
                            : 'bg-slate-950/35 border-white/6 border-dashed'
                        }`}
                      >
                        {/* Top row: Label + badges */}
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex flex-wrap items-center gap-1.5 min-w-0">
                            <span
                              className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-md border text-[10px] font-bold ${kb.className}`}
                            >
                              {kb.icon}
                              {kb.label}
                            </span>
                            <span
                              className={`px-1.5 py-0.5 rounded-md border text-[10px] font-bold ${regionBadgeClass(
                                f?.detected_region || slot.region
                              )}`}
                            >
                              {f?.detected_region || slot.region}
                            </span>
                            <span
                              className={`px-1.5 py-0.5 rounded-md text-[10px] font-semibold ${
                                slot.required
                                  ? 'bg-rose-500/10 text-rose-300 border border-rose-500/25'
                                  : 'bg-white/5 text-slate-400 border border-white/10'
                              }`}
                            >
                              {slot.required ? 'Requis' : 'Optionnel'}
                            </span>
                            <span className="text-xs font-semibold text-white truncate">
                              {slot.label}
                            </span>
                          </div>

                          {vb && (
                            <span
                              className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full border text-[10px] font-semibold shrink-0 ${vb.className}`}
                            >
                              {vb.icon}
                              {vb.label}
                            </span>
                          )}
                        </div>

                        {/* File present details OR missing upload CTA */}
                        {f ? (
                          <div className="mt-2.5 space-y-2">
                            <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-slate-300">
                              <span className="font-mono text-white">{f.filename}</span>
                              <span className="text-slate-400">{formatBytes(f.file_size)}</span>
                              {f.detected_version && (
                                <span className="px-1.5 py-0.5 rounded bg-violet-500/15 text-violet-200 font-medium">
                                  {f.detected_version}
                                </span>
                              )}
                              {f.detected_languages && (
                                <span className="text-slate-400">
                                  Langues : {f.detected_languages}
                                </span>
                              )}
                              {f.md5 && (
                                <span
                                  className="font-mono text-slate-400 cursor-help"
                                  title={`MD5 complet : ${f.md5}${
                                    f.sha1 ? `\nSHA1 : ${f.sha1}` : ''
                                  }${f.crc32 ? `\nCRC32 : ${f.crc32}` : ''}`}
                                >
                                  MD5: {f.md5.slice(0, 10)}…
                                </span>
                              )}
                            </div>

                            {f.extra_info && (
                              <div className="text-[11px] text-cyan-200/90 bg-cyan-500/5 border border-cyan-500/20 rounded-lg px-2.5 py-1">
                                {f.extra_info}
                              </div>
                            )}

                            <div className="flex flex-wrap items-center gap-2 pt-0.5">
                              {canDownload && (
                                <a
                                  href={api.biosDownloadUrl(f.id)}
                                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-[11px] font-medium text-slate-200 transition"
                                >
                                  <Download className="w-3 h-3" />
                                  Télécharger
                                </a>
                              )}
                              {(canImport || isAdmin) && (
                                <button
                                  type="button"
                                  disabled={isUploadingThis}
                                  onClick={() =>
                                    triggerSlotUpload(consoleItem.system_id, slot.slot_id)
                                  }
                                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-[11px] font-medium text-slate-300 transition cursor-pointer disabled:opacity-50"
                                >
                                  {isUploadingThis ? (
                                    <Loader2 className="w-3 h-3 animate-spin" />
                                  ) : (
                                    <Upload className="w-3 h-3" />
                                  )}
                                  Remplacer
                                </button>
                              )}
                              {isAdmin && (
                                <button
                                  type="button"
                                  disabled={deletingId === f.id}
                                  onClick={() => handleDelete(f.id, f.filename)}
                                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-rose-500/10 hover:bg-rose-500/20 border border-rose-500/25 text-[11px] font-medium text-rose-300 transition cursor-pointer disabled:opacity-50"
                                >
                                  {deletingId === f.id ? (
                                    <Loader2 className="w-3 h-3 animate-spin" />
                                  ) : (
                                    <Trash2 className="w-3 h-3" />
                                  )}
                                  Supprimer
                                </button>
                              )}
                            </div>
                          </div>
                        ) : (
                          <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2">
                            <div className="text-[11px] text-slate-500 font-mono">
                              Attendu : {slot.expected_filename}
                              {slot.expected_size ? ` (${formatBytes(slot.expected_size)})` : ''}
                            </div>
                            {(canImport || isAdmin) && (
                              <button
                                type="button"
                                disabled={isUploadingThis}
                                onClick={() =>
                                  triggerSlotUpload(consoleItem.system_id, slot.slot_id)
                                }
                                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-violet-600/20 hover:bg-violet-600/35 border border-violet-500/40 text-xs font-semibold text-violet-200 transition cursor-pointer disabled:opacity-50"
                              >
                                {isUploadingThis ? (
                                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                                ) : (
                                  <Upload className="w-3.5 h-3.5" />
                                )}
                                Importer dans cet emplacement
                              </button>
                            )}
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              </section>
            );
          })}
        </div>
      )}
    </div>
  );
};
