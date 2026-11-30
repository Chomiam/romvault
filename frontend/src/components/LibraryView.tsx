import React, { useEffect, useState } from 'react';
import {
  ArrowLeft,
  FolderCheck,
  Gamepad2,
  Grid2X2,
  Search,
  SlidersHorizontal,
  Trophy,
} from 'lucide-react';
import { api } from '../api';
import type { ConsoleSummary, Game } from '../types';
import { GameCard } from './GameCard';

interface Props {
  consoles: ConsoleSummary[];
  selectedConsoleId: string | null;
  onSelectConsole: (id: string | null) => void;
  onSelectGame: (id: number) => void;
  refreshTrigger: number;
}

export const LibraryView: React.FC<Props> = ({
  consoles,
  selectedConsoleId,
  onSelectConsole,
  onSelectGame,
  refreshTrigger,
}) => {
  const [category, setCategory] = useState<string>('all');
  const [onlyWithRoms, setOnlyWithRoms] = useState(false);
  const [consoleSearch, setConsoleSearch] = useState('');

  // Game filters
  const [games, setGames] = useState<Game[]>([]);
  const [loadingGames, setLoadingGames] = useState(false);
  const [search, setSearch] = useState('');
  const [hasRa, setHasRa] = useState(false);
  const [sort, setSort] = useState('title');

  const consoleMap = new Map(consoles.map((c) => [c.id, c]));
  const activeConsole = selectedConsoleId ? consoleMap.get(selectedConsoleId) : null;

  useEffect(() => {
    if (selectedConsoleId === null) return;
    let cancelled = false;
    setLoadingGames(true);
    api
      .listGames({
        system: selectedConsoleId === 'all' ? undefined : selectedConsoleId,
        search: search || undefined,
        has_ra: hasRa || undefined,
        sort,
      })
      .then((res) => {
        if (!cancelled) setGames(res);
      })
      .catch(() => {})
      .finally(() => {
        if (!cancelled) setLoadingGames(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedConsoleId, search, hasRa, sort, refreshTrigger]);

  // View 1: Consoles Showcase
  if (selectedConsoleId === null) {
    const filteredConsoles = consoles.filter((c) => {
      if (category !== 'all' && c.category !== category) return false;
      if (onlyWithRoms && c.rom_count === 0) return false;
      if (consoleSearch.trim()) {
        const q = consoleSearch.toLowerCase();
        return (
          c.name.toLowerCase().includes(q) ||
          c.short_name.toLowerCase().includes(q) ||
          c.manufacturer.toLowerCase().includes(q) ||
          c.id.toLowerCase().includes(q)
        );
      }
      return true;
    });

    return (
      <div className="space-y-6">
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div>
            <h1 className="text-2xl sm:text-3xl font-bold text-white">Consoles ES-DE</h1>
            <p className="text-sm text-slate-400 mt-1">
              Sélectionnez une console pour parcourir ses jeux, jaquettes et RetroAchievements.
            </p>
          </div>
          <button
            onClick={() => onSelectConsole('all')}
            className="px-4 py-2.5 rounded-xl bg-violet-600/20 hover:bg-violet-600/30 border border-violet-500/35 text-violet-200 text-sm font-medium flex items-center gap-2 transition cursor-pointer w-fit"
          >
            <Grid2X2 className="w-4 h-4" />
            Voir tous les jeux
          </button>
        </div>

        {/* Filters */}
        <div className="flex flex-wrap items-center gap-3">
          <div className="relative flex-1 min-w-[220px] max-w-sm">
            <Search className="w-4 h-4 text-slate-500 absolute left-3.5 top-1/2 -translate-y-1/2" />
            <input
              type="text"
              value={consoleSearch}
              onChange={(e) => setConsoleSearch(e.target.value)}
              placeholder="Filtrer une console (SNES, PS1, Sega...)"
              className="w-full pl-10 pr-4 py-2 rounded-xl bg-slate-950/70 border border-white/10 text-sm text-white placeholder-slate-500 focus:outline-none focus:border-violet-500/60"
            />
          </div>

          <div className="flex items-center gap-1.5 bg-slate-950/70 border border-white/10 rounded-xl p-1">
            {[
              { id: 'all', label: 'Toutes' },
              { id: 'console', label: 'Salon' },
              { id: 'handheld', label: 'Portables' },
              { id: 'arcade', label: 'Arcade' },
              { id: 'computer', label: 'Ordinateurs' },
            ].map((cat) => (
              <button
                key={cat.id}
                onClick={() => setCategory(cat.id)}
                className={`px-3 py-1.5 rounded-lg text-xs font-medium transition cursor-pointer ${
                  category === cat.id
                    ? 'bg-violet-600 text-white shadow'
                    : 'text-slate-400 hover:text-white'
                }`}
              >
                {cat.label}
              </button>
            ))}
          </div>

          <label className="flex items-center gap-2 text-xs text-slate-300 cursor-pointer select-none px-3 py-2 rounded-xl bg-slate-950/60 border border-white/10">
            <input
              type="checkbox"
              checked={onlyWithRoms}
              onChange={(e) => setOnlyWithRoms(e.target.checked)}
              className="accent-violet-500 rounded"
            />
            Avec ROMs uniquement
          </label>
        </div>

        {/* Consoles Grid */}
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-4">
          {filteredConsoles.map((c) => (
            <button
              key={c.id}
              onClick={() => onSelectConsole(c.id)}
              className="group text-left glass-card rounded-2xl p-5 relative overflow-hidden transition-all duration-300 hover:-translate-y-1 hover:border-white/20 cursor-pointer"
            >
              <div
                className="pointer-events-none absolute -top-12 -right-12 w-36 h-36 rounded-full opacity-20 group-hover:opacity-40 blur-2xl transition-opacity"
                style={{ backgroundColor: c.accent_color }}
              />
              <div
                className="absolute inset-x-0 bottom-0 h-[2px] opacity-40 group-hover:opacity-100 transition-opacity"
                style={{ background: `linear-gradient(90deg, ${c.accent_color}, transparent)` }}
              />

              <div className="flex items-center justify-between gap-2 mb-4">
                <span
                  className="px-3 py-1 rounded-lg text-xs font-bold uppercase tracking-wider text-white shadow"
                  style={{ backgroundColor: `${c.accent_color}dd` }}
                >
                  {c.short_name}
                </span>
                <div className="flex items-center gap-2">
                  {c.folder_exists && (
                    <span title={`Dossier ES-DE /${c.id} présent`}>
                      <FolderCheck className="w-4 h-4 text-emerald-400/80" />
                    </span>
                  )}
                  <span className="text-xs font-mono text-slate-500">{c.release_year}</span>
                </div>
              </div>

              <h3 className="font-bold text-base text-white group-hover:text-violet-200 transition truncate">
                {c.name}
              </h3>
              <p className="text-xs text-slate-400 mt-0.5">
                {c.manufacturer} • <span className="font-mono text-slate-500">/{c.id}</span>
              </p>

              <div className="flex items-center justify-between mt-4 pt-3 border-t border-white/8 text-xs">
                <span className="font-semibold text-white">
                  {c.rom_count} {c.rom_count > 1 ? 'jeux' : 'jeu'}
                </span>
                <div className="flex items-center gap-2.5 text-slate-400">
                  {c.ra_count > 0 && (
                    <span className="flex items-center gap-1 text-amber-400 font-medium">
                      <Trophy className="w-3.5 h-3.5" />
                      {c.ra_count}
                    </span>
                  )}
                  <span className="font-mono text-[10px] text-slate-500">
                    {c.extensions.slice(0, 3).map((e) => `.${e}`).join(' ')}
                  </span>
                </div>
              </div>
            </button>
          ))}
        </div>
      </div>
    );
  }

  // View 2: Games inside selected Console (or 'all')
  const accent = activeConsole?.accent_color || '#7c3aed';

  return (
    <div className="space-y-6">
      {/* Console Header */}
      <div className="glass-card rounded-3xl p-6 relative overflow-hidden">
        <div
          className="pointer-events-none absolute -top-20 -right-20 w-80 h-80 rounded-full opacity-25 blur-[90px]"
          style={{ backgroundColor: accent }}
        />
        <div className="relative z-10 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div className="flex items-center gap-4">
            <button
              onClick={() => onSelectConsole(null)}
              className="w-10 h-10 rounded-xl bg-white/5 hover:bg-white/10 border border-white/10 text-slate-200 flex items-center justify-center transition cursor-pointer shrink-0"
              title="Retour aux consoles"
            >
              <ArrowLeft className="w-5 h-5" />
            </button>
            <div>
              <div className="flex items-center gap-2.5">
                {activeConsole && (
                  <span
                    className="px-2.5 py-0.5 rounded-md text-xs font-bold uppercase text-white"
                    style={{ backgroundColor: accent }}
                  >
                    {activeConsole.short_name}
                  </span>
                )}
                <h1 className="text-2xl font-bold text-white">
                  {activeConsole ? activeConsole.name : 'Tous les jeux'}
                </h1>
              </div>
              <p className="text-xs text-slate-400 mt-1">
                {activeConsole
                  ? `${activeConsole.manufacturer} (${activeConsole.release_year}) • Dossier ES-DE : /${activeConsole.id} • Extensions : ${activeConsole.extensions.map((e) => `.${e}`).join(', ')}`
                  : 'Vue globale de toute votre bibliothèque de ROMs'}
              </p>
            </div>
          </div>

          <div className="text-sm font-semibold text-slate-300 shrink-0">
            {games.length} {games.length > 1 ? 'jeux affichés' : 'jeu affiché'}
          </div>
        </div>
      </div>

      {/* Filter Toolbar */}
      <div className="flex flex-wrap items-center gap-3">
        <div className="relative flex-1 min-w-[220px]">
          <Search className="w-4 h-4 text-slate-500 absolute left-3.5 top-1/2 -translate-y-1/2" />
          <input
            type="text"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Rechercher un jeu, genre, développeur..."
            className="w-full pl-10 pr-4 py-2.5 rounded-xl bg-slate-950/70 border border-white/10 text-sm text-white placeholder-slate-500 focus:outline-none focus:border-violet-500/60"
          />
        </div>

        <button
          onClick={() => setHasRa((v) => !v)}
          className={`px-3.5 py-2.5 rounded-xl border text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer ${
            hasRa
              ? 'bg-amber-500/20 border-amber-500/40 text-amber-300'
              : 'bg-slate-950/70 border-white/10 text-slate-400 hover:text-white'
          }`}
        >
          <Trophy className="w-3.5 h-3.5" />
          RetroAchievements
        </button>

        <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-slate-950/70 border border-white/10">
          <SlidersHorizontal className="w-3.5 h-3.5 text-slate-500" />
          <select
            value={sort}
            onChange={(e) => setSort(e.target.value)}
            className="bg-transparent text-xs text-slate-200 focus:outline-none cursor-pointer"
          >
            <option value="title" className="bg-slate-900">Tri : Titre (A-Z)</option>
            <option value="recent" className="bg-slate-900">Tri : Ajouts récents</option>
            <option value="rating" className="bg-slate-900">Tri : Meilleures notes</option>
            <option value="ra" className="bg-slate-900">Tri : Succès RA</option>
            <option value="size" className="bg-slate-900">Tri : Taille fichier</option>
          </select>
        </div>
      </div>

      {/* Games Grid */}
      {loadingGames ? (
        <div className="py-16 flex justify-center">
          <div className="w-8 h-8 border-2 border-violet-500/30 border-t-violet-400 rounded-full animate-spin" />
        </div>
      ) : games.length > 0 ? (
        <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-5 gap-4">
          {games.map((g) => (
            <GameCard
              key={g.id}
              game={g}
              consoleInfo={consoleMap.get(g.system_id)}
              onSelect={onSelectGame}
            />
          ))}
        </div>
      ) : (
        <div className="glass-card rounded-2xl p-12 text-center border-dashed border-white/15">
          <Gamepad2 className="w-10 h-10 text-slate-500 mx-auto mb-3" />
          <p className="text-slate-300 font-medium">Aucun jeu trouvé</p>
          <p className="text-xs text-slate-500 mt-1">
            Importez des ROMs dans cette console ou lancez un scan depuis Configuration.
          </p>
        </div>
      )}
    </div>
  );
};
