import React, { useEffect, useMemo, useState } from 'react';
import {
  Award,
  ChevronDown,
  ChevronUp,
  Crown,
  Download,
  Fingerprint,
  Gamepad2,
  Link2,
  LogOut,
  Shield,
  ShieldCheck,
  Sparkles,
  Trophy,
  UploadCloud,
  UserCircle,
  Zap,
} from 'lucide-react';
import type { ConsoleSummary, User, UserProfile, UserProfileBadge } from '../types';
import { ProfileAvatar, ProfileBannerBackground } from './ProfileAvatar';

interface ProfileTopBarProps {
  user: User;
  profile: UserProfile | null;
  consoles: ConsoleSummary[];
  activeTab: string;
  onOpenProfile: () => void;
  onLogout: () => void;
}

const COMPACT_STORAGE_KEY = 'romvault_topbar_compact';

function readInitialCompact(): boolean {
  try {
    return window.localStorage.getItem(COMPACT_STORAGE_KEY) === '1';
  } catch {
    return false;
  }
}

function formatNumber(n: number): string {
  return n.toLocaleString('fr-FR');
}

function renderMiniBadgeIcon(icon: string, className: string): React.ReactNode {
  switch (icon) {
    case 'shield':
      return <ShieldCheck className={className} />;
    case 'fingerprint':
      return <Fingerprint className={className} />;
    case 'upload':
      return <UploadCloud className={className} />;
    case 'download':
      return <Download className={className} />;
    case 'sparkles':
      return <Sparkles className={className} />;
    case 'trophy':
      return <Trophy className={className} />;
    case 'crown':
      return <Crown className={className} />;
    default:
      return <Award className={className} />;
  }
}

function badgeTierClasses(tier: string): string {
  switch (tier) {
    case 'platinum':
      return 'bg-cyan-500/20 border-cyan-400/45 text-cyan-200 hover:bg-cyan-500/30';
    case 'gold':
      return 'bg-amber-500/20 border-amber-400/45 text-amber-200 hover:bg-amber-500/30';
    case 'silver':
      return 'bg-slate-300/15 border-slate-300/40 text-slate-100 hover:bg-slate-300/25';
    default:
      return 'bg-orange-500/20 border-orange-400/40 text-orange-200 hover:bg-orange-500/30';
  }
}

