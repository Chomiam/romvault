import React, { useCallback, useEffect, useState } from 'react';
import {
  Activity,
  Ban,
  CheckCircle2,
  Clock,
  Download,
  FileDown,
  KeyRound,
  Loader2,
  LogIn,
  Pencil,
  RefreshCw,
  Search,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  Unlock,
  UploadCloud,
  UserPlus,
  Users,
  X,
} from 'lucide-react';
import { api } from '../api';
import type { AdminOverview, AuditLogEntry, User } from '../types';

interface Props {
  currentUser: User;
  onOpenGame: (gameId: number) => void;
}

function isBlocked(u: User): boolean {
  if (!u.blocked_until) return false;
  if (u.blocked_until.toLowerCase() === 'permanent') return true;
  return new Date(u.blocked_until).getTime() > Date.now();
}

function formatRelative(iso: string): string {
  const diff = Math.floor((Date.now() - new Date(iso).getTime()) / 1000);
  if (diff < 60) return "à l'instant";
  if (diff < 3600) return `il y a ${Math.floor(diff / 60)} min`;
  if (diff < 86400) return `il y a ${Math.floor(diff / 3600)} h`;
  return new Date(iso).toLocaleDateString('fr-FR', {
    day: '2-digit',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
  });
}

const ACTION_META: Record<string, { label: string; color: string; icon: React.ReactNode }> = {
  login: {
    label: 'Connexion',
    color: 'text-emerald-300 bg-emerald-500/15 border-emerald-500/30',
    icon: <LogIn className="w-3.5 h-3.5" />,
  },
  login_oidc: {
    label: 'Connexion SSO',
    color: 'text-orange-300 bg-orange-500/15 border-orange-500/30',
    icon: <ShieldCheck className="w-3.5 h-3.5" />,
  },
  oidc_registered: {
    label: 'Inscription SSO',
    color: 'text-orange-300 bg-orange-500/15 border-orange-500/30',
    icon: <UserPlus className="w-3.5 h-3.5" />,
  },
  oidc_auto_linked: {
    label: 'Liaison SSO (e-mail)',
    color: 'text-orange-300 bg-orange-500/15 border-orange-500/30',
    icon: <ShieldCheck className="w-3.5 h-3.5" />,
  },
  oidc_linked: {
    label: 'Liaison SSO',
    color: 'text-orange-300 bg-orange-500/15 border-orange-500/30',
    icon: <ShieldCheck className="w-3.5 h-3.5" />,
  },
  oidc_unlinked: {
    label: 'SSO dissocié',
    color: 'text-rose-300 bg-rose-500/15 border-rose-500/30',
    icon: <ShieldAlert className="w-3.5 h-3.5" />,
  },
  download_rom: {
    label: 'Téléchargement ROM',
    color: 'text-cyan-300 bg-cyan-500/15 border-cyan-500/30',
    icon: <Download className="w-3.5 h-3.5" />,
  },
  download_extra: {
    label: 'Téléchargement Update/DLC',
    color: 'text-sky-300 bg-sky-500/15 border-sky-500/30',
    icon: <Download className="w-3.5 h-3.5" />,
  },
  import_rom: {
    label: 'Importation ROM',
    color: 'text-violet-300 bg-violet-500/15 border-violet-500/30',
    icon: <UploadCloud className="w-3.5 h-3.5" />,
  },
  edit_metadata: {
    label: 'Édition métadonnées',
    color: 'text-amber-300 bg-amber-500/15 border-amber-500/30',
    icon: <Pencil className="w-3.5 h-3.5" />,
  },
  edit_media: {
    label: 'Édition média',
    color: 'text-amber-300 bg-amber-500/15 border-amber-500/30',
    icon: <Pencil className="w-3.5 h-3.5" />,
  },
  scrape_game: {
    label: 'Scraping jeu',
    color: 'text-indigo-300 bg-indigo-500/15 border-indigo-500/30',
    icon: <Activity className="w-3.5 h-3.5" />,
  },
  delete_rom: {
    label: 'Suppression ROM',
    color: 'text-rose-300 bg-rose-500/15 border-rose-500/30',
    icon: <Trash2 className="w-3.5 h-3.5" />,
  },
  user_blocked: {
    label: 'Compte bloqué',
    color: 'text-rose-300 bg-rose-500/15 border-rose-500/30',
    icon: <Ban className="w-3.5 h-3.5" />,
  },
  user_unblocked: {
    label: 'Compte débloqué',
    color: 'text-emerald-300 bg-emerald-500/15 border-emerald-500/30',
    icon: <Unlock className="w-3.5 h-3.5" />,
  },
  user_perms_updated: {
    label: 'Permissions MAJ',
    color: 'text-fuchsia-300 bg-fuchsia-500/15 border-fuchsia-500/30',
    icon: <Shield className="w-3.5 h-3.5" />,
  },
  password_changed: {
    label: 'Mot de passe modifié',
    color: 'text-amber-300 bg-amber-500/15 border-amber-500/30',
    icon: <KeyRound className="w-3.5 h-3.5" />,
  },
  user_created: {
    label: 'Compte créé',
    color: 'text-emerald-300 bg-emerald-500/15 border-emerald-500/30',
    icon: <UserPlus className="w-3.5 h-3.5" />,
  },
  user_deleted: {
    label: 'Compte supprimé',
    color: 'text-rose-300 bg-rose-500/15 border-rose-500/30',
    icon: <Trash2 className="w-3.5 h-3.5" />,
  },
};

