import React, { useCallback, useEffect, useState } from 'react';
import {
  Cpu,
  Gamepad2,
  HardDrive,
  Home,
  Library,
  LogOut,
  Settings,
  Shield,
  ShieldCheck,
  Sparkles,
  UploadCloud,
  UserCircle,
} from 'lucide-react';
import { api } from './api';
import { AdminDashboardView } from './components/AdminDashboardView';
import { AuthScreen } from './components/AuthScreen';
import { BiosView } from './components/BiosView';
import { CompressionFloatingWidget } from './components/CompressionFloatingWidget';
import { DashboardView } from './components/DashboardView';
import { GameDetailModal } from './components/GameDetailModal';
import { ImportView } from './components/ImportView';
import { LibraryView } from './components/LibraryView';
import { ProfileAvatar } from './components/ProfileAvatar';
import { ProfileView } from './components/ProfileView';
import { ScrapeFloatingWidget } from './components/ScrapeFloatingWidget';
import { ScrapingView } from './components/ScrapingView';
import { SettingsView } from './components/SettingsView';
import { StorageView } from './components/StorageView';
import { UpdateFloatingWidget } from './components/UpdateFloatingWidget';
import type {
  CompressionBatchState,
  ConsoleSummary,
  DashboardStats,
  ImportJob,
  ScrapeBatchState,
  User,
  UserProfile,
} from './types';

type Tab =
  | 'dashboard'
  | 'library'
  | 'import'
  | 'scraping'
  | 'storage'
  | 'bios'
  | 'profile'
  | 'admin'
  | 'settings';