export const ProfileTopBar: React.FC<ProfileTopBarProps> = ({
  user,
  profile,
  consoles,
  activeTab,
  onOpenProfile,
  onLogout,
}) => {
  const [compact, setCompact] = useState<boolean>(readInitialCompact);

  useEffect(() => {
    try {
      window.localStorage.setItem(COMPACT_STORAGE_KEY, compact ? '1' : '0');
    } catch {
      // ignore storage errors
    }
  }, [compact]);

  const accent = profile?.accent_color || user.accent_color || '#7c3aed';
  const displayName = profile?.display_name || user.display_name || user.username;
  const avatarUrl = profile?.avatar_url ?? user.avatar_url;
  const bannerUrl = profile?.banner_url ?? null;
  const isAdmin = (profile?.role || user.role) === 'admin';

  const stats = profile?.stats;
  const rankLevel = stats?.rank_level ?? 1;
  const rankTitle = stats?.rank_title ?? 'Collectionneur';
  const xp = stats?.xp ?? 0;
  const nextRankXp = stats?.next_rank_xp ?? 100;
  const xpPct =
    nextRankXp <= xp
      ? 100
      : Math.min(100, Math.round((xp / Math.max(1, nextRankXp)) * 100));

  const unlockedBadges: UserProfileBadge[] = useMemo(
    () => (stats?.badges ?? []).filter((b) => b.unlocked),
    [stats?.badges]
  );
  const totalBadgesCount = stats?.badges?.length ?? 0;
  const visibleBadges = unlockedBadges.slice(0, 5);
  const extraBadgesCount = Math.max(0, unlockedBadges.length - visibleBadges.length);

  const favoriteConsole = useMemo(() => {
    const fav = profile?.favorite_console?.trim();
    if (!fav) return null;
    const matched = consoles.find(
      (c) =>
        c.id.toLowerCase() === fav.toLowerCase() ||
        c.name.toLowerCase() === fav.toLowerCase() ||
        c.short_name.toLowerCase() === fav.toLowerCase()
    );
    return {
      label: matched?.short_name || matched?.name || fav,
      color: matched?.accent_color || accent,
    };
  }, [profile?.favorite_console, consoles, accent]);

  const ra = profile?.ra_summary;
  const raLinked = Boolean(ra?.ra_linked);
  const raPoints = ra
    ? ra.total_points > 0
      ? ra.total_points
      : ra.total_softcore_points
    : 0;
  const raIsSoftcoreOnly = Boolean(
    ra && ra.total_points === 0 && ra.total_softcore_points > 0
  );

  const isProfileTab = activeTab === 'profile';

  return (
    <header className="sticky top-0 z-30 w-full overflow-hidden border-b border-white/10 bg-[#090d18]/95 shadow-[0_10px_34px_rgba(0,0,0,0.45)]">
      {/* User's custom profile banner background */}
      <ProfileBannerBackground
        bannerUrl={bannerUrl}
        accentColor={accent}
        className="absolute inset-0 pointer-events-none"
      />

      {/* Tuned readability scrim */}
      <div
        className={`absolute inset-0 pointer-events-none transition-opacity duration-300 ${
          compact
            ? 'bg-gradient-to-r from-[#090d18]/92 via-[#090d18]/86 to-[#090d18]/92 backdrop-blur-md'
            : 'bg-gradient-to-r from-[#090d18]/90 via-[#090d18]/74 to-[#090d18]/88 backdrop-blur-[2px]'
        }`}
      />

      {/* Subtle accent glow bottom hairline */}
      <div
        className="absolute bottom-0 inset-x-0 h-[1.5px] pointer-events-none"
        style={{
          background: `linear-gradient(90deg, transparent 0%, ${accent}b8 28%, ${accent}ff 50%, ${accent}b8 72%, transparent 100%)`,
          boxShadow: `0 0 14px ${accent}80`,
        }}
      />

      {compact ? (
        /* COMPACT PINNED BAR */
        <div className="relative z-10 max-w-[1600px] mx-auto px-4 sm:px-8 py-2 flex items-center justify-between gap-3">
          {/* Left: Compact Identity & Mini XP */}
          <div className="flex items-center gap-2.5 min-w-0">
            <button
              type="button"
              onClick={onOpenProfile}
              className="group flex items-center gap-2.5 min-w-0 text-left cursor-pointer"
              title="Ouvrir mon profil"
            >
              <ProfileAvatar
                avatarUrl={avatarUrl}
                displayName={displayName}
                username={user.username}
                accentColor={accent}
                size="xs"
                className="transition-transform group-hover:scale-105"
              />
              <span className="text-sm font-bold text-white truncate max-w-[140px] sm:max-w-[200px] group-hover:text-violet-200 transition">
                {displayName}
              </span>
            </button>

            <span
              className="px-2 py-0.5 rounded-full text-[10px] font-bold font-mono text-white shrink-0 border"
              style={{
                backgroundColor: `${accent}30`,
                borderColor: `${accent}70`,
              }}
            >
              Niv. {rankLevel}
            </span>

            <span className="hidden sm:inline-flex items-center gap-1 text-[11px] font-medium text-slate-300 truncate max-w-[160px]">
              <Crown className="w-3 h-3 shrink-0" style={{ color: accent }} />
              <span className="truncate">{rankTitle}</span>
            </span>

            {/* Inline Mini XP Bar */}
            {stats && (
              <div
                className="hidden lg:flex items-center gap-2 pl-2 border-l border-white/10"
                title={`${formatNumber(xp)} / ${formatNumber(nextRankXp)} XP (${xpPct}%)`}
              >
                <div className="w-24 h-1.5 rounded-full bg-slate-950/90 border border-white/10 overflow-hidden">
                  <div
                    className="h-full rounded-full transition-all duration-500"
                    style={{
                      width: `${Math.max(4, xpPct)}%`,
                      background: `linear-gradient(90deg, ${accent}, #38bdf8)`,
                    }}
                  />
                </div>
                <span className="text-[10px] font-mono text-slate-300">
                  {formatNumber(xp)} XP
                </span>
              </div>
            )}
          </div>

          {/* Right: Compact RA Pill + Controls */}
          <div className="flex items-center gap-1.5 sm:gap-2 shrink-0">
            {raLinked && ra ? (
              <button
                type="button"
                onClick={onOpenProfile}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-amber-500/15 hover:bg-amber-500/25 border border-amber-400/40 text-amber-200 text-[11px] font-semibold transition cursor-pointer shadow-[0_0_14px_rgba(251,191,36,0.14)]"
                title={`RetroAchievements (${ra.ra_username || user.username}) — ${formatNumber(
                  ra.awarded_achievements
                )} succès`}
              >
                <Trophy className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                <span className="font-mono font-bold text-amber-100">
                  {formatNumber(raPoints)} pts
                </span>
                <span className="hidden md:inline text-amber-300/80 text-[10px]">
                  • {formatNumber(ra.awarded_achievements)} succès
                </span>
              </button>
            ) : (
              <button
                type="button"
                onClick={onOpenProfile}
                className="hidden sm:inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-amber-500/10 hover:bg-amber-500/20 border border-amber-400/30 text-amber-200/90 text-[11px] font-medium transition cursor-pointer"
                title="Associer votre compte RetroAchievements"
              >
                <Trophy className="w-3.5 h-3.5 text-amber-400" />
                <span>Lier RA</span>
              </button>
            )}

            <button
              type="button"
              onClick={() => setCompact(false)}
              className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-white/[0.06] hover:bg-white/[0.12] border border-white/10 text-slate-300 hover:text-white text-[11px] font-medium transition cursor-pointer"
              title="Afficher la bannière complète"
            >
              <ChevronDown className="w-3.5 h-3.5" />
              <span className="hidden sm:inline">Bannière</span>
            </button>

            <button
              type="button"
              onClick={onOpenProfile}
              className={`p-1.5 rounded-lg border transition cursor-pointer ${
                isProfileTab
                  ? 'bg-violet-500/25 border-violet-400/50 text-white'
                  : 'bg-white/[0.05] hover:bg-white/[0.12] border-white/10 text-slate-300 hover:text-white'
              }`}
              title="Mon Profil"
            >
              <UserCircle className="w-4 h-4" />
            </button>

            <button
              type="button"
              onClick={onLogout}
              className="p-1.5 rounded-lg bg-white/[0.05] hover:bg-rose-500/20 border border-white/10 hover:border-rose-400/40 text-slate-300 hover:text-rose-300 transition cursor-pointer"
              title="Se déconnecter"
            >
              <LogOut className="w-4 h-4" />
            </button>
          </div>
        </div>
      ) : (
        /* FULL GAMING BANNER HEADER */
        <div className="relative z-10 max-w-[1600px] mx-auto px-4 sm:px-8 py-3 flex flex-wrap xl:flex-nowrap items-center justify-between gap-3.5">
          {/* LEFT: Identity, Avatar with Level Ring Pill, Role & Favorite Console */}
          <div className="flex items-center gap-3.5 min-w-0">
            <button
              type="button"
              onClick={onOpenProfile}
              className="relative group shrink-0 cursor-pointer focus:outline-none"
              title="Ouvrir mon profil"
            >
              <div
                className="rounded-xl p-[2px] transition-transform duration-200 group-hover:scale-[1.04]"
                style={{
                  background: `linear-gradient(135deg, ${accent}, #38bdf8)`,
                  boxShadow: `0 0 20px ${accent}45`,
                }}
              >
                <ProfileAvatar
                  avatarUrl={avatarUrl}
                  displayName={displayName}
                  username={user.username}
                  accentColor={accent}
                  size="md"
                  className="border-0 shadow-none"
                />
              </div>
              <span
                className="absolute -bottom-1.5 -right-2 px-1.5 py-0.5 rounded-full text-[9px] font-extrabold font-mono text-white tracking-tight border border-white/25 shadow-lg"
                style={{
                  background: `linear-gradient(135deg, ${accent}, #0f172a)`,
                  boxShadow: `0 2px 10px ${accent}70`,
                }}
              >
                Niv.{rankLevel}
              </span>
            </button>

            <div className="min-w-0 space-y-1">
              <div className="flex items-center flex-wrap gap-2">
                <button
                  type="button"
                  onClick={onOpenProfile}
                  className="font-display font-bold text-base sm:text-lg text-white leading-tight truncate max-w-[180px] sm:max-w-[240px] hover:text-violet-200 transition cursor-pointer text-left"
                >
                  {displayName}
                </button>
                <span
                  className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] font-semibold border ${
                    isAdmin
                      ? 'bg-violet-500/20 border-violet-400/40 text-violet-200'
                      : 'bg-white/10 border-white/15 text-slate-200'
                  }`}
                >
                  {isAdmin && <Shield className="w-2.5 h-2.5 text-violet-300" />}
                  {isAdmin ? 'Admin' : 'Membre'}
                </span>
              </div>

              <div className="flex items-center flex-wrap gap-2 text-[11px]">
                <span className="inline-flex items-center gap-1 font-semibold text-slate-200">
                  <Crown className="w-3.5 h-3.5 shrink-0" style={{ color: accent }} />
                  <span className="truncate max-w-[170px]">{rankTitle}</span>
                </span>

                {favoriteConsole && (
                  <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md bg-slate-950/65 border border-white/12 text-slate-200 text-[10px] font-medium">
                    <span
                      className="w-1.5 h-1.5 rounded-full shrink-0"
                      style={{ backgroundColor: favoriteConsole.color }}
                    />
                    <Gamepad2 className="w-3 h-3 text-slate-400 shrink-0" />
                    <span className="truncate max-w-[110px]">{favoriteConsole.label}</span>
                  </span>
                )}
              </div>
            </div>
          </div>

          {/* CENTER: Live XP Progress Bar & Unlocked Badges Showcase */}
          <div className="hidden md:flex flex-col gap-1.5 flex-1 min-w-[220px] max-w-md px-3.5 py-2 rounded-2xl bg-slate-950/55 border border-white/10 backdrop-blur-md">
            <div className="flex items-center justify-between gap-2 text-[11px]">
              <span className="inline-flex items-center gap-1 font-semibold text-slate-200">
                <Zap className="w-3 h-3 text-cyan-400 shrink-0" />
                <span className="font-mono">{formatNumber(xp)} XP</span>
              </span>
              <span className="text-[10px] font-mono text-slate-400">
                Niv. {rankLevel} → {rankLevel + 1} •{' '}
                <span className="text-slate-200 font-semibold">{xpPct}%</span>
              </span>
            </div>

            {/* XP Progress Track */}
            <div
              className="h-2 rounded-full bg-slate-950/90 border border-white/10 overflow-hidden"
              title={`${formatNumber(xp)} / ${formatNumber(nextRankXp)} XP`}
            >
              <div
                className="h-full rounded-full transition-all duration-500"
                style={{
                  width: `${Math.max(4, xpPct)}%`,
                  background: `linear-gradient(90deg, ${accent} 0%, #38bdf8 100%)`,
                  boxShadow: `0 0 12px ${accent}80`,
                }}
              />
            </div>

            {/* Mini Badges Showcase */}
            <div className="flex items-center justify-between gap-2 pt-0.5">
              <div className="flex items-center gap-1 min-w-0">
                {visibleBadges.length > 0 ? (
                  <>
                    {visibleBadges.map((badge) => (
                      <button
                        key={badge.id}
                        type="button"
                        onClick={onOpenProfile}
                        title={`${badge.title} — ${badge.description}`}
                        className={`w-6 h-6 rounded-lg border flex items-center justify-center transition cursor-pointer shrink-0 ${badgeTierClasses(
                          badge.tier
                        )}`}
                      >
                        {renderMiniBadgeIcon(badge.icon, 'w-3.5 h-3.5')}
                      </button>
                    ))}
                    {extraBadgesCount > 0 && (
                      <button
                        type="button"
                        onClick={onOpenProfile}
                        title={`${unlockedBadges.length} badges débloqués`}
                        className="px-1.5 h-6 rounded-lg bg-white/10 hover:bg-white/15 border border-white/15 text-[10px] font-mono font-bold text-slate-200 transition cursor-pointer"
                      >
                        +{extraBadgesCount}
                      </button>
                    )}
                  </>
                ) : (
                  <span className="text-[10px] text-slate-400">
                    {totalBadgesCount > 0
                      ? `0/${totalBadgesCount} badges débloqués`
                      : 'Chargement des succès…'}
                  </span>
                )}
              </div>

              {totalBadgesCount > 0 && visibleBadges.length > 0 && (
                <span className="text-[10px] font-mono text-slate-400 shrink-0">
                  {unlockedBadges.length}/{totalBadgesCount} badges
                </span>
              )}
            </div>
          </div>

          {/* RIGHT: RetroAchievements Live Trophy Pill + Quick Controls */}
          <div className="flex items-center gap-2 shrink-0 ml-auto xl:ml-0">
            {/* RetroAchievements Pill */}
            {raLinked && ra ? (
              <button
                type="button"
                onClick={onOpenProfile}
                className="group flex items-center gap-2.5 px-3 py-1.5 rounded-2xl bg-gradient-to-r from-amber-500/18 via-yellow-500/12 to-amber-600/18 hover:from-amber-500/26 hover:to-amber-600/26 border border-amber-400/45 shadow-[0_0_24px_rgba(251,191,36,0.18)] transition cursor-pointer text-left"
                title={`RetroAchievements • ${ra.ra_username || user.username}`}
              >
                <div className="w-8 h-8 rounded-xl bg-amber-400/20 border border-amber-300/40 flex items-center justify-center shrink-0 group-hover:scale-105 transition-transform">
                  <Trophy className="w-4 h-4 text-amber-300" />
                </div>
                <div className="leading-tight">
                  <div className="flex items-center gap-1.5">
                    <span className="text-xs sm:text-sm font-extrabold font-mono text-amber-100">
                      {formatNumber(raPoints)} pts
                    </span>
                    {raIsSoftcoreOnly && (
                      <span className="text-[9px] uppercase font-bold px-1 py-0.5 rounded bg-amber-400/20 text-amber-300">
                        SC
                      </span>
                    )}
                  </div>
                  <div className="text-[10px] text-amber-200/85 font-medium flex items-center gap-1.5">
                    <span>{formatNumber(ra.awarded_achievements)} succès</span>
                    {ra.rank ? (
                      <span className="font-mono text-amber-300">
                        • #{formatNumber(ra.rank)}
                      </span>
                    ) : ra.mastered_games > 0 ? (
                      <span className="font-mono text-amber-300">
                        • {ra.mastered_games} maîtrisé{ra.mastered_games > 1 ? 's' : ''}
                      </span>
                    ) : null}
                  </div>
                </div>
              </button>
            ) : (
              <button
                type="button"
                onClick={onOpenProfile}
                className="group flex items-center gap-2 px-3 py-2 rounded-2xl bg-slate-950/65 hover:bg-amber-500/15 border border-amber-400/30 hover:border-amber-400/50 text-amber-200 transition cursor-pointer text-left"
                title="Associer votre compte RetroAchievements dans votre profil"
              >
                <div className="w-7 h-7 rounded-xl bg-amber-500/15 border border-amber-400/30 flex items-center justify-center shrink-0">
                  <Trophy className="w-3.5 h-3.5 text-amber-400" />
                </div>
                <div className="leading-tight">
                  <div className="text-[11px] font-bold text-amber-200 flex items-center gap-1">
                    <Link2 className="w-3 h-3 text-amber-400" />
                    <span>Lier RetroAchievements</span>
                  </div>
                  {ra && ra.library_ra_games > 0 && (
                    <div className="text-[10px] text-slate-400">
                      {formatNumber(ra.library_ra_games)} jeux RA prêts
                    </div>
                  )}
                </div>
              </button>
            )}

            {/* Quick Controls Cluster */}
            <div className="flex items-center gap-1.5 pl-1 border-l border-white/10">
              <button
                type="button"
                onClick={() => setCompact(true)}
                className="inline-flex items-center gap-1 px-2.5 py-2 rounded-xl bg-slate-950/60 hover:bg-white/12 border border-white/12 text-slate-300 hover:text-white text-[11px] font-medium transition cursor-pointer"
                title="Réduire en barre compacte"
              >
                <ChevronUp className="w-3.5 h-3.5" />
                <span className="hidden sm:inline">Compact</span>
              </button>

              <button
                type="button"
                onClick={onOpenProfile}
                className={`inline-flex items-center gap-1.5 px-2.5 py-2 rounded-xl border text-[11px] font-semibold transition cursor-pointer ${
                  isProfileTab
                    ? 'bg-violet-600/30 border-violet-400/55 text-white shadow-[0_0_16px_rgba(139,92,246,0.28)]'
                    : 'bg-slate-950/60 hover:bg-white/12 border-white/12 text-slate-200 hover:text-white'
                }`}
                title="Ouvrir mon profil"
              >
                <UserCircle className="w-3.5 h-3.5" />
                <span className="hidden 2xl:inline">Profil</span>
              </button>

              <button
                type="button"
                onClick={onLogout}
                className="p-2 rounded-xl bg-slate-950/60 hover:bg-rose-500/20 border border-white/12 hover:border-rose-400/45 text-slate-300 hover:text-rose-300 transition cursor-pointer"
                title="Se déconnecter"
                aria-label="Se déconnecter"
              >
                <LogOut className="w-4 h-4" />
              </button>
            </div>
          </div>
        </div>
      )}
    </header>
  );
};
