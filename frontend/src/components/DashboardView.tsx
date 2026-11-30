import React from 'react';
import {
  ArrowRight,
  Disc3,
  FolderSync,
  Gamepad2,
  HardDrive,
  Sparkles,
  Trophy,
  UploadCloud,
} from 'lucide-react';
import { formatBytes } from '../api';
import type { ConsoleSummary, DashboardStats } from '../types';
import { ConsoleArtwork } from './ConsoleArtwork';
import { GameCard } from './GameCard';

interface Props {
  stats: DashboardStats | null;
  consoles: ConsoleSummary[];
  onSelectGame: (gameId: number) => void;
  onSelectConsole: (systemId: string) => void;
  onNavigate: (tab: 'dashboard' | 'library' | 'import' | 'settings') => void;
}

export const DashboardView: React.FC<Props> = ({
  stats,
  consoles,
  onSelectGame,
  onSelectConsole,
  onNavigate,
}) => {
  const consoleMap = new Map(consoles.map((c) => [c.id, c]));

  return (
    <div className="space-y-8">
      {/* Hero Banner */}
      <div className="relative overflow-hidden rounded-3xl glass-card p-7 sm:p-9 border border-white/10">
        <div className="pointer-events-none absolute -top-24 -right-24 w-96 h-96 rounded-full bg-violet-600/20 blur-[100px]" />
        <div className="pointer-events-none absolute -bottom-24 left-1/3 w-80 h-80 rounded-full bg-cyan-500/15 blur-[100px]" />

        <div className="relative z-10 flex flex-col lg:flex-row lg:items-center justify-between gap-6">
          <div>
            <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-violet-500/15 border border-violet-500/30 text-violet-300 text-xs font-medium mb-3">
              <Sparkles className="w-3.5 h-3.5" />
              Compatible ES-DE • ScreenScraper • RetroAchievements
            </div>
            <h1 className="text-3xl sm:text-4xl font-bold text-white tracking-tight">
              Votre Bibliothèque Rétro
            </h1>
            <p className="text-slate-400 mt-2 max-w-2xl text-sm sm:text-base">
              Organisez vos ROMs selon l’arborescence ES-DE, enrichissez automatiquement vos jaquettes et suivez vos jeux compatibles RetroAchievements.
            </p>
          </div>

          <div className="flex flex-wrap gap-3 shrink-0">
            <button
              onClick={() => onNavigate('import')}
              className="px-5 py-3 rounded-xl bg-gradient-to-r from-violet-600 to-indigo-600 hover:from-violet-500 hover:to-indigo-500 text-white font-semibold text-sm shadow-lg shadow-violet-600/25 flex items-center gap-2 transition cursor-pointer"
            >
              <UploadCloud className="w-4 h-4" />
              Importer des ROMs
            </button>
            <button
              onClick={() => onNavigate('settings')}
              className="px-4 py-3 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-200 font-medium text-sm flex items-center gap-2 transition cursor-pointer"
            >
              <FolderSync className="w-4 h-4" />
              Configurer & Scanner
            </button>
          </div>
        </div>
      </div>

      {/* Stats Grid */}
      <div className="grid grid-cols-2 lg:grid-cols-4 gap-4">
        <StatCard
          icon={<Gamepad2 className="w-5 h-5 text-violet-400" />}
          label="ROMs indexées"
          value={String(stats?.total_games ?? 0)}
          sub={`${stats?.total_consoles_with_games ?? 0} consoles actives`}
          glow="rgba(124,58,237,0.18)"
        />
        <StatCard
          icon={<Sparkles className="w-5 h-5 text-cyan-400" />}
          label="Jeux scrapés"
          value={String(stats?.total_scraped ?? 0)}
          sub="ScreenScraper"
          glow="rgba(6,182,212,0.16)"
        />
        <StatCard
          icon={<Trophy className="w-5 h-5 text-amber-400" />}
          label="RetroAchievements"
          value={String(stats?.total_with_ra ?? 0)}
          sub="Jeux avec succès"
          glow="rgba(245,158,11,0.16)"
        />
        <StatCard
          icon={<HardDrive className="w-5 h-5 text-emerald-400" />}
          label="Espace utilisé"
          value={formatBytes(stats?.total_size_bytes ?? 0)}
          sub="Stockage NAS"
          glow="rgba(16,185,129,0.16)"
        />
      </div>

      {/* Top Consoles */}
      <div>
        <div className="flex items-center justify-between mb-4">
          <h2 className="text-lg font-bold text-white flex items-center gap-2">
            <Disc3 className="w-5 h-5 text-violet-400" />
            Consoles
          </h2>
          <button
            onClick={() => onNavigate('library')}
            className="text-xs font-medium text-violet-300 hover:text-violet-200 flex items-center gap-1 cursor-pointer"
          >
            Toutes les consoles ({consoles.length})
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
        </div>

        <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 gap-4">
          {(stats?.top_consoles || consoles.slice(0, 8)).map((c) => (
            <button
              key={c.id}
              onClick={() => onSelectConsole(c.id)}
              className="group text-left glass-card rounded-2xl overflow-hidden relative hover:-translate-y-1 hover:border-white/20 transition-all cursor-pointer"
            >
              <div
                className="h-24 flex items-center justify-center relative border-b border-white/8"
                style={{
                  background: `radial-gradient(ellipse 85% 85% at 50% 45%, ${c.accent_color}30, #0a0e1a 82%)`,
                }}
              >
                <div className="transition-transform duration-300 group-hover:scale-110">
                  <ConsoleArtwork
                    systemId={c.id}
                    accentColor={c.accent_color}
                    className="w-28 h-18"
                  />
                </div>
                <span
                  className="absolute top-2 left-2 px-2 py-0.5 rounded-md text-[10px] font-bold uppercase tracking-wider text-white"
                  style={{ backgroundColor: `${c.accent_color}dd` }}
                >
                  {c.short_name}
                </span>
                <span className="absolute top-2 right-2 text-[10px] font-mono text-slate-400">
                  {c.release_year}
                </span>
              </div>
              <div className="p-3.5">
                <div className="font-semibold text-sm text-white truncate">{c.name}</div>
                <div className="flex items-center justify-between mt-1.5 text-xs text-slate-400">
                  <span>{c.manufacturer}</span>
                  <span className="font-semibold text-slate-200">
                    {c.rom_count} {c.rom_count > 1 ? 'ROMs' : 'ROM'}
                  </span>
                </div>
              </div>
            </button>
          ))}
        </div>
      </div>

      {/* Recent Games */}
      <div>
        <div className="flex items-center justify-between mb-4">
          <h2 className="text-lg font-bold text-white">Ajouts récents</h2>
          <button
            onClick={() => onNavigate('library')}
            className="text-xs font-medium text-violet-300 hover:text-violet-200 flex items-center gap-1 cursor-pointer"
          >
            Explorer la bibliothèque
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
        </div>

        {stats && stats.recent_games.length > 0 ? (
          <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-5 gap-4">
            {stats.recent_games.map((g) => (
              <GameCard
                key={g.id}
                game={g}
                consoleInfo={consoleMap.get(g.system_id)}
                onSelect={onSelectGame}
                uniformAspect
              />
            ))}
          </div>
        ) : (
          <div className="glass-card rounded-2xl p-10 text-center border-dashed border-white/15">
            <Gamepad2 className="w-10 h-10 text-slate-500 mx-auto mb-3" />
            <p className="text-slate-300 font-medium">Aucune ROM dans la bibliothèque pour l’instant</p>
            <p className="text-sm text-slate-500 mt-1">
              Importez vos premières ROMs ou scannez votre dossier ES-DE existant dans Configuration.
            </p>
          </div>
        )}
      </div>
    </div>
  );
};

const StatCard: React.FC<{
  icon: React.ReactNode;
  label: string;
  value: string;
  sub: string;
  glow: string;
}> = ({ icon, label, value, sub, glow }) => (
  <div className="glass-card rounded-2xl p-5 relative overflow-hidden">
    <div
      className="pointer-events-none absolute -top-8 -right-8 w-24 h-24 rounded-full blur-2xl"
      style={{ backgroundColor: glow }}
    />
    <div className="flex items-center justify-between mb-3">
      <span className="text-xs font-medium text-slate-400">{label}</span>
      <div className="w-9 h-9 rounded-xl bg-white/5 border border-white/10 flex items-center justify-center">
        {icon}
      </div>
    </div>
    <div className="text-2xl sm:text-3xl font-bold text-white font-display">{value}</div>
    <div className="text-xs text-slate-500 mt-1">{sub}</div>
  </div>
);