export default function App() {
  const [booting, setBooting] = useState(true);
  const [needsSetup, setNeedsSetup] = useState(false);
  const [user, setUser] = useState<User | null>(null);

  const [tab, setTab] = useState<Tab>('dashboard');
  const [selectedConsoleId, setSelectedConsoleId] = useState<string | null>(null);
  const [selectedGameId, setSelectedGameId] = useState<number | null>(null);

  const [consoles, setConsoles] = useState<ConsoleSummary[]>([]);
  const [stats, setStats] = useState<DashboardStats | null>(null);
  const [jobs, setJobs] = useState<ImportJob[]>([]);
  const [scrapeBatch, setScrapeBatch] = useState<ScrapeBatchState | null>(null);
  const [compressBatch, setCompressBatch] = useState<CompressionBatchState | null>(null);
  const [refreshTrigger, setRefreshTrigger] = useState(0);

  const refreshAuth = useCallback(async () => {
    try {
      const status = await api.authStatus();
      setNeedsSetup(status.needs_setup);
      setUser(status.authenticated ? status.user : null);
    } catch {
      setUser(null);
    } finally {
      setBooting(false);
    }
  }, []);

  const refreshData = useCallback(async () => {
    try {
      const [c, s, j] = await Promise.all([
        api.listConsoles(),
        api.getStats(),
        api.listImportJobs(),
      ]);
      setConsoles(c);
      setStats(s);
      setJobs(j);
      setRefreshTrigger((n) => n + 1);
    } catch {
      // ignore if logged out
    }
  }, []);

  const refreshJobs = useCallback(async () => {
    try {
      const j = await api.listImportJobs();
      setJobs(j);
      // Also refresh library stats whenever jobs change
      const [c, s] = await Promise.all([api.listConsoles(), api.getStats()]);
      setConsoles(c);
      setStats(s);
      setRefreshTrigger((n) => n + 1);
    } catch {
      // ignore
    }
  }, []);

  const userId = user?.id ?? null;

  useEffect(() => {
    refreshAuth();
  }, [refreshAuth]);

  useEffect(() => {
    if (userId !== null) {
      refreshData();
      api
        .getScrapeStatus()
        .then(setScrapeBatch)
        .catch(() => {});
      api
        .getCompressionStatus()
        .then(setCompressBatch)
        .catch(() => {});
    }
  }, [userId, refreshData]);

  // Global live polling for the bottom-right Scrape Floating Dock & Scraping tab
  const scrapeActive =
    scrapeBatch?.status === 'running' || scrapeBatch?.status === 'paused';
  const prevScrapeStatus = React.useRef<string | undefined>(undefined);

  useEffect(() => {
    if (userId === null || !scrapeActive) return;
    let cancelled = false;
    const interval = setInterval(async () => {
      try {
        const next = await api.getScrapeStatus();
        if (!cancelled) {
          setScrapeBatch(next);
        }
      } catch {
        // ignore transient poll errors
      }
    }, 1500);
    return () => {
      cancelled = true;
      clearInterval(interval);
    };
  }, [userId, scrapeActive]);

  useEffect(() => {
    const st = scrapeBatch?.status;
    if (
      prevScrapeStatus.current &&
      (prevScrapeStatus.current === 'running' || prevScrapeStatus.current === 'paused') &&
      (st === 'completed' || st === 'cancelled')
    ) {
      refreshData();
    }
    prevScrapeStatus.current = st;
  }, [scrapeBatch?.status, refreshData]);

  // Global live polling for the bottom-right Compression Floating Dock & Storage tab
  const compressActive =
    compressBatch?.status === 'running' || compressBatch?.status === 'paused';
  const prevCompressStatus = React.useRef<string | undefined>(undefined);

  useEffect(() => {
    if (userId === null || !compressActive) return;
    let cancelled = false;
    const interval = setInterval(async () => {
      try {
        const next = await api.getCompressionStatus();
        if (!cancelled) {
          setCompressBatch(next);
        }
      } catch {
        // ignore transient poll errors
      }
    }, 1500);
    return () => {
      cancelled = true;
      clearInterval(interval);
    };
  }, [userId, compressActive]);

  useEffect(() => {
    const st = compressBatch?.status;
    if (
      prevCompressStatus.current &&
      (prevCompressStatus.current === 'running' || prevCompressStatus.current === 'paused') &&
      (st === 'completed' || st === 'cancelled')
    ) {
      refreshData();
    }
    prevCompressStatus.current = st;
  }, [compressBatch?.status, refreshData]);

  const handleProfileChanged = useCallback((p: UserProfile) => {
    setUser((prev) => {
      if (!prev) return prev;
      if (
        prev.display_name === p.display_name &&
        prev.avatar_url === p.avatar_url &&
        prev.accent_color === p.accent_color &&
        prev.totp_enabled === p.totp_enabled
      ) {
        return prev;
      }
      return {
        ...prev,
        display_name: p.display_name,
        avatar_url: p.avatar_url,
        accent_color: p.accent_color,
        totp_enabled: p.totp_enabled,
      };
    });
  }, []);

  const handleLogout = async () => {
    try {
      await api.logout();
    } catch {
      // Ignore network/server errors and still clear local session state
    } finally {
      prevScrapeStatus.current = undefined;
      prevCompressStatus.current = undefined;
      setUser(null);
      setConsoles([]);
      setStats(null);
      setJobs([]);
      setScrapeBatch(null);
      setCompressBatch(null);
      setSelectedConsoleId(null);
      setSelectedGameId(null);
      setTab('dashboard');
    }
  };

  if (booting) {
    return (
      <div className="min-h-screen flex items-center justify-center">
        <div className="w-10 h-10 border-2 border-violet-500/30 border-t-violet-400 rounded-full animate-spin" />
      </div>
    );
  }

  if (!user) {
    return (
      <AuthScreen
        needsSetup={needsSetup}
        onAuthenticated={(u) => {
          setUser(u);
          setNeedsSetup(false);
        }}
      />
    );
  }

  const isAdmin = user.role === 'admin';
  const canImport = isAdmin || user.can_import;
  const canScrape = isAdmin || user.can_edit_metadata;
  const manualCount = jobs.filter((j) => j.status === 'needs_manual').length;
  const activeCount = jobs.filter(
    (j) => !['completed', 'failed', 'needs_manual'].includes(j.status)
  ).length;

  const navItems: {
    id: Tab;
    label: string;
    icon: React.ReactNode;
    badge?: number | string;
    badgeColor?: string;
    visible: boolean;
  }[] = [
    { id: 'dashboard', label: 'Accueil', icon: <Home className="w-4 h-4" />, visible: true },
    { id: 'library', label: 'Consoles & Jeux', icon: <Library className="w-4 h-4" />, visible: true },
    {
      id: 'import',
      label: 'Importer',
      icon: <UploadCloud className="w-4 h-4" />,
      badge: manualCount > 0 ? manualCount : activeCount > 0 ? activeCount : undefined,
      badgeColor: manualCount > 0 ? 'bg-amber-500 text-slate-950' : 'bg-violet-500 text-white',
      visible: canImport,
    },
    {
      id: 'scraping',
      label: 'Scraping',
      icon: <Sparkles className="w-4 h-4" />,
      badge:
        scrapeActive && scrapeBatch
          ? `${scrapeBatch.processed}/${scrapeBatch.total}`
          : scrapeBatch && scrapeBatch.errors.length > 0 && scrapeBatch.status !== 'idle'
          ? scrapeBatch.errors.length
          : undefined,
      badgeColor: scrapeActive
        ? 'bg-cyan-500 text-slate-950 animate-pulse'
        : 'bg-rose-500 text-white',
      visible: canScrape,
    },
    {
      id: 'storage',
      label: 'Stockage',
      icon: <HardDrive className="w-4 h-4" />,
      badge:
        compressActive && compressBatch
          ? `${compressBatch.processed}/${compressBatch.total}`
          : compressBatch && compressBatch.failed > 0 && compressBatch.status !== 'idle'
          ? compressBatch.failed
          : undefined,
      badgeColor: compressActive
        ? 'bg-emerald-500 text-slate-950 animate-pulse'
        : 'bg-rose-500 text-white',
      visible: true,
    },
    {
      id: 'bios',
      label: 'BIOS',
      icon: <Cpu className="w-4 h-4" />,
      visible: true,
    },
    {
      id: 'profile',
      label: 'Mon Profil',
      icon: <UserCircle className="w-4 h-4" />,
      visible: true,
    },
    {
      id: 'admin',
      label: 'Administration',
      icon: <ShieldCheck className="w-4 h-4" />,
      visible: isAdmin,
    },
    {
      id: 'settings',
      label: 'Configuration',
      icon: <Settings className="w-4 h-4" />,
      visible: isAdmin,
    },
  ];

  return (
    <div className="min-h-screen flex flex-col lg:flex-row">
      {/* Sidebar */}
      <aside className="lg:w-64 lg:min-h-screen lg:sticky lg:top-0 border-b lg:border-b-0 lg:border-r border-white/8 bg-[#090d18]/90 backdrop-blur-xl flex flex-col shrink-0 z-30">
        <div className="p-5 flex items-center justify-between lg:justify-start gap-3">
          <button
            onClick={() => {
              setTab('dashboard');
              setSelectedConsoleId(null);
            }}
            className="flex items-center gap-3 cursor-pointer"
          >
            <div className="w-10 h-10 rounded-xl bg-gradient-to-br from-violet-500 via-indigo-500 to-cyan-500 p-[1px] shadow-lg shadow-violet-500/20">
              <div className="w-full h-full rounded-xl bg-[#0b0f1c] flex items-center justify-center">
                <Gamepad2 className="w-5 h-5 text-violet-400" />
              </div>
            </div>
            <div className="text-left">
              <div className="font-display font-bold text-lg text-white leading-none">
                RomVault
              </div>
              <div className="text-[10px] font-mono uppercase tracking-widest text-slate-500 mt-0.5">
                ES-DE Library
              </div>
            </div>
          </button>

          {/* Mobile profile & logout */}
          <div className="lg:hidden flex items-center gap-2">
            <button
              type="button"
              onClick={() => setTab('profile')}
              className="rounded-lg cursor-pointer"
              title="Mon Profil"
            >
              <ProfileAvatar
                avatarUrl={user.avatar_url}
                displayName={user.display_name}
                username={user.username}
                accentColor={user.accent_color}
                size="sm"
              />
            </button>
            <button
              onClick={handleLogout}
              className="p-2 rounded-lg bg-white/5 text-slate-400 hover:text-white"
              title="Déconnexion"
            >
              <LogOut className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Navigation */}
        <nav className="px-3 pb-3 lg:pb-0 flex lg:flex-col gap-1 overflow-x-auto lg:flex-1">
          {navItems
            .filter((item) => item.visible)
            .map((item) => {
              const active = tab === item.id;
              return (
                <button
                  key={item.id}
                  onClick={() => {
                    setTab(item.id);
                    if (item.id === 'library') {
                      setSelectedConsoleId(null);
                    }
                  }}
                  className={`flex items-center justify-between gap-2.5 px-3.5 py-2.5 rounded-xl text-sm font-medium transition whitespace-nowrap cursor-pointer ${
                    active
                      ? 'bg-violet-600/20 text-white border border-violet-500/35 shadow-sm'
                      : 'text-slate-400 hover:text-white hover:bg-white/5 border border-transparent'
                  }`}
                >
                  <span className="flex items-center gap-2.5">
                    <span className={active ? 'text-violet-400' : ''}>{item.icon}</span>
                    {item.label}
                  </span>
                  {item.badge !== undefined && (
                    <span
                      className={`px-2 py-0.5 rounded-full text-[10px] font-bold ${item.badgeColor}`}
                    >
                      {item.badge}
                    </span>
                  )}
                </button>
              );
            })}
        </nav>

        {/* User Profile Footer (Desktop) */}
        <div className="hidden lg:block p-4 border-t border-white/8">
          <div
            className={`flex items-center justify-between gap-2 p-2.5 rounded-xl border transition ${
              tab === 'profile'
                ? 'bg-violet-600/15 border-violet-500/40'
                : 'bg-white/[0.03] border-white/8 hover:border-white/20'
            }`}
          >
            <button
              type="button"
              onClick={() => setTab('profile')}
              className="flex items-center gap-2.5 min-w-0 flex-1 text-left cursor-pointer"
              title="Ouvrir mon profil et sécurité"
            >
              <ProfileAvatar
                avatarUrl={user.avatar_url}
                displayName={user.display_name}
                username={user.username}
                accentColor={user.accent_color}
                size="sm"
              />
              <div className="min-w-0">
                <div className="text-xs font-semibold text-white truncate">
                  {user.display_name || user.username}
                </div>
                <div className="text-[10px] text-slate-400 flex items-center gap-1">
                  {isAdmin && <Shield className="w-2.5 h-2.5 text-violet-400" />}
                  {isAdmin ? 'Administrateur' : 'Utilisateur'}
                </div>
              </div>
            </button>
            <button
              onClick={handleLogout}
              className="p-1.5 rounded-lg hover:bg-white/10 text-slate-400 hover:text-rose-300 transition cursor-pointer"
              title="Se déconnecter"
            >
              <LogOut className="w-4 h-4" />
            </button>
          </div>
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 p-5 sm:p-8 max-w-[1600px] w-full mx-auto">
        {tab === 'dashboard' && (
          <DashboardView
            stats={stats}
            consoles={consoles}
            onSelectGame={(id) => setSelectedGameId(id)}
            onSelectConsole={(sysId) => {
              setSelectedConsoleId(sysId);
              setTab('library');
            }}
            onNavigate={(nextTab) => {
              if (nextTab === 'settings' && !isAdmin) return;
              setTab(nextTab);
            }}
          />
        )}

        {tab === 'library' && (
          <LibraryView
            consoles={consoles}
            selectedConsoleId={selectedConsoleId}
            onSelectConsole={setSelectedConsoleId}
            onSelectGame={(id) => setSelectedGameId(id)}
            refreshTrigger={refreshTrigger}
          />
        )}

        {tab === 'import' && canImport && (
          <ImportView
            consoles={consoles}
            jobs={jobs}
            onJobsChanged={refreshJobs}
            onOpenGame={(id) => setSelectedGameId(id)}
          />
        )}

        {tab === 'scraping' && canScrape && (
          <ScrapingView
            batchState={scrapeBatch}
            onBatchStateChange={setScrapeBatch}
            onOpenGame={(id) => setSelectedGameId(id)}
            onLibraryChanged={refreshData}
          />
        )}

        {tab === 'storage' && (
          <StorageView
            isAdmin={isAdmin}
            batchState={compressBatch}
            onBatchStateChange={setCompressBatch}
            onOpenGame={(id) => setSelectedGameId(id)}
            onLibraryChanged={refreshData}
          />
        )}

        {tab === 'bios' && (
          <BiosView
            isAdmin={isAdmin}
            canImport={canImport}
            canDownload={isAdmin || user.can_download}
          />
        )}

        {tab === 'profile' && (
          <ProfileView consoles={consoles} onProfileChanged={handleProfileChanged} />
        )}

        {tab === 'admin' && isAdmin && (
          <AdminDashboardView
            currentUser={user}
            onOpenGame={(id) => setSelectedGameId(id)}
          />
        )}

        {tab === 'settings' && isAdmin && (
          <SettingsView currentUser={user} onLibraryChanged={refreshData} />
        )}
      </main>

      {/* Persistent Bottom-Left Admin Docker Update Floating Pill & Modal */}
      <UpdateFloatingWidget isAdmin={isAdmin} />

      {/* Persistent Bottom-Right Floating Progress Docks (stacked cleanly without overlap) */}
      <div className="fixed bottom-4 right-5 z-40 flex flex-col items-end gap-3 pointer-events-none">
        <CompressionFloatingWidget
          batch={compressBatch}
          canControl={isAdmin}
          onBatchChange={setCompressBatch}
          onOpenStorageTab={() => setTab('storage')}
        />
        <ScrapeFloatingWidget
          batch={scrapeBatch}
          canControl={canScrape}
          onBatchChange={setScrapeBatch}
          onOpenScrapingTab={() => {
            if (canScrape) {
              setTab('scraping');
            }
          }}
        />
      </div>

      {/* Game Detail Modal */}
      {selectedGameId !== null && (
        <GameDetailModal
          gameId={selectedGameId}
          currentUser={user}
          onClose={() => setSelectedGameId(null)}
          onUpdated={refreshData}
        />
      )}
    </div>
  );
}
