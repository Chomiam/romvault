import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowDownToLine,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Clock,
  GitBranch,
  Layers,
  Loader2,
  Package,
  RefreshCw,
  Server,
  ShieldAlert,
  Sparkles,
  Terminal,
  X,
  XCircle,
} from 'lucide-react';
import { api, formatBytes } from '../api';
import type { DockerUpdateStatus } from '../types';

export const UPDATE_SYNC_EVENT = 'romvault:docker-update-sync';

export interface UpdateSyncDetail {
  status?: DockerUpdateStatus;
  openModal?: boolean;
}

export function emitUpdateSync(detail: UpdateSyncDetail): void {
  window.dispatchEvent(new CustomEvent<UpdateSyncDetail>(UPDATE_SYNC_EVENT, { detail }));
}

interface Props {
  isAdmin: boolean;
}

function shortDigest(digest: string | null | undefined): string {
  if (!digest) return '—';
  const clean = digest.replace(/^sha256:/, '');
  return `sha256:${clean.slice(0, 12)}`;
}

function formatDateTime(iso: string | null | undefined): string {
  if (!iso) return 'Jamais';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString('fr-FR', {
    day: '2-digit',
    month: '2-digit',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

export const UpdateFloatingWidget: React.FC<Props> = ({ isAdmin }) => {
  const [updateStatus, setUpdateStatus] = useState<DockerUpdateStatus | null>(null);
  const [modalOpen, setModalOpen] = useState(false);
  const [checking, setChecking] = useState(false);
  const [applying, setApplying] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [logsExpanded, setLogsExpanded] = useState(true);
  const [errorDismissed, setErrorDismissed] = useState(false);

  // Reconnection tracking once the container starts restarting
  const [reconnecting, setReconnecting] = useState(false);
  const [sawDisconnect, setSawDisconnect] = useState(false);
  const [reconnected, setReconnected] = useState(false);
  const [elapsedSecs, setElapsedSecs] = useState(0);
  const sawDisconnectRef = useRef(false);
  const logsEndRef = useRef<HTMLDivElement | null>(null);

  const markDisconnected = useCallback((disconnected: boolean) => {
    sawDisconnectRef.current = disconnected;
    setSawDisconnect(disconnected);
  }, []);

  const isPulling = updateStatus?.status === 'pulling';
  const isRestarting = updateStatus?.status === 'restarting' || reconnecting;
  const isInProgress = isPulling || isRestarting || reconnected;
  const hasServerError = updateStatus?.status === 'error' && Boolean(updateStatus.error);

  const fetchStatus = useCallback(async () => {
    if (!isAdmin) return;
    try {
      const st = await api.getUpdateStatus();
      setUpdateStatus(st);
      if (st.status === 'error' && st.error) {
        setErrorDismissed(false);
      }
      if (st.status === 'restarting') {
        setReconnecting(true);
      }
    } catch {
      // Ignore transient poll errors unless we are actively updating
    }
  }, [isAdmin]);

  // Initial load + 5-minute background poll when idle
  useEffect(() => {
    if (!isAdmin) return;
    fetchStatus();
    const timer = window.setInterval(() => {
      fetchStatus();
    }, 300_000);
    return () => window.clearInterval(timer);
  }, [isAdmin, fetchStatus]);

  // Sync with SettingsView when user checks or triggers update from Settings
  useEffect(() => {
    if (!isAdmin) return;
    const handler = (ev: Event) => {
      const custom = ev as CustomEvent<UpdateSyncDetail>;
      if (custom.detail?.status) {
        setUpdateStatus(custom.detail.status);
        if (custom.detail.status.status === 'restarting') {
          setReconnecting(true);
        }
        if (custom.detail.status.status === 'error') {
          setErrorDismissed(false);
        }
      }
      if (custom.detail?.openModal) {
        setActionError(null);
        setModalOpen(true);
      }
    };
    window.addEventListener(UPDATE_SYNC_EVENT, handler);
    return () => window.removeEventListener(UPDATE_SYNC_EVENT, handler);
  }, [isAdmin]);

  // Fast 1.2s polling while pulling
  useEffect(() => {
    if (!isAdmin || !isPulling) return;
    let cancelled = false;
    const timer = window.setInterval(async () => {
      try {
        const next = await api.getUpdateStatus();
        if (cancelled) return;
        setUpdateStatus(next);
        emitUpdateSync({ status: next });
        if (next.status === 'restarting') {
          setReconnecting(true);
          markDisconnected(false);
        }
      } catch {
        // Container might already be stopping right as pull finishes
        if (!cancelled) {
          setReconnecting(true);
          markDisconnected(true);
        }
      }
    }, 1200);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [isAdmin, isPulling, markDisconnected]);

  // Auto-scroll pull logs console
  useEffect(() => {
    if (logsExpanded && logsEndRef.current) {
      logsEndRef.current.scrollIntoView({ behavior: 'smooth' });
    }
  }, [updateStatus?.pull_logs, logsExpanded]);

  // Elapsed timer during restart / reconnection
  useEffect(() => {
    if (!isRestarting || reconnected) {
      setElapsedSecs(0);
      return;
    }
    const timer = window.setInterval(() => {
      setElapsedSecs((s) => s + 1);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [isRestarting, reconnected]);

  // Automatic reconnection loop every 2s during container restart
  useEffect(() => {
    if (!isAdmin || !isRestarting || reconnected) return;
    let cancelled = false;

    const ping = async () => {
      try {
        const res = await fetch('/api/auth/status', {
          credentials: 'include',
          cache: 'no-store',
        });
        if (!res.ok) {
          markDisconnected(true);
          return;
        }
        if (sawDisconnectRef.current) {
          if (!cancelled) {
            setReconnected(true);
            window.setTimeout(() => {
              window.location.reload();
            }, 1500);
          }
          return;
        }

        // Server responded without an observed disconnect: inspect update status
        // to see if the new container already came up or if the helper failed before stopping.
        try {
          const st = await api.getUpdateStatus();
          if (cancelled) return;
          setUpdateStatus(st);
          if (st.status === 'error') {
            setReconnecting(false);
            markDisconnected(false);
            setErrorDismissed(false);
          } else if (st.status === 'idle' && !st.started_at) {
            // Fresh container memory => swap succeeded very quickly!
            setReconnected(true);
            window.setTimeout(() => {
              window.location.reload();
            }, 1500);
          }
        } catch {
          markDisconnected(true);
        }
      } catch {
        markDisconnected(true);
      }
    };

    const timer = window.setInterval(ping, 2000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [isAdmin, isRestarting, reconnected, markDisconnected]);

  const handleRecheck = async () => {
    setChecking(true);
    setActionError(null);
    try {
      const fresh = await api.checkForUpdate();
      setUpdateStatus(fresh);
      emitUpdateSync({ status: fresh });
    } catch (e) {
      setActionError(e instanceof Error ? e.message : 'Erreur lors de la vérification');
    } finally {
      setChecking(false);
    }
  };

  const handleApply = async () => {
    setApplying(true);
    setActionError(null);
    setErrorDismissed(false);
    setReconnecting(false);
    setReconnected(false);
    markDisconnected(false);
    try {
      const started = await api.applyDockerUpdate();
      setUpdateStatus(started);
      emitUpdateSync({ status: started });
    } catch (e) {
      setActionError(
        e instanceof Error ? e.message : 'Impossible de lancer la mise à jour Docker'
      );
    } finally {
      setApplying(false);
    }
  };

  if (!isAdmin) {
    return null;
  }

  const showFloatingButton =
    Boolean(updateStatus) &&
    (Boolean(updateStatus?.update_available) ||
      isInProgress ||
      (hasServerError && !errorDismissed));

  if (!showFloatingButton && !modalOpen) {
    return null;
  }

  // Determine 3-step stepper state
  const step1Done = isRestarting || reconnected;
  const step1Active = isPulling;
  const step2Done = reconnected || (isRestarting && sawDisconnect);
  const step2Active = isRestarting && !sawDisconnect && !reconnected;
  const step3Done = reconnected;
  const step3Active = isRestarting && sawDisconnect && !reconnected;

  return (
    <>
      {/* Persistent Bottom-Left Admin Update Floating Pill */}
      {showFloatingButton && (
        <div className="fixed bottom-4 left-4 lg:bottom-[60px] lg:left-3 z-40 max-w-[232px]">
          <button
            type="button"
            onClick={() => {
              setActionError(null);
              setModalOpen(true);
            }}
            className={`group w-full flex items-center gap-2.5 pl-3 pr-3.5 py-2.5 rounded-2xl bg-[#0b1020]/95 backdrop-blur-xl border shadow-2xl transition-all hover:scale-[1.02] cursor-pointer text-left ${
              isPulling
                ? 'border-cyan-500/55 shadow-[0_8px_28px_rgba(6,182,212,0.32)]'
                : isRestarting || reconnected
                ? 'border-amber-500/55 shadow-[0_8px_28px_rgba(245,158,11,0.28)]'
                : hasServerError
                ? 'border-rose-500/55 shadow-[0_8px_28px_rgba(244,63,94,0.28)]'
                : 'border-emerald-500/50 shadow-[0_8px_30px_rgba(16,185,129,0.28)]'
            }`}
            title="Gérer la mise à jour Docker RomVault"
          >
            <div
              className={`relative w-8 h-8 rounded-xl flex items-center justify-center shrink-0 ${
                isPulling
                  ? 'bg-cyan-500/20 border border-cyan-500/35 text-cyan-300'
                  : isRestarting || reconnected
                  ? 'bg-amber-500/20 border border-amber-500/35 text-amber-300'
                  : hasServerError
                  ? 'bg-rose-500/20 border border-rose-500/35 text-rose-300'
                  : 'bg-gradient-to-br from-emerald-500/25 to-cyan-500/25 border border-emerald-400/40 text-emerald-300'
              }`}
            >
              {isPulling ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : reconnected ? (
                <CheckCircle2 className="w-4 h-4 text-emerald-400" />
              ) : isRestarting ? (
                <RefreshCw className="w-4 h-4 animate-spin" />
              ) : hasServerError ? (
                <AlertTriangle className="w-4 h-4" />
              ) : (
                <ArrowDownToLine className="w-4 h-4" />
              )}
              {!isInProgress && !hasServerError && (
                <span className="absolute -top-1 -right-1 flex h-2.5 w-2.5">
                  <span className="animate-ping absolute inline-flex h-full w-full rounded-full bg-emerald-400 opacity-75" />
                  <span className="relative inline-flex rounded-full h-2.5 w-2.5 bg-emerald-400" />
                </span>
              )}
            </div>

            <div className="min-w-0 flex-1 leading-tight">
              <div className="text-xs font-bold text-white truncate">
                {reconnected
                  ? 'Mise à jour prête !'
                  : isPulling
                  ? `Téléchargement ${updateStatus?.pull_progress_pct ?? 0}%`
                  : isRestarting
                  ? 'Redémarrage…'
                  : hasServerError
                  ? 'Échec mise à jour'
                  : 'Mise à jour disponible'}
              </div>
              <div className="text-[10px] text-slate-400 truncate flex items-center gap-1 mt-0.5">
                {isPulling ? (
                  <span className="font-mono text-cyan-300">
                    {updateStatus?.pull_layers_total
                      ? `${updateStatus.pull_layers_done}/${updateStatus.pull_layers_total} couches`
                      : 'Forgejo'}
                  </span>
                ) : isRestarting ? (
                  <span className="font-mono text-amber-300">Reconnexion ({elapsedSecs}s)</span>
                ) : hasServerError ? (
                  <span className="text-rose-300">Cliquer pour détails</span>
                ) : (
                  <>
                    <Sparkles className="w-2.5 h-2.5 text-emerald-400 shrink-0" />
                    <span className="truncate font-mono text-emerald-300/90">
                      {updateStatus?.latest_commit_sha
                        ? `Forgejo • ${updateStatus.latest_commit_sha}`
                        : 'Nouvelle image Forgejo'}
                    </span>
                  </>
                )}
              </div>
            </div>
          </button>
        </div>
      )}

      {/* Validation & Live Progress Modal */}
      {modalOpen && updateStatus && (
        <div
          className="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-md flex items-center justify-center p-4"
          onClick={() => {
            if (!isInProgress) setModalOpen(false);
          }}
        >
          <div
            className="w-full max-w-xl rounded-3xl bg-[#0b1020] border border-white/12 shadow-2xl overflow-hidden"
            onClick={(e) => e.stopPropagation()}
          >
            {/* Luminous top bar */}
            <div
              className={`h-1 w-full ${
                reconnected
                  ? 'bg-emerald-500'
                  : hasServerError
                  ? 'bg-rose-500'
                  : isInProgress
                  ? 'bg-gradient-to-r from-cyan-400 via-violet-500 to-emerald-400'
                  : 'bg-gradient-to-r from-emerald-500 via-cyan-400 to-indigo-500'
              }`}
            />

            {/* Header */}
            <div className="px-6 py-4 border-b border-white/8 flex items-center justify-between gap-3">
              <div className="flex items-center gap-3 min-w-0">
                <div
                  className={`w-10 h-10 rounded-xl flex items-center justify-center shrink-0 ${
                    hasServerError
                      ? 'bg-rose-500/15 border border-rose-500/35 text-rose-400'
                      : 'bg-emerald-500/15 border border-emerald-500/35 text-emerald-400'
                  }`}
                >
                  {isInProgress ? (
                    <Loader2 className="w-5 h-5 animate-spin text-cyan-400" />
                  ) : hasServerError ? (
                    <XCircle className="w-5 h-5" />
                  ) : (
                    <Package className="w-5 h-5" />
                  )}
                </div>
                <div className="min-w-0">
                  <h2 className="text-base font-bold text-white truncate">
                    {reconnected
                      ? 'Mise à jour appliquée !'
                      : isInProgress
                      ? 'Mise à jour Docker en cours'
                      : hasServerError
                      ? 'Erreur lors de la mise à jour'
                      : updateStatus.update_available
                      ? 'Mise à jour RomVault disponible'
                      : 'État des mises à jour RomVault'}
                  </h2>
                  <p className="text-[11px] font-mono text-slate-400 truncate">
                    {updateStatus.image}
                  </p>
                </div>
              </div>

              {!isInProgress && (
                <button
                  type="button"
                  onClick={() => setModalOpen(false)}
                  className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 transition cursor-pointer"
                  title="Fermer"
                >
                  <X className="w-5 h-5" />
                </button>
              )}
            </div>

            {/* Body */}
            <div className="p-6 space-y-5 max-h-[80vh] overflow-y-auto">
              {/* LIVE PROGRESS VIEW */}
              {isInProgress ? (
                <div className="space-y-5">
                  {/* 3-Step Stepper */}
                  <div className="grid grid-cols-3 gap-2">
                    <StepBadge
                      num={1}
                      label="Téléchargement"
                      active={step1Active}
                      done={step1Done}
                    />
                    <StepBadge
                      num={2}
                      label="Redémarrage"
                      active={step2Active}
                      done={step2Done}
                    />
                    <StepBadge
                      num={3}
                      label="Reconnexion"
                      active={step3Active}
                      done={step3Done}
                    />
                  </div>

                  {/* Phase 1: Pulling */}
                  {isPulling && (
                    <div className="space-y-3">
                      <div className="flex items-center justify-between text-xs">
                        <span className="text-slate-300 font-medium truncate pr-2">
                          {updateStatus.stage_detail || 'Téléchargement des couches Docker…'}
                        </span>
                        <span className="font-mono font-bold text-cyan-300 shrink-0">
                          {updateStatus.pull_progress_pct}%
                        </span>
                      </div>

                      <div className="h-3 rounded-full bg-slate-950 border border-white/10 overflow-hidden">
                        <div
                          className="h-full rounded-full bg-gradient-to-r from-cyan-500 via-violet-500 to-emerald-400 transition-all duration-300"
                          style={{
                            width: `${Math.max(4, updateStatus.pull_progress_pct)}%`,
                          }}
                        />
                      </div>

                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-slate-400 font-mono">
                        <span className="flex items-center gap-1.5">
                          <Layers className="w-3.5 h-3.5 text-cyan-400" />
                          {updateStatus.pull_layers_done} / {updateStatus.pull_layers_total} couches
                        </span>
                        {updateStatus.pull_bytes_total > 0 && (
                          <span>
                            {formatBytes(updateStatus.pull_bytes_done)} /{' '}
                            {formatBytes(updateStatus.pull_bytes_total)}
                          </span>
                        )}
                      </div>

                      {/* Collapsible Docker pull logs console */}
                      <div className="rounded-xl bg-slate-950/90 border border-white/10 overflow-hidden">
                        <button
                          type="button"
                          onClick={() => setLogsExpanded((v) => !v)}
                          className="w-full px-3 py-2 flex items-center justify-between text-[11px] text-slate-400 hover:text-slate-200 border-b border-white/8 cursor-pointer"
                        >
                          <span className="flex items-center gap-1.5 font-mono">
                            <Terminal className="w-3.5 h-3.5 text-emerald-400" />
                            Journal Docker pull ({updateStatus.pull_logs.length})
                          </span>
                          {logsExpanded ? (
                            <ChevronUp className="w-3.5 h-3.5" />
                          ) : (
                            <ChevronDown className="w-3.5 h-3.5" />
                          )}
                        </button>
                        {logsExpanded && (
                          <div className="p-3 max-h-40 overflow-y-auto font-mono text-[11px] leading-relaxed text-slate-300 space-y-0.5">
                            {updateStatus.pull_logs.length === 0 ? (
                              <div className="text-slate-500">
                                Connexion au registre Forgejo…
                              </div>
                            ) : (
                              updateStatus.pull_logs.map((line, idx) => (
                                <div key={`${idx}-${line}`} className="truncate">
                                  <span className="text-slate-600 mr-2">&gt;</span>
                                  {line}
                                </div>
                              ))
                            )}
                            <div ref={logsEndRef} />
                          </div>
                        )}
                      </div>
                    </div>
                  )}

                  {/* Phase 2 & 3: Restarting & Reconnecting */}
                  {isRestarting && !reconnected && (
                    <div className="p-5 rounded-2xl bg-slate-950/70 border border-amber-500/25 text-center space-y-3">
                      <div className="w-12 h-12 rounded-2xl bg-amber-500/15 border border-amber-500/30 flex items-center justify-center mx-auto">
                        <RefreshCw className="w-6 h-6 text-amber-400 animate-spin" />
                      </div>
                      <div className="space-y-1">
                        <div className="text-sm font-bold text-white">
                          {sawDisconnect
                            ? 'En attente du nouveau conteneur RomVault…'
                            : 'Redémarrage du conteneur Docker en cours…'}
                        </div>
                        <p className="text-xs text-slate-400">
                          Vérification automatique de la reconnexion toutes les 2 secondes (
                          <span className="font-mono text-amber-300">{elapsedSecs}s</span>).
                          Ne fermez pas cette fenêtre.
                        </p>
                      </div>
                    </div>
                  )}

                  {/* Reconnected Success */}
                  {reconnected && (
                    <div className="p-5 rounded-2xl bg-emerald-500/12 border border-emerald-500/35 text-center space-y-3">
                      <div className="w-12 h-12 rounded-2xl bg-emerald-500/20 border border-emerald-500/40 flex items-center justify-center mx-auto">
                        <CheckCircle2 className="w-6 h-6 text-emerald-400" />
                      </div>
                      <div className="space-y-1">
                        <div className="text-sm font-bold text-emerald-200">
                          Mise à jour appliquée ! Rechargement…
                        </div>
                        <p className="text-xs text-emerald-300/80">
                          Le nouveau conteneur RomVault répond correctement.
                        </p>
                      </div>
                    </div>
                  )}
                </div>
              ) : hasServerError ? (
                /* ERROR VIEW */
                <div className="space-y-4">
                  <div className="p-4 rounded-2xl bg-rose-500/12 border border-rose-500/35 text-rose-200 text-xs space-y-2">
                    <div className="flex items-center gap-2 font-bold text-sm text-rose-300">
                      <AlertTriangle className="w-4 h-4 shrink-0" />
                      La mise à jour n&apos;a pas pu aboutir
                    </div>
                    <p className="font-mono text-[11px] leading-relaxed break-words">
                      {updateStatus.error}
                    </p>
                  </div>

                  {actionError && (
                    <div className="px-3.5 py-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 text-rose-300 text-xs">
                      {actionError}
                    </div>
                  )}

                  <div className="flex items-center justify-end gap-2.5 pt-1">
                    <button
                      type="button"
                      onClick={() => {
                        setErrorDismissed(true);
                        setModalOpen(false);
                      }}
                      className="px-4 py-2.5 rounded-xl bg-white/6 hover:bg-white/12 border border-white/10 text-slate-300 text-sm font-semibold transition cursor-pointer"
                    >
                      Fermer
                    </button>
                    {updateStatus.docker_available && (
                      <button
                        type="button"
                        onClick={handleApply}
                        disabled={applying}
                        className="px-4 py-2.5 rounded-xl bg-gradient-to-r from-emerald-600 to-cyan-600 hover:from-emerald-500 hover:to-cyan-500 text-white text-sm font-semibold flex items-center gap-2 transition cursor-pointer disabled:opacity-50"
                      >
                        {applying ? (
                          <Loader2 className="w-4 h-4 animate-spin" />
                        ) : (
                          <RefreshCw className="w-4 h-4" />
                        )}
                        Réessayer
                      </button>
                    )}
                  </div>
                </div>
              ) : (
                /* CONFIRMATION VIEW */
                <div className="space-y-4">
                  {/* Current vs Remote digest comparison */}
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <div className="p-3.5 rounded-2xl bg-slate-950/70 border border-white/8 space-y-1.5">
                      <div className="text-[10px] font-semibold uppercase tracking-wider text-slate-500">
                        Version actuelle
                      </div>
                      <div className="text-sm font-bold text-white flex items-center gap-2">
                        <span>v{updateStatus.current_version}</span>
                        <span className="px-1.5 py-0.5 rounded bg-white/8 text-[10px] font-mono text-slate-300">
                          {updateStatus.current_git_sha}
                        </span>
                      </div>
                      <div className="text-[11px] font-mono text-slate-400 truncate">
                        {shortDigest(updateStatus.current_digest)}
                      </div>
                      {updateStatus.current_created && (
                        <div className="text-[10px] text-slate-500">
                          {formatDateTime(updateStatus.current_created)}
                        </div>
                      )}
                    </div>

                    <div className="p-3.5 rounded-2xl bg-emerald-500/8 border border-emerald-500/25 space-y-1.5">
                      <div className="text-[10px] font-semibold uppercase tracking-wider text-emerald-400">
                        Image Forgejo disponible
                      </div>
                      <div className="text-sm font-bold text-emerald-200 flex items-center gap-2">
                        <span>
                          {updateStatus.registry_image_published ? 'Prête' : 'Non publiée'}
                        </span>
                        {updateStatus.latest_commit_sha && (
                          <span className="px-1.5 py-0.5 rounded bg-emerald-500/20 text-[10px] font-mono text-emerald-300">
                            {updateStatus.latest_commit_sha}
                          </span>
                        )}
                      </div>
                      <div className="text-[11px] font-mono text-emerald-300/90 truncate">
                        {shortDigest(updateStatus.remote_digest)}
                      </div>
                      {updateStatus.remote_created && (
                        <div className="text-[10px] text-emerald-300/70">
                          {formatDateTime(updateStatus.remote_created)}
                        </div>
                      )}
                    </div>
                  </div>

                  {/* Latest Forgejo commit preview */}
                  {updateStatus.latest_commit_message && (
                    <div className="p-3.5 rounded-2xl bg-slate-950/60 border border-white/8 space-y-1.5">
                      <div className="flex items-center justify-between gap-2 text-[11px] text-slate-400">
                        <span className="flex items-center gap-1.5 font-semibold text-slate-300">
                          <GitBranch className="w-3.5 h-3.5 text-cyan-400" />
                          Dernier commit Forgejo
                        </span>
                        {updateStatus.latest_commit_date && (
                          <span className="text-[10px] text-slate-500">
                            {formatDateTime(updateStatus.latest_commit_date)}
                          </span>
                        )}
                      </div>
                      <div className="text-xs text-slate-200 leading-relaxed flex items-start gap-2">
                        {updateStatus.latest_commit_sha && (
                          <span className="px-1.5 py-0.5 rounded bg-cyan-500/15 border border-cyan-500/25 text-cyan-300 font-mono text-[10px] shrink-0 mt-0.5">
                            {updateStatus.latest_commit_sha}
                          </span>
                        )}
                        <span className="break-words">{updateStatus.latest_commit_message}</span>
                      </div>
                    </div>
                  )}

                  {/* Last checked + recheck button */}
                  <div className="flex items-center justify-between gap-2 text-xs text-slate-400 px-1">
                    <span className="flex items-center gap-1.5">
                      <Clock className="w-3.5 h-3.5 text-slate-500" />
                      Dernière vérif. : {formatDateTime(updateStatus.last_checked_at)}
                    </span>
                    <button
                      type="button"
                      onClick={handleRecheck}
                      disabled={checking}
                      className="px-2.5 py-1 rounded-lg bg-white/6 hover:bg-white/12 border border-white/10 text-slate-200 text-[11px] font-semibold flex items-center gap-1.5 transition cursor-pointer disabled:opacity-50"
                    >
                      <RefreshCw className={`w-3 h-3 ${checking ? 'animate-spin' : ''}`} />
                      Revérifier maintenant
                    </button>
                  </div>

                  {/* Docker Socket Warning when unavailable */}
                  {!updateStatus.docker_available && (
                    <div className="p-3.5 rounded-2xl bg-amber-500/12 border border-amber-500/35 text-amber-200 text-xs space-y-1.5">
                      <div className="flex items-center gap-2 font-bold text-amber-300">
                        <ShieldAlert className="w-4 h-4 shrink-0" />
                        Socket Docker non accessible
                      </div>
                      <p className="text-[11px] leading-relaxed text-amber-200/90">
                        {updateStatus.docker_error ||
                          "Montez /var/run/docker.sock:/var/run/docker.sock et configurez group_add (DOCKER_GID) dans docker-compose.yml pour activer l'application automatique."}
                      </p>
                    </div>
                  )}

                  {/* Safe restart info notice */}
                  <div className="p-3.5 rounded-2xl bg-cyan-500/8 border border-cyan-500/25 text-cyan-100/90 text-xs flex items-start gap-2.5">
                    <Server className="w-4 h-4 text-cyan-400 shrink-0 mt-0.5" />
                    <p className="leading-relaxed">
                      RomVault va télécharger la nouvelle image puis redémarrer le conteneur
                      pendant quelques secondes. Vos données (<code>/data</code>) et vos ROMs (
                      <code>/roms</code>) sont intégralement préservées. Un rollback automatique
                      restaure l&apos;ancienne version en cas d&apos;anomalie.
                    </p>
                  </div>

                  {actionError && (
                    <div className="px-3.5 py-2.5 rounded-xl bg-rose-500/12 border border-rose-500/35 text-rose-300 text-xs">
                      {actionError}
                    </div>
                  )}

                  {/* Footer action buttons */}
                  <div className="flex flex-wrap items-center justify-end gap-2.5 pt-2 border-t border-white/8">
                    <button
                      type="button"
                      onClick={() => setModalOpen(false)}
                      className="px-4 py-2.5 rounded-xl bg-white/6 hover:bg-white/12 border border-white/10 text-slate-300 text-sm font-semibold transition cursor-pointer"
                    >
                      Annuler
                    </button>
                    <button
                      type="button"
                      onClick={handleApply}
                      disabled={
                        applying ||
                        !updateStatus.docker_available ||
                        !updateStatus.registry_image_published
                      }
                      className="px-5 py-2.5 rounded-xl bg-gradient-to-r from-emerald-600 to-cyan-600 hover:from-emerald-500 hover:to-cyan-500 text-white text-sm font-semibold flex items-center gap-2 shadow-lg shadow-emerald-500/20 transition cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed"
                    >
                      {applying ? (
                        <Loader2 className="w-4 h-4 animate-spin" />
                      ) : (
                        <ArrowDownToLine className="w-4 h-4" />
                      )}
                      Télécharger et appliquer la mise à jour
                    </button>
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </>
  );
};

const StepBadge: React.FC<{
  num: number;
  label: string;
  active: boolean;
  done: boolean;
}> = ({ num, label, active, done }) => (
  <div
    className={`px-2.5 py-2 rounded-xl border text-center transition ${
      done
        ? 'bg-emerald-500/15 border-emerald-500/35 text-emerald-300'
        : active
        ? 'bg-cyan-500/15 border-cyan-500/45 text-cyan-200'
        : 'bg-slate-950/60 border-white/8 text-slate-500'
    }`}
  >
    <div className="flex items-center justify-center gap-1.5 text-[11px] font-bold">
      {done ? (
        <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
      ) : active ? (
        <Loader2 className="w-3.5 h-3.5 text-cyan-300 animate-spin shrink-0" />
      ) : (
        <span className="w-4 h-4 rounded-full bg-white/8 text-[10px] flex items-center justify-center shrink-0">
          {num}
        </span>
      )}
      <span className="truncate">{label}</span>
    </div>
  </div>
);