export const AdminDashboardView: React.FC<Props> = ({ currentUser, onOpenGame }) => {
  const [overview, setOverview] = useState<AdminOverview | null>(null);
  const [users, setUsers] = useState<User[]>([]);
  const [logs, setLogs] = useState<AuditLogEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [toast, setToast] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Audit filters
  const [filterUser, setFilterUser] = useState('all');
  const [filterCategory, setFilterCategory] = useState('all');
  const [filterSearch, setFilterSearch] = useState('');

  // Create user modal/form
  const [showCreateUser, setShowCreateUser] = useState(false);
  const [newUser, setNewUser] = useState({
    username: '',
    password: '',
    role: 'user',
    can_download: true,
    can_import: false,
    can_edit_metadata: false,
    can_delete: false,
  });

  // Password modal
  const [pwTarget, setPwTarget] = useState<User | null>(null);
  const [newPw, setNewPw] = useState('');

  // Block modal
  const [blockTarget, setBlockTarget] = useState<User | null>(null);
  const [blockDuration, setBlockDuration] = useState<'15' | '60' | '1440' | '10080' | 'permanent'>('60');
  const [blockReason, setBlockReason] = useState('');

  const showToast = (msg: string) => {
    setToast(msg);
    setError(null);
    setTimeout(() => setToast(null), 4000);
  };

  const loadAll = useCallback(async () => {
    setLoading(true);
    try {
      const [ov, us, lg] = await Promise.all([
        api.getAdminOverview(),
        api.listUsers(),
        api.getAuditLogs({
          username: filterUser !== 'all' ? filterUser : undefined,
          category: filterCategory !== 'all' ? filterCategory : undefined,
          search: filterSearch.trim() || undefined,
          limit: 150,
        }),
      ]);
      setOverview(ov);
      setUsers(us);
      setLogs(lg);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Erreur chargement admin');
    } finally {
      setLoading(false);
    }
  }, [filterUser, filterCategory, filterSearch]);

  useEffect(() => {
    loadAll();
  }, [loadAll]);

  const handleTogglePerm = async (
    u: User,
    key: 'can_download' | 'can_import' | 'can_edit_metadata' | 'can_delete'
  ) => {
    if (u.role === 'admin') return;
    try {
      const updated = await api.updateUserPermissions(u.id, {
        can_download: key === 'can_download' ? !u.can_download : u.can_download,
        can_import: key === 'can_import' ? !u.can_import : u.can_import,
        can_edit_metadata:
          key === 'can_edit_metadata' ? !u.can_edit_metadata : u.can_edit_metadata,
        can_delete: key === 'can_delete' ? !u.can_delete : u.can_delete,
      });
      setUsers((prev) => prev.map((x) => (x.id === u.id ? updated : x)));
      showToast(`Permissions de ${u.username} mises à jour.`);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Erreur permissions');
    }
  };

  const handleCreateUser = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      await api.createUser(newUser.username, newUser.password, newUser.role, {
        can_download: newUser.can_download,
        can_import: newUser.can_import,
        can_edit_metadata: newUser.can_edit_metadata,
        can_delete: newUser.can_delete,
      });
      setShowCreateUser(false);
      setNewUser({
        username: '',
        password: '',
        role: 'user',
        can_download: true,
        can_import: false,
        can_edit_metadata: false,
        can_delete: false,
      });
      showToast('Nouvel utilisateur créé !');
      await loadAll();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Erreur création utilisateur');
    }
  };

  const handleConfirmPassword = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!pwTarget) return;
    try {
      await api.updatePassword(pwTarget.id, newPw);
      showToast(`Mot de passe de ${pwTarget.username} modifié !`);
      setPwTarget(null);
      setNewPw('');
      await loadAll();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Erreur modification mot de passe');
    }
  };

  const handleConfirmBlock = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!blockTarget) return;
    try {
      await api.blockUser(blockTarget.id, {
        permanent: blockDuration === 'permanent',
        duration_minutes: blockDuration === 'permanent' ? undefined : parseInt(blockDuration, 10),
        reason: blockReason.trim() || undefined,
      });
      showToast(`Compte ${blockTarget.username} suspendu.`);
      setBlockTarget(null);
      setBlockReason('');
      await loadAll();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Erreur blocage');
    }
  };

  const handleUnblock = async (u: User) => {
    try {
      await api.blockUser(u.id, { unblock: true });
      showToast(`Compte ${u.username} débloqué !`);
      await loadAll();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Erreur déblocage');
    }
  };

  const handleDeleteUser = async (u: User) => {
    if (!window.confirm(`Supprimer définitivement le compte "${u.username}" ?`)) return;
    try {
      await api.deleteUser(u.id);
      showToast(`Compte ${u.username} supprimé.`);
      await loadAll();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Erreur suppression');
    }
  };

  const exportCsv = () => {
    const header = 'Date,Utilisateur,Action,Categorie,Cible,Details\n';
    const rows = logs
      .map((l) =>
        [
          l.created_at,
          l.username,
          l.action,
          l.category,
          (l.target_name || '').replace(/"/g, '""'),
          (l.details || '').replace(/"/g, '""'),
        ]
          .map((v) => `"${v}"`)
          .join(',')
      )
      .join('\n');
    const blob = new Blob([header + rows], { type: 'text/csv;charset=utf-8;' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `romvault-audit-${new Date().toISOString().slice(0, 10)}.csv`;
    a.click();
    URL.revokeObjectURL(url);
  };

  const maxDayTotal = Math.max(
    ...(overview?.daily_activity.map((d) => Math.max(d.total, d.downloads + d.imports + d.edits)) || [1]),
    1
  );

  return (
    <div className="space-y-6">
      {/* Hero Admin Cockpit Header */}
      <div className="relative overflow-hidden rounded-3xl glass-card p-6 sm:p-8 border border-violet-500/25">
        <div className="pointer-events-none absolute -top-24 -right-24 w-96 h-96 rounded-full bg-violet-600/20 blur-[110px]" />
        <div className="pointer-events-none absolute -bottom-24 left-1/4 w-80 h-80 rounded-full bg-fuchsia-500/12 blur-[100px]" />

        <div className="relative z-10 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div>
            <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-violet-500/15 border border-violet-500/35 text-violet-300 text-xs font-semibold mb-2">
              <ShieldCheck className="w-3.5 h-3.5" />
              Centre de Contrôle Administrateur
            </div>
            <h1 className="text-2xl sm:text-3xl font-bold text-white tracking-tight">
              Administration & Traçabilité
            </h1>
            <p className="text-sm text-slate-400 mt-1">
              Contrôlez les permissions par utilisateur, suspendez des comptes et suivez chaque téléchargement, import ou modification en temps réel.
            </p>
          </div>

          <div className="flex flex-wrap gap-2.5 shrink-0">
            <button
              onClick={loadAll}
              className="px-4 py-2.5 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-200 text-xs font-semibold flex items-center gap-2 transition cursor-pointer"
            >
              <RefreshCw className={`w-4 h-4 ${loading ? 'animate-spin' : ''}`} />
              Actualiser
            </button>
            <button
              onClick={exportCsv}
              className="px-4 py-2.5 rounded-xl bg-cyan-500/15 hover:bg-cyan-500/25 border border-cyan-500/30 text-cyan-200 text-xs font-semibold flex items-center gap-2 transition cursor-pointer"
            >
              <FileDown className="w-4 h-4" />
              Exporter CSV
            </button>
          </div>
        </div>
      </div>

      {toast && (
        <div className="px-4 py-3 rounded-xl bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 text-sm flex items-center gap-2">
          <CheckCircle2 className="w-4 h-4 shrink-0" />
          {toast}
        </div>
      )}
      {error && (
        <div className="px-4 py-3 rounded-xl bg-rose-500/15 border border-rose-500/35 text-rose-300 text-sm flex items-center gap-2">
          <ShieldAlert className="w-4 h-4 shrink-0" />
          {error}
        </div>
      )}

      {/* KPI Cards */}
      <div className="grid grid-cols-2 lg:grid-cols-4 gap-4">
        <KpiCard
          label="Comptes utilisateurs"
          value={String(overview?.total_users ?? users.length)}
          sub={`${overview?.active_users ?? 0} actifs • ${overview?.blocked_users ?? 0} bloqués`}
          icon={<Users className="w-5 h-5 text-violet-400" />}
          accent="rgba(139,92,246,0.22)"
        />
        <KpiCard
          label="Activité (24h)"
          value={String(overview?.events_24h ?? 0)}
          sub={`${overview?.total_events ?? 0} événements au total`}
          icon={<Activity className="w-5 h-5 text-emerald-400" />}
          accent="rgba(16,185,129,0.2)"
        />
        <KpiCard
          label="Téléchargements / Imports"
          value={`${overview?.total_downloads ?? 0} / ${overview?.total_imports ?? 0}`}
          sub="ROMs, Updates & DLC"
          icon={<Download className="w-5 h-5 text-cyan-400" />}
          accent="rgba(6,182,212,0.2)"
        />
        <KpiCard
          label="Éditions / Suppressions"
          value={`${overview?.total_edits ?? 0} / ${overview?.total_deletes ?? 0}`}
          sub="Métadonnées, médias & disque"
          icon={<Pencil className="w-5 h-5 text-amber-400" />}
          accent="rgba(245,158,11,0.2)"
        />
      </div>

      {/* Analytics Row: 7-day Activity Chart + Top Users */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-6">
        {/* 7-day Activity Bar Chart */}
        <div className="lg:col-span-2 glass-card rounded-3xl p-6 space-y-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h2 className="text-base font-bold text-white">Activité des 7 derniers jours</h2>
              <p className="text-xs text-slate-400">Répartition quotidienne des actions sur la bibliothèque</p>
            </div>
            <div className="flex items-center gap-3 text-[11px] text-slate-400">
              <span className="flex items-center gap-1.5">
                <span className="w-2.5 h-2.5 rounded-sm bg-cyan-400" /> Téléchargements
              </span>
              <span className="flex items-center gap-1.5">
                <span className="w-2.5 h-2.5 rounded-sm bg-violet-500" /> Imports
              </span>
              <span className="flex items-center gap-1.5">
                <span className="w-2.5 h-2.5 rounded-sm bg-amber-400" /> Éditions
              </span>
            </div>
          </div>

          <div className="grid grid-cols-7 gap-3 items-end h-44 pt-4">
            {(overview?.daily_activity || []).map((pt) => {
              const dlH = Math.round((pt.downloads / maxDayTotal) * 100);
              const impH = Math.round((pt.imports / maxDayTotal) * 100);
              const edH = Math.round((pt.edits / maxDayTotal) * 100);
              const dayLabel = new Date(pt.date + 'T12:00:00').toLocaleDateString('fr-FR', {
                weekday: 'short',
              });
              return (
                <div
                  key={pt.date}
                  title={`${pt.date} : ${pt.downloads} DL, ${pt.imports} imports, ${pt.edits} éditions (${pt.total} total)`}
                  className="flex flex-col items-center gap-2 h-full justify-end group"
                >
                  <span className="text-[10px] font-mono text-slate-500 group-hover:text-white transition">
                    {pt.total}
                  </span>
                  <div className="w-full max-w-[40px] h-28 bg-slate-950/70 rounded-xl border border-white/8 p-1 flex flex-col justify-end gap-0.5 overflow-hidden">
                    {pt.edits > 0 && (
                      <div
                        className="w-full rounded-sm bg-amber-400/90 transition-all"
                        style={{ height: `${Math.max(edH, 10)}%` }}
                      />
                    )}
                    {pt.imports > 0 && (
                      <div
                        className="w-full rounded-sm bg-violet-500/90 transition-all"
                        style={{ height: `${Math.max(impH, 10)}%` }}
                      />
                    )}
                    {pt.downloads > 0 && (
                      <div
                        className="w-full rounded-sm bg-cyan-400/90 transition-all"
                        style={{ height: `${Math.max(dlH, 10)}%` }}
                      />
                    )}
                    {pt.downloads === 0 && pt.imports === 0 && pt.edits === 0 && pt.total > 0 && (
                      <div className="w-full rounded-sm bg-slate-600/60 h-[14%]" />
                    )}
                  </div>
                  <span className="text-[11px] uppercase font-semibold text-slate-400">
                    {dayLabel}
                  </span>
                </div>
              );
            })}
          </div>
        </div>

        {/* Top Active Users */}
        <div className="glass-card rounded-3xl p-6 space-y-4">
          <div>
            <h2 className="text-base font-bold text-white">Utilisateurs les plus actifs</h2>
            <p className="text-xs text-slate-400">Cliquez pour filtrer la traçabilité</p>
          </div>
          <div className="space-y-3">
            {(overview?.top_users || []).length === 0 ? (
              <p className="text-xs text-slate-500 py-8 text-center">Aucune activité enregistrée.</p>
            ) : (
              overview!.top_users.map((tu) => {
                const maxAct = Math.max(overview!.top_users[0]?.actions_count || 1, 1);
                const pct = Math.round((tu.actions_count / maxAct) * 100);
                return (
                  <button
                    key={tu.username}
                    onClick={() => setFilterUser(tu.username)}
                    className="w-full text-left p-2.5 rounded-xl bg-slate-950/50 hover:bg-slate-900/80 border border-white/8 transition cursor-pointer space-y-1.5"
                  >
                    <div className="flex items-center justify-between text-xs">
                      <span className="font-semibold text-white flex items-center gap-1.5">
                        {tu.username}
                        {tu.role === 'admin' && <Shield className="w-3 h-3 text-violet-400" />}
                      </span>
                      <span className="font-mono text-slate-300">{tu.actions_count} actions</span>
                    </div>
                    <div className="h-1.5 rounded-full bg-slate-900 overflow-hidden">
                      <div
                        className="h-full bg-gradient-to-r from-violet-500 to-cyan-400 rounded-full"
                        style={{ width: `${pct}%` }}
                      />
                    </div>
                    <div className="flex items-center gap-3 text-[10px] text-slate-400 font-mono">
                      <span>DL: {tu.downloads_count}</span>
                      <span>Imp: {tu.imports_count}</span>
                      <span>Edit: {tu.edits_count}</span>
                    </div>
                  </button>
                );
              })
            )}
          </div>
        </div>
      </div>

      {/* Users & Permissions Matrix */}
      <section className="glass-card rounded-3xl p-6 space-y-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-lg font-bold text-white flex items-center gap-2">
              <Users className="w-5 h-5 text-violet-400" />
              Gestion des utilisateurs & permissions
            </h2>
            <p className="text-xs text-slate-400 mt-0.5">
              Par défaut, un utilisateur standard peut télécharger des ROMs mais ne peut pas en importer ni modifier la bibliothèque.
            </p>
          </div>
          <button
            onClick={() => setShowCreateUser((v) => !v)}
            className="px-4 py-2 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold flex items-center gap-2 transition cursor-pointer"
          >
            <UserPlus className="w-4 h-4" />
            Nouvel utilisateur
          </button>
        </div>

        {showCreateUser && (
          <form
            onSubmit={handleCreateUser}
            className="p-4 rounded-2xl bg-slate-950/75 border border-violet-500/30 space-y-4"
          >
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
              <input
                type="text"
                required
                minLength={3}
                value={newUser.username}
                onChange={(e) => setNewUser({ ...newUser, username: e.target.value })}
                placeholder="Nom d'utilisateur"
                className="px-3.5 py-2 rounded-xl bg-slate-900 border border-white/10 text-sm text-white"
              />
              <input
                type="password"
                required
                minLength={6}
                value={newUser.password}
                onChange={(e) => setNewUser({ ...newUser, password: e.target.value })}
                placeholder="Mot de passe (min 6 car.)"
                className="px-3.5 py-2 rounded-xl bg-slate-900 border border-white/10 text-sm text-white"
              />
              <select
                value={newUser.role}
                onChange={(e) => setNewUser({ ...newUser, role: e.target.value })}
                className="px-3.5 py-2 rounded-xl bg-slate-900 border border-white/10 text-sm text-white"
              >
                <option value="user">Utilisateur standard</option>
                <option value="admin">Administrateur (tous droits)</option>
              </select>
            </div>

            {newUser.role !== 'admin' && (
              <div className="flex flex-wrap items-center gap-4 text-xs text-slate-300">
                <label className="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={newUser.can_download}
                    onChange={(e) => setNewUser({ ...newUser, can_download: e.target.checked })}
                    className="accent-cyan-500"
                  />
                  Télécharger des ROMs
                </label>
                <label className="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={newUser.can_import}
                    onChange={(e) => setNewUser({ ...newUser, can_import: e.target.checked })}
                    className="accent-violet-500"
                  />
                  Importer des ROMs
                </label>
                <label className="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={newUser.can_edit_metadata}
                    onChange={(e) =>
                      setNewUser({ ...newUser, can_edit_metadata: e.target.checked })
                    }
                    className="accent-amber-500"
                  />
                  Modifier métadonnées / médias
                </label>
                <label className="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={newUser.can_delete}
                    onChange={(e) => setNewUser({ ...newUser, can_delete: e.target.checked })}
                    className="accent-rose-500"
                  />
                  Supprimer des ROMs
                </label>
              </div>
            )}

            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowCreateUser(false)}
                className="px-3.5 py-2 rounded-xl bg-white/5 text-slate-300 text-xs font-medium cursor-pointer"
              >
                Annuler
              </button>
              <button
                type="submit"
                className="px-4 py-2 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold cursor-pointer"
              >
                Créer le compte
              </button>
            </div>
          </form>
        )}

        <div className="space-y-3">
          {users.map((u) => {
            const blocked = isBlocked(u);
            const isAdm = u.role === 'admin';
            return (
              <div
                key={u.id}
                className={`p-4 rounded-2xl border transition flex flex-col xl:flex-row xl:items-center justify-between gap-4 ${
                  blocked
                    ? 'bg-rose-950/20 border-rose-500/35'
                    : 'bg-slate-950/60 border-white/8 hover:border-white/15'
                }`}
              >
                {/* User Identity */}
                <div className="flex items-center gap-3.5 min-w-[220px]">
                  <div
                    className={`w-10 h-10 rounded-xl flex items-center justify-center font-bold uppercase text-sm shrink-0 ${
                      blocked
                        ? 'bg-rose-500/20 text-rose-300 border border-rose-500/30'
                        : isAdm
                        ? 'bg-violet-500/20 text-violet-300 border border-violet-500/30'
                        : 'bg-white/8 text-slate-200 border border-white/10'
                    }`}
                  >
                    {u.username[0]}
                  </div>
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-bold text-white text-sm">{u.username}</span>
                      <span
                        className={`px-2 py-0.5 rounded-full text-[10px] font-bold uppercase ${
                          isAdm
                            ? 'bg-violet-500/20 text-violet-300 border border-violet-500/30'
                            : 'bg-slate-800 text-slate-300'
                        }`}
                      >
                        {isAdm ? 'Admin' : 'Utilisateur'}
                      </span>
                      {u.oidc_linked && (
                        <span className="px-2 py-0.5 rounded-full text-[10px] font-bold bg-orange-500/15 text-orange-300 border border-orange-500/30">
                          SSO {u.oidc_provider || 'Authentik'}
                        </span>
                      )}
                      {blocked ? (
                        <span className="px-2 py-0.5 rounded-full text-[10px] font-bold bg-rose-500/20 text-rose-300 border border-rose-500/35">
                          {u.blocked_until === 'permanent'
                            ? 'Bloqué'
                            : `Suspendu jusqu'au ${new Date(u.blocked_until!).toLocaleString('fr-FR', {
                                day: '2-digit',
                                month: '2-digit',
                                hour: '2-digit',
                                minute: '2-digit',
                              })}`}
                        </span>
                      ) : (
                        <span className="px-2 py-0.5 rounded-full text-[10px] font-semibold bg-emerald-500/15 text-emerald-300">
                          Actif
                        </span>
                      )}
                    </div>
                    <div className="text-[11px] text-slate-500 mt-0.5">
                      {u.last_login_at
                        ? `Dernière connexion : ${formatRelative(u.last_login_at)}`
                        : 'Jamais connecté'}
                      {blocked && u.block_reason ? ` • Motif : ${u.block_reason}` : ''}
                    </div>
                  </div>
                </div>

                {/* Granular Permission Toggles */}
                <div className="flex flex-wrap items-center gap-2">
                  <PermToggle
                    label="Télécharger"
                    enabled={u.can_download}
                    disabled={isAdm}
                    color="cyan"
                    onClick={() => handleTogglePerm(u, 'can_download')}
                  />
                  <PermToggle
                    label="Importer"
                    enabled={u.can_import}
                    disabled={isAdm}
                    color="violet"
                    onClick={() => handleTogglePerm(u, 'can_import')}
                  />
                  <PermToggle
                    label="Éditer"
                    enabled={u.can_edit_metadata}
                    disabled={isAdm}
                    color="amber"
                    onClick={() => handleTogglePerm(u, 'can_edit_metadata')}
                  />
                  <PermToggle
                    label="Supprimer"
                    enabled={u.can_delete}
                    disabled={isAdm}
                    color="rose"
                    onClick={() => handleTogglePerm(u, 'can_delete')}
                  />
                </div>

                {/* Quick Admin Actions */}
                <div className="flex flex-wrap items-center gap-1.5 shrink-0">
                  <button
                    onClick={() => {
                      setPwTarget(u);
                      setNewPw('');
                    }}
                    className="px-2.5 py-1.5 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-slate-200 text-xs flex items-center gap-1.5 cursor-pointer transition"
                    title="Modifier le mot de passe"
                  >
                    <KeyRound className="w-3.5 h-3.5 text-amber-400" />
                    MDP
                  </button>

                  {u.id !== currentUser.id &&
                    (blocked ? (
                      <button
                        onClick={() => handleUnblock(u)}
                        className="px-2.5 py-1.5 rounded-lg bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/30 text-emerald-300 text-xs font-semibold flex items-center gap-1.5 cursor-pointer transition"
                      >
                        <Unlock className="w-3.5 h-3.5" />
                        Débloquer
                      </button>
                    ) : (
                      <button
                        onClick={() => {
                          setBlockTarget(u);
                          setBlockDuration('60');
                          setBlockReason('');
                        }}
                        className="px-2.5 py-1.5 rounded-lg bg-amber-500/10 hover:bg-amber-500/20 border border-amber-500/30 text-amber-300 text-xs flex items-center gap-1.5 cursor-pointer transition"
                      >
                        <Ban className="w-3.5 h-3.5" />
                        Bloquer
                      </button>
                    ))}

                  <button
                    onClick={() => setFilterUser(u.username)}
                    className="px-2.5 py-1.5 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-slate-300 text-xs flex items-center gap-1 cursor-pointer transition"
                    title="Voir l'historique de cet utilisateur"
                  >
                    <Clock className="w-3.5 h-3.5 text-cyan-400" />
                    Logs
                  </button>

                  {u.id !== currentUser.id && (
                    <button
                      onClick={() => handleDeleteUser(u)}
                      className="p-1.5 rounded-lg bg-rose-500/10 hover:bg-rose-500/25 text-rose-300 transition cursor-pointer"
                      title="Supprimer le compte"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </section>

      {/* Audit Trail / Traceability Section */}
      <section className="glass-card rounded-3xl p-6 space-y-5">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div>
            <h2 className="text-lg font-bold text-white flex items-center gap-2">
              <Activity className="w-5 h-5 text-cyan-400" />
              Journal de traçabilité (Audit)
            </h2>
            <p className="text-xs text-slate-400 mt-0.5">
              Historique complet des imports, téléchargements, modifications de métadonnées/médias et actions d’administration.
            </p>
          </div>
          {filterUser !== 'all' && (
            <button
              onClick={() => setFilterUser('all')}
              className="px-3 py-1.5 rounded-lg bg-violet-500/20 border border-violet-500/35 text-violet-200 text-xs font-semibold flex items-center gap-1.5 cursor-pointer w-fit"
            >
              Filtré : {filterUser}
              <X className="w-3.5 h-3.5" />
            </button>
          )}
        </div>

        {/* Audit Filters */}
        <div className="flex flex-wrap items-center gap-3">
          <div className="relative flex-1 min-w-[200px]">
            <Search className="w-4 h-4 text-slate-500 absolute left-3.5 top-1/2 -translate-y-1/2" />
            <input
              type="text"
              value={filterSearch}
              onChange={(e) => setFilterSearch(e.target.value)}
              placeholder="Rechercher un jeu, fichier, utilisateur..."
              className="w-full pl-10 pr-4 py-2 rounded-xl bg-slate-950/75 border border-white/10 text-sm text-white placeholder-slate-500 focus:outline-none focus:border-violet-500/60"
            />
          </div>

          <select
            value={filterUser}
            onChange={(e) => setFilterUser(e.target.value)}
            className="px-3 py-2 rounded-xl bg-slate-950/75 border border-white/10 text-xs text-slate-200"
          >
            <option value="all">Tous les utilisateurs</option>
            {users.map((u) => (
              <option key={u.id} value={u.username}>
                {u.username}
              </option>
            ))}
          </select>

          <div className="flex flex-wrap items-center gap-1 bg-slate-950/75 border border-white/10 rounded-xl p-1">
            {[
              { id: 'all', label: 'Toutes' },
              { id: 'import', label: 'Imports' },
              { id: 'library', label: 'Téléch. / Suppr.' },
              { id: 'metadata', label: 'Métadonnées' },
              { id: 'auth', label: 'Connexions' },
              { id: 'admin', label: 'Admin' },
            ].map((cat) => (
              <button
                key={cat.id}
                onClick={() => setFilterCategory(cat.id)}
                className={`px-2.5 py-1 rounded-lg text-xs font-medium transition cursor-pointer ${
                  filterCategory === cat.id
                    ? 'bg-violet-600 text-white'
                    : 'text-slate-400 hover:text-white'
                }`}
              >
                {cat.label}
              </button>
            ))}
          </div>
        </div>

        {/* Audit Timeline List */}
        <div className="divide-y divide-white/6 rounded-2xl bg-slate-950/55 border border-white/8 max-h-[520px] overflow-y-auto">
          {loading && logs.length === 0 ? (
            <div className="p-10 flex justify-center">
              <Loader2 className="w-6 h-6 text-violet-400 animate-spin" />
            </div>
          ) : logs.length === 0 ? (
            <div className="p-10 text-center text-sm text-slate-500">
              Aucun événement correspondant à ces filtres.
            </div>
          ) : (
            logs.map((entry) => {
              const meta = ACTION_META[entry.action] || {
                label: entry.action,
                color: 'text-slate-300 bg-white/8 border-white/15',
                icon: <Activity className="w-3.5 h-3.5" />,
              };
              const gameIdNum =
                entry.target_type === 'game' && entry.target_id
                  ? parseInt(entry.target_id, 10)
                  : NaN;

              return (
                <div
                  key={entry.id}
                  className="px-4 py-3 flex flex-col sm:flex-row sm:items-center justify-between gap-2 hover:bg-white/[0.02] transition text-xs"
                >
                  <div className="flex items-start sm:items-center gap-3 min-w-0 flex-1">
                    <span
                      className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border font-semibold shrink-0 ${meta.color}`}
                    >
                      {meta.icon}
                      {meta.label}
                    </span>

                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
                        <span className="font-bold text-white">{entry.username}</span>
                        {entry.target_name && (
                          <>
                            <span className="text-slate-500">→</span>
                            {!Number.isNaN(gameIdNum) && entry.action !== 'delete_rom' ? (
                              <button
                                onClick={() => onOpenGame(gameIdNum)}
                                className="text-violet-300 hover:text-violet-200 underline decoration-violet-500/40 font-medium truncate max-w-md cursor-pointer"
                              >
                                {entry.target_name}
                              </button>
                            ) : (
                              <span className="text-slate-200 font-medium truncate max-w-md">
                                {entry.target_name}
                              </span>
                            )}
                          </>
                        )}
                      </div>
                      {entry.details && (
                        <div className="text-[11px] text-slate-400 truncate mt-0.5">
                          {entry.details}
                        </div>
                      )}
                    </div>
                  </div>

                  <div
                    title={new Date(entry.created_at).toLocaleString('fr-FR')}
                    className="text-[11px] font-mono text-slate-500 shrink-0 pl-1 sm:pl-0"
                  >
                    {formatRelative(entry.created_at)}
                  </div>
                </div>
              );
            })
          )}
        </div>
      </section>

      {/* Change Password Modal */}
      {pwTarget && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/75 backdrop-blur-sm"
          onClick={() => setPwTarget(null)}
        >
          <form
            onSubmit={handleConfirmPassword}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md glass-card rounded-2xl p-6 border border-white/15 space-y-4"
          >
            <h3 className="text-lg font-bold text-white flex items-center gap-2">
              <KeyRound className="w-5 h-5 text-amber-400" />
              Modifier le mot de passe de {pwTarget.username}
            </h3>
            <input
              type="password"
              required
              minLength={6}
              autoFocus
              value={newPw}
              onChange={(e) => setNewPw(e.target.value)}
              placeholder="Nouveau mot de passe (min 6 caractères)"
              className="w-full px-4 py-2.5 rounded-xl bg-slate-950 border border-white/15 text-sm text-white"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setPwTarget(null)}
                className="px-4 py-2 rounded-xl bg-white/5 text-slate-300 text-sm cursor-pointer"
              >
                Annuler
              </button>
              <button
                type="submit"
                className="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-slate-950 font-bold text-sm cursor-pointer"
              >
                Enregistrer
              </button>
            </div>
          </form>
        </div>
      )}

      {/* Block Account Modal */}
      {blockTarget && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/75 backdrop-blur-sm"
          onClick={() => setBlockTarget(null)}
        >
          <form
            onSubmit={handleConfirmBlock}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md glass-card rounded-2xl p-6 border border-rose-500/35 space-y-4"
          >
            <h3 className="text-lg font-bold text-white flex items-center gap-2">
              <Ban className="w-5 h-5 text-rose-400" />
              Bloquer le compte « {blockTarget.username} »
            </h3>
            <p className="text-xs text-slate-400">
              L’utilisateur sera immédiatement déconnecté et ne pourra plus accéder à RomVault pendant la durée choisie.
            </p>

            <div className="grid grid-cols-3 gap-2">
              {[
                { id: '15', label: '15 min' },
                { id: '60', label: '1 heure' },
                { id: '1440', label: '24 heures' },
                { id: '10080', label: '7 jours' },
                { id: 'permanent', label: 'Permanent' },
              ].map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => setBlockDuration(opt.id as typeof blockDuration)}
                  className={`py-2 rounded-xl text-xs font-semibold border transition cursor-pointer ${
                    blockDuration === opt.id
                      ? 'bg-rose-500/25 border-rose-500 text-rose-200'
                      : 'bg-slate-950/70 border-white/10 text-slate-400 hover:text-white'
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>

            <input
              type="text"
              value={blockReason}
              onChange={(e) => setBlockReason(e.target.value)}
              placeholder="Motif du blocage (optionnel)"
              className="w-full px-4 py-2.5 rounded-xl bg-slate-950 border border-white/15 text-sm text-white"
            />

            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setBlockTarget(null)}
                className="px-4 py-2 rounded-xl bg-white/5 text-slate-300 text-sm cursor-pointer"
              >
                Annuler
              </button>
              <button
                type="submit"
                className="px-4 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 text-white font-semibold text-sm cursor-pointer"
              >
                Confirmer le blocage
              </button>
            </div>
          </form>
        </div>
      )}
    </div>
  );
};

const KpiCard: React.FC<{
  label: string;
  value: string;
  sub: string;
  icon: React.ReactNode;
  accent: string;
}> = ({ label, value, sub, icon, accent }) => (
  <div className="glass-card rounded-2xl p-5 relative overflow-hidden">
    <div
      className="pointer-events-none absolute -top-10 -right-10 w-28 h-28 rounded-full blur-2xl"
      style={{ backgroundColor: accent }}
    />
    <div className="flex items-center justify-between mb-2">
      <span className="text-xs font-medium text-slate-400">{label}</span>
      <div className="w-9 h-9 rounded-xl bg-white/5 border border-white/10 flex items-center justify-center">
        {icon}
      </div>
    </div>
    <div className="text-2xl font-bold text-white font-display">{value}</div>
    <div className="text-[11px] text-slate-400 mt-1">{sub}</div>
  </div>
);

const PermToggle: React.FC<{
  label: string;
  enabled: boolean;
  disabled: boolean;
  color: 'cyan' | 'violet' | 'amber' | 'rose';
  onClick: () => void;
}> = ({ label, enabled, disabled, color, onClick }) => {
  const activeStyles = {
    cyan: 'bg-cyan-500/20 border-cyan-500/45 text-cyan-200',
    violet: 'bg-violet-500/20 border-violet-500/45 text-violet-200',
    amber: 'bg-amber-500/20 border-amber-500/45 text-amber-200',
    rose: 'bg-rose-500/20 border-rose-500/45 text-rose-200',
  }[color];

  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      className={`px-2.5 py-1 rounded-lg border text-[11px] font-semibold flex items-center gap-1.5 transition ${
        disabled ? 'opacity-65 cursor-not-allowed' : 'cursor-pointer'
      } ${enabled ? activeStyles : 'bg-slate-900/70 border-white/10 text-slate-500 hover:text-slate-300'}`}
    >
      <span
        className={`w-2 h-2 rounded-full ${
          enabled ? 'bg-current shadow-[0_0_6px_currentColor]' : 'bg-slate-600'
        }`}
      />
      {label}
    </button>
  );
};
