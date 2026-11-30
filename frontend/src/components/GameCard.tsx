import React from 'react';
import { Download, Gamepad2, Star, Trophy } from 'lucide-react';
import { formatBytes } from '../api';
import { getBoxArtProfile } from '../boxArtFormat';
import type { ConsoleSummary, Game } from '../types';
import { RegionBadges } from './RegionFlags';

interface Props {
  game: Game;
  consoleInfo?: ConsoleSummary;
  onSelect: (gameId: number) => void;
  /** Force a uniform 5:7 container in mixed-console grids (Dashboard / All games) */
  uniformAspect?: boolean;
}

export const GameCard: React.FC<Props> = ({ game, consoleInfo, onSelect, uniformAspect = false }) => {
  const accent = consoleInfo?.accent_color || '#7c3aed';
  const cover = game.box_art_url || game.screenshot_url;
  const boxProfile = getBoxArtProfile(game.system_id);
  const aspectClass = uniformAspect ? 'aspect-[5/7]' : boxProfile.aspectClass;

  return (
    <div
      onClick={() => onSelect(game.id)}
      className="group relative glass-card rounded-2xl overflow-hidden cursor-pointer transition-all duration-300 hover:-translate-y-1 hover:border-white/20 hover:shadow-2xl"
      style={{
        boxShadow: '0 8px 30px rgba(0,0,0,0.35)',
      }}
    >
      {/* Top hover glow line */}
      <div
        className="absolute inset-x-0 top-0 h-[2px] opacity-0 group-hover:opacity-100 transition-opacity z-20"
        style={{ background: `linear-gradient(90deg, transparent, ${accent}, transparent)` }}
      />

      {/* Cover Area adapted to the console's physical box format */}
      <div className={`relative ${aspectClass} bg-[#0a0e1a] overflow-hidden flex items-center justify-center`}>
        {cover ? (
          <>
            {/* Ambient blurred backdrop prevents ugly black bars on regional ratio variations */}
            <img
              src={cover}
              alt=""
              aria-hidden="true"
              loading="lazy"
              className="pointer-events-none absolute inset-0 w-full h-full object-cover scale-115 blur-xl opacity-35"
            />
            <img
              src={cover}
              alt={game.title}
              loading="lazy"
              className="relative z-[1] w-full h-full object-contain transition-transform duration-500 group-hover:scale-[1.04] drop-shadow-[0_6px_16px_rgba(0,0,0,0.65)]"
            />
          </>
        ) : (
          <div
            className="w-full h-full flex flex-col items-center justify-center p-5 text-center relative"
            style={{
              background: `radial-gradient(circle at 50% 35%, ${accent}28, #090d19 75%)`,
            }}
          >
            <Gamepad2 className="w-11 h-11 mb-3 opacity-60" style={{ color: accent }} />
            <span className="text-xs font-mono uppercase tracking-widest text-slate-400">
              {consoleInfo?.short_name || game.system_id}
            </span>
            <span className="text-sm font-semibold text-slate-200 mt-1 line-clamp-3">
              {game.title}
            </span>
          </div>
        )}

        {/* Gradient vignette */}
        <div className="absolute inset-0 bg-gradient-to-t from-[#0b0f1d] via-transparent to-black/30 opacity-85" />

        {/* Console Pill + Region Flag */}
        <div className="absolute top-2.5 left-2.5 z-10 flex items-center gap-1.5">
          <span
            className="px-2 py-0.5 rounded-md text-[10px] font-bold uppercase tracking-wider text-white shadow-md backdrop-blur-md"
            style={{ backgroundColor: `${accent}cc` }}
          >
            {consoleInfo?.short_name || game.system_id}
          </span>
          <RegionBadges region={game.region} languages={game.languages} compact />
        </div>

        {/* RetroAchievements Badge */}
        {game.ra_achievements_count > 0 && (
          <div
            title={`${game.ra_achievements_count} RetroAchievements (${game.ra_points} pts)`}
            className="absolute top-2.5 right-2.5 z-10 flex items-center gap-1 px-2 py-0.5 rounded-md bg-amber-500/90 text-slate-950 text-[10px] font-bold shadow-md"
          >
            <Trophy className="w-3 h-3" />
            {game.ra_achievements_count}
          </div>
        )}

        {/* Updates & DLC Badges */}
        {(game.updates_count > 0 || game.dlcs_count > 0) && (
          <div className="absolute bottom-2.5 left-2.5 z-10 flex items-center gap-1.5">
            {game.updates_count > 0 && (
              <span className="px-1.5 py-0.5 rounded bg-cyan-500/90 text-slate-950 text-[10px] font-bold uppercase shadow">
                {game.updates_count > 1 ? `${game.updates_count} UPD` : 'UPD'}
              </span>
            )}
            {game.dlcs_count > 0 && (
              <span className="px-1.5 py-0.5 rounded bg-fuchsia-500/90 text-white text-[10px] font-bold uppercase shadow">
                {game.dlcs_count} DLC
              </span>
            )}
          </div>
        )}

        {/* Quick download floating button */}
        {!game.file_path.startsWith('pending://') && (
          <a
            href={`/api/games/${game.id}/download`}
            onClick={(e) => e.stopPropagation()}
            title="Télécharger la ROM"
            className="absolute bottom-2.5 right-2.5 z-10 w-8 h-8 rounded-lg bg-slate-950/80 border border-white/15 hover:bg-violet-600 hover:border-violet-400 text-white flex items-center justify-center opacity-0 group-hover:opacity-100 transition-all backdrop-blur-md"
          >
            <Download className="w-4 h-4" />
          </a>
        )}
      </div>

      {/* Info Footer */}
      <div className="p-3.5">
        <h3 className="font-semibold text-sm text-white truncate group-hover:text-violet-300 transition-colors">
          {game.title}
        </h3>
        <div className="flex items-center justify-between mt-1.5 text-[11px] text-slate-400">
          <span className="truncate max-w-[60%]">
            {game.genre || game.release_date?.slice(0, 4) || formatBytes(game.file_size)}
          </span>
          <div className="flex items-center gap-2 shrink-0">
            {game.rating != null && game.rating > 0 && (
              <span className="flex items-center gap-0.5 text-amber-400 font-medium">
                <Star className="w-3 h-3 fill-amber-400" />
                {game.rating.toFixed(1)}
              </span>
            )}
            <span className="font-mono text-[10px] text-slate-500">
              {formatBytes(game.file_size)}
            </span>
          </div>
        </div>
      </div>
    </div>
  );
};
