import React, { useEffect, useState } from 'react';
import {
  ArrowLeft,
  Download,
  FolderCheck,
  Gamepad2,
  Grid2X2,
  LayoutGrid,
  List,
  Search,
  SlidersHorizontal,
  Star,
  Trophy,
  ZoomIn,
  ZoomOut,
} from 'lucide-react';
import { api, formatBytes } from '../api';
import { getBoxArtProfile } from '../boxArtFormat';
import type { ConsoleSummary, Game } from '../types';
import { ConsoleArtwork } from './ConsoleArtwork';
import { GameCard } from './GameCard';
import { RegionBadges } from './RegionFlags';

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
  const [viewMode, setViewMode] = useState<'grid' | 'list'>(() => {
    try {
      return localStorage.getItem('romvault_library_view_mode') === 'list' ? 'list' : 'grid';
    } catch {
      return 'grid';
    }
  });
  const [zoomLevel, setZoomLevel] = useState<number>(() => {
    try {
      const saved = parseInt(localStorage.getItem('romvault_library_zoom') || '3', 10);
      return saved >= 1 && saved <= 5 ? saved : 3;
    } catch {
      return 3;
    }
  });

  const handleSetViewMode = (mode: 'grid' | 'list') => {
    setViewMode(mode);
    try {
      localStorage.setItem('romvault_library_view_mode', mode);
    } catch {}
  };

  const handleSetZoom = (z: number) => {
    const clamped = Math.max(1, Math.min(5, z));
    setZoomLevel(clamped);
    try {
      localStorage.setItem('romvault_library_zoom', String(clamped));
    } catch {}
  };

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
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-5">
          {filteredConsoles.map((c) => (
            <button
              key={c.id}
              onClick={() => onSelectConsole(c.id)}
              className="group text-left glass-card rounded-2xl overflow-hidden relative transition-all duration-300 hover:-translate-y-1.5 hover:border-white/25 hover:shadow-2xl cursor-pointer flex flex-col"
            >
              {/* Visual Console Artwork Banner */}
              <div
                className="relative h-32 w-full flex items-center justify-center overflow-hidden border-b border-white/8"
                style={{
                  background: `radial-gradient(ellipse 85% 85% at 50% 45%, ${c.accent_color}33, #0a0e1a 82%)`,
                }}
              >
                {/* Subtle grid backdrop */}
                <div
                  className="pointer-events-none absolute inset-0 opacity-[0.07]"
                  style={{
                    backgroundImage:
                      'linear-gradient(to right, #fff 1px, transparent 1px), linear-gradient(to bottom, #fff 1px, transparent 1px)',
                    backgroundSize: '20px 20px',
                  }}
                />

                {/* Console SVG Illustration */}
                <div className="relative z-10 transition-transform duration-300 group-hover:scale-110 drop-shadow-[0_10px_20px_rgba(0,0,0,0.6)]">
                  <ConsoleArtwork
                    systemId={c.id}
                    accentColor={c.accent_color}
                    className="w-36 h-24"
                  />
                </div>

                {/* Top-left short badge */}
                <span
                  className="absolute top-3 left-3 z-20 px-2.5 py-0.5 rounded-md text-[11px] font-bold uppercase tracking-wider text-white shadow-md"
                  style={{ backgroundColor: `${c.accent_color}dd` }}
                >
                  {c.short_name}
                </span>

                {/* Top-right year + folder status */}
                <div className="absolute top-3 right-3 z-20 flex items-center gap-1.5 px-2 py-0.5 rounded-md bg-slate-950/70 border border-white/10 backdrop-blur-sm">
                  {c.folder_exists && (
                    <span title={`Dossier ES-DE /${c.id} présent`}>
                      <FolderCheck className="w-3.5 h-3.5 text-emerald-400" />
                    </span>
                  )}
                  <span className="text-[11px] font-mono text-slate-300">{c.release_year}</span>
                </div>
              </div>

              {/* Card Body */}
              <div className="p-4 flex-1 flex flex-col justify-between">
                <div>
                  <h3 className="font-bold text-base text-white group-hover:text-violet-200 transition truncate">
                    {c.name}
                  </h3>
                  <p className="text-xs text-slate-400 mt-0.5">
                    {c.manufacturer} • <span className="font-mono text-slate-500">/{c.id}</span>
                  </p>
                </div>

                <div className="flex items-center justify-between mt-4 pt-3 border-t border-white/8 text-xs">
                  <span className="font-bold text-white">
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
              </div>

              {/* Bottom accent line */}
              <div
                className="h-[2px] w-full opacity-50 group-hover:opacity-100 transition-opacity"
                style={{ background: `linear-gradient(90deg, ${c.accent_color}, transparent)` }}
              />
            </button>
          ))}
        </div>
      </div>
    );
  }

  // View 2: Games inside selected Console (or 'all')
  const accent = activeConsole?.accent_color || '#7c3aed';
  const boxProfile = getBoxArtProfile(selectedConsoleId);
  const isMixedAll = selectedConsoleId === 'all';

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
            {activeConsole && (
              <div className="hidden sm:flex items-center justify-center w-20 h-14 rounded-xl bg-slate-950/60 border border-white/10 shrink-0 p-1.5">
                <ConsoleArtwork
                  systemId={activeConsole.id}
                  accentColor={activeConsole.accent_color}
                  className="w-full h-full"
                />
              </div>
            )}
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

          <div className="flex flex-col items-end gap-1 shrink-0">
            <div className="text-sm font-semibold text-slate-300">
              {games.length} {games.length > 1 ? 'jeux affichés' : 'jeu affiché'}
            </div>
            {!isMixedAll && (
              <span className="px-2 py-0.5 rounded-md bg-white/5 border border-white/10 text-[11px] text-slate-400">
                {boxProfile.label}
              </span>
            )}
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

        {/* Grid Zoom Control (only in Grid mode) */}
        {viewMode === 'grid' && (
          <div
            className="flex items-center gap-2 px-2.5 py-1.5 rounded-xl bg-slate-950/70 border border-white/10"
            title="Zoom / densité de la grille"
          >
            <button
              type="button"
              onClick={() => handleSetZoom(zoomLevel - 1)}
              disabled={zoomLevel <= 1}
              className="p-1 rounded-lg text-slate-400 hover:text-white disabled:opacity-30 transition cursor-pointer"
              title="Dézoomer (plus de jeux par ligne)"
            >
              <ZoomOut className="w-3.5 h-3.5" />
            </button>
            <input
              type="range"
              min={1}
              max={5}
              step={1}
              value={zoomLevel}
              onChange={(e) => handleSetZoom(parseInt(e.target.value, 10))}
              className="w-16 sm:w-20 accent-violet-500 cursor-pointer h-1.5"
              aria-label="Niveau de zoom de la grille"
            />
            <button
              type="button"
              onClick={() => handleSetZoom(zoomLevel + 1)}
              disabled={zoomLevel >= 5}
              className="p-1 rounded-lg text-slate-400 hover:text-white disabled:opacity-30 transition cursor-pointer"
              title="Zoomer (jaquettes plus grandes)"
            >
              <ZoomIn className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        {/* Grid / List View Switcher */}
        <div className="flex items-center gap-1 p-1 rounded-xl bg-slate-950/70 border border-white/10">
          <button
            type="button"
            onClick={() => handleSetViewMode('grid')}
            className={`px-2.5 py-1.5 rounded-lg text-xs font-medium flex items-center gap-1.5 transition cursor-pointer ${
              viewMode === 'grid'
                ? 'bg-violet-600 text-white shadow'
                : 'text-slate-400 hover:text-white'
            }`}
            title="Vue Grille"
          >
            <LayoutGrid className="w-3.5 h-3.5" />
            <span className="hidden sm:inline">Grille</span>
          </button>
          <button
            type="button"
            onClick={() => handleSetViewMode('list')}
            className={`px-2.5 py-1.5 rounded-lg text-xs font-medium flex items-center gap-1.5 transition cursor-pointer ${
              viewMode === 'list'
                ? 'bg-violet-600 text-white shadow'
                : 'text-slate-400 hover:text-white'
            }`}
            title="Vue Liste"
          >
            <List className="w-3.5 h-3.5" />
            <span className="hidden sm:inline">Liste</span>
          </button>
        </div>
      </div>

      {/* Games Grid or List */}
      {loadingGames ? (
        <div className="py-16 flex justify-center">
          <div className="w-8 h-8 border-2 border-violet-500/30 border-t-violet-400 rounded-full animate-spin" />
        </div>
      ) : games.length > 0 ? (
        viewMode === 'grid' ? (
          <div
            className="grid gap-4"
            style={{
              gridTemplateColumns: (() => {
                const isLandscape = !isMixedAll && boxProfile.shape === 'landscape';
                const isTall = !isMixedAll && boxProfile.shape === 'tall';
                const widths = isLandscape
                  ? [180, 225, 270, 330, 400]
                  : isTall
                  ? [115, 145, 175, 215, 265]
                  : [125, 155, 190, 235, 290];
                const minPx = widths[zoomLevel - 1] ?? 190;
                return `repeat(auto-fill, minmax(${minPx}px, 1fr))`;
              })(),
            }}
          >
            {games.map((g) => (
              <GameCard
                key={g.id}
                game={g}
                consoleInfo={consoleMap.get(g.system_id)}
                onSelect={onSelectGame}
                uniformAspect={isMixedAll}
              />
            ))}
          </div>
        ) : (
          <div className="glass-card rounded-2xl overflow-hidden divide-y divide-white/6 border border-white/10">
            {games.map((g) => {
              const cInfo = consoleMap.get(g.system_id);
              const gAccent = cInfo?.accent_color || '#7c3aed';
              const gProfile = getBoxArtProfile(g.system_id);
              const cover = g.box_art_url || g.screenshot_url;
              const thumbWidth =
                gProfile.shape === 'landscape'
                  ? 'w-16'
                  : gProfile.shape === 'square'
                  ? 'w-12'
                  : 'w-11';
              return (
                <div
                  key={g.id}
                  onClick={() => onSelectGame(g.id)}
                  className="group flex items-center gap-3.5 px-4 py-2.5 hover:bg-white/[0.04] transition cursor-pointer"
                >
                  {/* Box-art thumbnail respecting console format */}
                  <div
                    className={`relative ${thumbWidth} ${gProfile.aspectClass} rounded-lg overflow-hidden bg-slate-950 border border-white/10 shrink-0 flex items-center justify-center`}
                  >
                    {cover ? (
                      <>
                        <img
                          src={cover}
                          alt=""
                          aria-hidden="true"
                          loading="lazy"
                          className="pointer-events-none absolute inset-0 w-full h-full object-cover scale-110 blur-md opacity-35"
                        />
                        <img
                          src={cover}
                          alt={g.title}
                          loading="lazy"
                          className="relative z-[1] w-full h-full object-contain"
                        />
                      </>
                    ) : (
                      <Gamepad2 className="w-4 h-4 opacity-50" style={{ color: gAccent }} />
                    )}
                  </div>

                  {/* Main title & metadata */}
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-semibold text-sm text-white group-hover:text-violet-300 transition truncate">
                        {g.title}
                      </span>
                      {isMixedAll && (
                        <span
                          className="px-1.5 py-0.5 rounded text-[10px] font-bold uppercase text-white shrink-0"
                          style={{ backgroundColor: `${gAccent}cc` }}
                        >
                          {cInfo?.short_name || g.system_id}
                        </span>
                      )}
                      <RegionBadges region={g.region} languages={g.languages} compact />
                      {g.updates_count > 0 && (
                        <span className="px-1.5 py-0.5 rounded bg-cyan-500/20 border border-cyan-500/35 text-cyan-300 text-[10px] font-bold uppercase">
                          {g.updates_count > 1 ? `${g.updates_count} UPD` : 'UPD'}
                        </span>
                      )}
                      {g.dlcs_count > 0 && (
                        <span className="px-1.5 py-0.5 rounded bg-fuchsia-500/20 border border-fuchsia-500/35 text-fuchsia-300 text-[10px] font-bold uppercase">
                          {g.dlcs_count} DLC
                        </span>
                      )}
                    </div>
                    <div className="text-xs text-slate-400 truncate mt-0.5">
                      {[g.genre, g.release_date?.slice(0, 4), g.developer || g.publisher]
                        .filter(Boolean)
                        .join(' • ') || g.filename}
                    </div>
                  </div>

                  {/* Right stats & download */}
                  <div className="flex items-center gap-3 sm:gap-4 shrink-0 text-xs">
                    {g.rating != null && g.rating > 0 && (
                      <span className="hidden sm:flex items-center gap-1 text-amber-400 font-semibold">
                        <Star className="w-3.5 h-3.5 fill-amber-400" />
                        {g.rating.toFixed(1)}
                      </span>
                    )}
                    {g.ra_achievements_count > 0 && (
                      <span
                        title={`${g.ra_achievements_count} RetroAchievements (${g.ra_points} pts)`}
                        className="hidden md:flex items-center gap-1 px-2 py-0.5 rounded-md bg-amber-500/15 border border-amber-500/30 text-amber-300 font-semibold"
                      >
                        <Trophy className="w-3 h-3" />
                        {g.ra_achievements_count}
                      </span>
                    )}
                    <span className="font-mono text-[11px] text-slate-400 w-16 text-right">
                      {formatBytes(g.file_size)}
                    </span>
                    {!g.file_path.startsWith('pending://') && (
                      <a
                        href={`/api/games/${g.id}/download`}
                        onClick={(e) => e.stopPropagation()}
                        title="Télécharger la ROM"
                        className="w-8 h-8 rounded-lg bg-white/5 hover:bg-violet-600 border border-white/10 hover:border-violet-400 text-slate-300 hover:text-white flex items-center justify-center transition"
                      >
                        <Download className="w-3.5 h-3.5" />
                      </a>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )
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
