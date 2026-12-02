import React, { useEffect, useId, useState } from 'react';

export interface AvatarPresetMeta {
  id: string;
  label: string;
  bg: string;
  accent: string;
}

export interface BannerPresetMeta {
  id: string;
  label: string;
  gradientCss: string;
  canvasStops: [string, string, string];
  gridColor: string;
  glowColor: string;
}

export interface AccentColorMeta {
  hex: string;
  name: string;
}

export const ACCENT_COLORS: AccentColorMeta[] = [
  { hex: '#7c3aed', name: 'Violet Vault' },
  { hex: '#06b6d4', name: 'Cyan Néon' },
  { hex: '#10b981', name: 'Émeraude' },
  { hex: '#f59e0b', name: 'Or 16-Bit' },
  { hex: '#f43f5e', name: 'Famicom Red' },
  { hex: '#ec4899', name: 'Synth Pink' },
  { hex: '#3b82f6', name: 'PlayStation Blue' },
  { hex: '#84cc16', name: 'Game Boy Matrix' },
];

export const AVATAR_PRESETS: AvatarPresetMeta[] = [
  { id: 'preset:gameboy', label: 'Game Boy', bg: 'from-lime-950 to-slate-900', accent: '#84cc16' },
  { id: 'preset:snes', label: 'Super NES', bg: 'from-violet-950 to-indigo-950', accent: '#a78bfa' },
  { id: 'preset:psx', label: 'PlayStation', bg: 'from-blue-950 to-slate-900', accent: '#38bdf8' },
  { id: 'preset:switch', label: 'Switch', bg: 'from-cyan-950 via-slate-900 to-rose-950', accent: '#ef4444' },
  { id: 'preset:arcade', label: 'Arcade', bg: 'from-amber-950 to-rose-950', accent: '#f59e0b' },
  { id: 'preset:dreamcast', label: 'Dreamcast', bg: 'from-orange-950 to-slate-900', accent: '#f97316' },
  { id: 'preset:n64', label: 'N64', bg: 'from-emerald-950 to-blue-950', accent: '#22c55e' },
  { id: 'preset:trophy', label: 'Trophée RA', bg: 'from-amber-950 to-yellow-950', accent: '#fbbf24' },
  { id: 'preset:pixel_heart', label: 'Cœur 8-Bit', bg: 'from-rose-950 to-pink-950', accent: '#fb7185' },
  { id: 'preset:pixel_star', label: 'Étoile', bg: 'from-yellow-950 to-amber-950', accent: '#facc15' },
  { id: 'preset:cartridge', label: 'Cartouche', bg: 'from-indigo-950 to-slate-900', accent: '#818cf8' },
  { id: 'preset:crown', label: 'Couronne', bg: 'from-purple-950 to-amber-950', accent: '#f59e0b' },
];

export const BANNER_PRESETS: BannerPresetMeta[] = [
  {
    id: 'preset:synthwave',
    label: 'Synthwave 84',
    gradientCss: 'linear-gradient(135deg, #1b0b3b 0%, #5b187a 48%, #e11d74 100%)',
    canvasStops: ['#1b0b3b', '#5b187a', '#e11d74'],
    gridColor: 'rgba(244, 114, 182, 0.22)',
    glowColor: '#f472b6',
  },
  {
    id: 'preset:cyber_arcade',
    label: 'Cyber Arcade',
    gradientCss: 'linear-gradient(135deg, #061326 0%, #0e3a5c 52%, #06b6d4 100%)',
    canvasStops: ['#061326', '#0e3a5c', '#06b6d4'],
    gridColor: 'rgba(34, 211, 238, 0.2)',
    glowColor: '#22d3ee',
  },
  {
    id: 'preset:gameboy_matrix',
    label: 'Game Boy Matrix',
    gradientCss: 'linear-gradient(135deg, #0b1c12 0%, #1c4428 55%, #4d7c0f 100%)',
    canvasStops: ['#0b1c12', '#1c4428', '#4d7c0f'],
    gridColor: 'rgba(163, 230, 53, 0.18)',
    glowColor: '#a3e635',
  },
  {
    id: 'preset:famicom_gold',
    label: 'Famicom Gold',
    gradientCss: 'linear-gradient(135deg, #2b090e 0%, #7f1d1d 52%, #d97706 100%)',
    canvasStops: ['#2b090e', '#7f1d1d', '#d97706'],
    gridColor: 'rgba(251, 191, 36, 0.2)',
    glowColor: '#fbbf24',
  },
  {
    id: 'preset:playstation_midnight',
    label: 'PlayStation Midnight',
    gradientCss: 'linear-gradient(135deg, #070d24 0%, #172554 50%, #2563eb 100%)',
    canvasStops: ['#070d24', '#172554', '#2563eb'],
    gridColor: 'rgba(96, 165, 250, 0.2)',
    glowColor: '#60a5fa',
  },
  {
    id: 'preset:switch_neon',
    label: 'Switch Néon',
    gradientCss: 'linear-gradient(125deg, #0891b2 0%, #111827 50%, #e11d48 100%)',
    canvasStops: ['#0891b2', '#111827', '#e11d48'],
    gridColor: 'rgba(255, 255, 255, 0.12)',
    glowColor: '#38bdf8',
  },
  {
    id: 'preset:emerald_vault',
    label: 'Emerald Vault',
    gradientCss: 'linear-gradient(135deg, #04211a 0%, #065f46 52%, #10b981 100%)',
    canvasStops: ['#04211a', '#065f46', '#10b981'],
    gridColor: 'rgba(52, 211, 153, 0.2)',
    glowColor: '#34d399',
  },
  {
    id: 'preset:nebula_violet',
    label: 'Nebula Violet',
    gradientCss: 'linear-gradient(135deg, #130b2e 0%, #3b1d78 52%, #7c3aed 100%)',
    canvasStops: ['#130b2e', '#3b1d78', '#7c3aed'],
    gridColor: 'rgba(167, 139, 250, 0.22)',
    glowColor: '#a78bfa',
  },
];

export function findBannerPreset(bannerUrl?: string | null): BannerPresetMeta {
  return (
    BANNER_PRESETS.find((b) => b.id === bannerUrl) ??
    BANNER_PRESETS[BANNER_PRESETS.length - 1]
  );
}

export function renderPresetAvatarSvg(presetId: string): React.ReactNode {
  switch (presetId) {
    case 'preset:gameboy':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1.5">
          <path
            d="M18 8h28a4 4 0 014 4v36a8 8 0 01-8 8H18a4 4 0 01-4-4V12a4 4 0 014-4z"
            fill="#334155"
            stroke="#84cc16"
            strokeWidth="2.5"
          />
          <rect x="20" y="14" width="24" height="17" rx="2" fill="#0f172a" />
          <rect x="23" y="17" width="18" height="11" rx="1" fill="#84cc16" fillOpacity="0.85" />
          <path d="M23 38h3v3h3v3h-3v3h-3v-3h-3v-3h3v-3z" fill="#e2e8f0" />
          <circle cx="38" cy="44" r="3" fill="#ec4899" />
          <circle cx="44" cy="40" r="3" fill="#ec4899" />
        </svg>
      );

    case 'preset:snes':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1">
          <path
            d="M18 20h28c8 0 14 5.5 14 12s-6 12-14 12c-5 0-8-3-11-3h-6c-3 0-6 3-11 3-8 0-14-5.5-14-12s6-12 14-12z"
            fill="#272c40"
            stroke="#a78bfa"
            strokeWidth="2.4"
          />
          <path d="M16 27h3.5v3.5H23V34h-3.5v3.5H16V34h-3.5v-3.5H16V27z" fill="#e2e8f0" />
          <circle cx="47" cy="26" r="2.7" fill="#3b82f6" />
          <circle cx="41.5" cy="31.5" r="2.7" fill="#22c55e" />
          <circle cx="52.5" cy="31.5" r="2.7" fill="#ef4444" />
          <circle cx="47" cy="37" r="2.7" fill="#eab308" />
        </svg>
      );

    case 'preset:psx':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1.5">
          <polygon points="20,14 11,29 29,29" stroke="#10b981" strokeWidth="3.2" strokeLinejoin="round" />
          <circle cx="44" cy="21" r="8" stroke="#f43f5e" strokeWidth="3.2" />
          <path d="M13 39l14 14M27 39L13 53" stroke="#38bdf8" strokeWidth="3.2" strokeLinecap="round" />
          <rect x="37" y="39" width="14" height="14" rx="2" stroke="#ec4899" strokeWidth="3.2" />
        </svg>
      );

    case 'preset:switch':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1.5">
          <path d="M15 14h9v36h-9c-4.5 0-8-3.5-8-8V22c0-4.5 3.5-8 8-8z" fill="#06b6d4" />
          <circle cx="15.5" cy="25" r="3" fill="#0f172a" />
          <rect x="24" y="14" width="16" height="36" fill="#0f172a" stroke="#475569" strokeWidth="2" />
          <path d="M40 14h9c4.5 0 8 3.5 8 8v20c0 4.5-3.5 8-8 8h-9V14z" fill="#ef4444" />
          <circle cx="48.5" cy="38" r="3" fill="#0f172a" />
        </svg>
      );

    case 'preset:arcade':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1.5">
          <rect x="10" y="32" width="44" height="22" rx="5" fill="#1e2436" stroke="#f59e0b" strokeWidth="2.4" />
          <rect x="21" y="21" width="4" height="16" rx="2" fill="#cbd5e1" />
          <circle cx="23" cy="17" r="7" fill="#ef4444" stroke="#fca5a5" strokeWidth="1.5" />
          <circle cx="38" cy="40" r="3.4" fill="#eab308" />
          <circle cx="47" cy="38" r="3.4" fill="#22c55e" />
          <circle cx="38" cy="48" r="3.4" fill="#3b82f6" />
          <circle cx="47" cy="46" r="3.4" fill="#ec4899" />
        </svg>
      );

    case 'preset:dreamcast':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1.5">
          <path
            d="M32 34c-2.5 0-5-2.2-5-4.8 0-3.8 3.6-6.8 8-6.8 6 0 10.5 5 10.5 11.2 0 8-7.4 14.4-16 14.4-10.5 0-18.5-8.4-18.5-18.8C11 17 21 9 33.5 9 47.5 9 57 19.5 57 32.5"
            stroke="#f97316"
            strokeWidth="4.6"
            strokeLinecap="round"
          />
          <circle cx="32" cy="31" r="2.5" fill="#fdba74" />
        </svg>
      );

    case 'preset:n64':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1.5">
          <path
            d="M15 48V18l11 16V18l12 18V16l11 32"
            stroke="#22c55e"
            strokeWidth="4.5"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <path d="M15 18l11 16" stroke="#3b82f6" strokeWidth="4.5" strokeLinecap="round" />
          <path d="M38 36V16" stroke="#ef4444" strokeWidth="4.5" strokeLinecap="round" />
          <path d="M26 34V18" stroke="#eab308" strokeWidth="4.5" strokeLinecap="round" />
        </svg>
      );

    case 'preset:trophy':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1.5">
          <path d="M20 12h24v15c0 8-5.4 14-12 14s-12-6-12-14V12z" fill="#f59e0b" stroke="#fde68a" strokeWidth="2.4" />
          <path d="M20 17h-7c0 8 3 12 7 12M44 17h7c0 8-3 12-7 12" stroke="#fbbf24" strokeWidth="2.6" strokeLinecap="round" />
          <path d="M32 41v9M22 54h20l-2-4H24l-2 4z" stroke="#fde68a" strokeWidth="2.6" strokeLinejoin="round" fill="#d97706" />
          <path d="M32 19l2 4 4.5.7-3.2 3.1.8 4.4L32 29l-4.1 2.2.8-4.4-3.2-3.1L30 23l2-4z" fill="#fef3c7" />
        </svg>
      );

    case 'preset:pixel_heart':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-2">
          <path
            d="M16 14h10v6h12v-6h10v6h6v14h-6v6h-6v6h-6v6h-8v-6h-6v-6h-6v-6h-6V20h6v-6z"
            fill="#f43f5e"
            stroke="#fda4af"
            strokeWidth="2"
          />
          <rect x="18" y="20" width="6" height="6" fill="#ffe4e6" />
        </svg>
      );

    case 'preset:pixel_star':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1.5">
          <path
            d="M32 8l6.8 14.5L55 24.8 43 36l3 16-14-7.6L18 52l3-16L9 24.8l16.2-2.3L32 8z"
            fill="#facc15"
            stroke="#fef08a"
            strokeWidth="2.4"
            strokeLinejoin="round"
          />
          <rect x="26" y="26" width="3.5" height="7" rx="1.5" fill="#1e293b" />
          <rect x="34.5" y="26" width="3.5" height="7" rx="1.5" fill="#1e293b" />
        </svg>
      );

    case 'preset:cartridge':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1.5">
          <path
            d="M14 10h30l6 6v36a3 3 0 01-3 3H14a3 3 0 01-3-3V13a3 3 0 013-3z"
            fill="#312e81"
            stroke="#818cf8"
            strokeWidth="2.4"
          />
          <rect x="17" y="16" width="26" height="4" rx="1.5" fill="#6366f1" />
          <rect x="18" y="26" width="28" height="20" rx="2.5" fill="#0f172a" stroke="#a5b4fc" strokeWidth="1.6" />
          <path d="M23 34h18M23 40h11" stroke="#38bdf8" strokeWidth="2.6" strokeLinecap="round" />
        </svg>
      );

    case 'preset:crown':
      return (
        <svg viewBox="0 0 64 64" fill="none" className="w-full h-full p-1.5">
          <path
            d="M10 46L14 20l12 11 6-15 6 15 12-11 4 26H10z"
            fill="#f59e0b"
            stroke="#fde68a"
            strokeWidth="2.5"
            strokeLinejoin="round"
          />
          <rect x="10" y="46" width="44" height="6" rx="2" fill="#d97706" stroke="#fde68a" strokeWidth="2" />
          <circle cx="32" cy="14" r="3" fill="#fef08a" />
          <circle cx="13" cy="18" r="2.6" fill="#a855f7" />
          <circle cx="51" cy="18" r="2.6" fill="#38bdf8" />
        </svg>
      );

    default:
      return null;
  }
}

interface ProfileAvatarProps {
  avatarUrl?: string | null;
  displayName?: string | null;
  username: string;
  accentColor?: string | null;
  size?: 'xs' | 'sm' | 'md' | 'lg' | 'xl';
  className?: string;
}

const SIZE_CLASSES: Record<NonNullable<ProfileAvatarProps['size']>, string> = {
  xs: 'w-7 h-7 rounded-lg text-[11px]',
  sm: 'w-8 h-8 rounded-lg text-xs',
  md: 'w-11 h-11 rounded-xl text-base',
  lg: 'w-16 h-16 rounded-2xl text-2xl',
  xl: 'w-24 h-24 sm:w-28 sm:h-28 rounded-2xl text-3xl',
};

export const ProfileAvatar: React.FC<ProfileAvatarProps> = ({
  avatarUrl,
  displayName,
  username,
  accentColor,
  size = 'md',
  className = '',
}) => {
  const [imgError, setImgError] = useState(false);

  useEffect(() => {
    setImgError(false);
  }, [avatarUrl]);

  const accent = accentColor || '#7c3aed';
  const label = (displayName || username || '?').trim();
  const initials = label
    .split(/\s+/)
    .slice(0, 2)
    .map((p) => p[0] || '')
    .join('')
    .toUpperCase() || label[0]?.toUpperCase() || '?';

  const sizeCls = SIZE_CLASSES[size];

  if (avatarUrl && avatarUrl.startsWith('preset:')) {
    const presetMeta = AVATAR_PRESETS.find((p) => p.id === avatarUrl);
    return (
      <div
        className={`${sizeCls} bg-gradient-to-br ${
          presetMeta?.bg || 'from-violet-950 to-slate-900'
        } flex items-center justify-center overflow-hidden shrink-0 shadow-lg ${className}`}
        style={{
          border: `1.5px solid ${accent}80`,
          boxShadow: `0 6px 20px ${accent}25`,
        }}
      >
        {renderPresetAvatarSvg(avatarUrl)}
      </div>
    );
  }

  if (avatarUrl && !imgError) {
    return (
      <div
        className={`${sizeCls} overflow-hidden shrink-0 bg-slate-900 shadow-lg ${className}`}
        style={{
          border: `1.5px solid ${accent}80`,
          boxShadow: `0 6px 20px ${accent}25`,
        }}
      >
        <img
          src={avatarUrl}
          alt={label}
          onError={() => setImgError(true)}
          className="w-full h-full object-cover"
        />
      </div>
    );
  }

  return (
    <div
      className={`${sizeCls} flex items-center justify-center font-bold text-white uppercase shrink-0 shadow-lg ${className}`}
      style={{
        background: `linear-gradient(135deg, ${accent}cc 0%, #0f172a 100%)`,
        border: `1.5px solid ${accent}99`,
        boxShadow: `0 6px 20px ${accent}25`,
      }}
    >
      {initials}
    </div>
  );
};

interface ProfileBannerBackgroundProps {
  bannerUrl?: string | null;
  accentColor?: string | null;
  className?: string;
}

export const ProfileBannerBackground: React.FC<ProfileBannerBackgroundProps> = ({
  bannerUrl,
  accentColor,
  className = '',
}) => {
  const [imgError, setImgError] = useState(false);
  const svgUid = useId().replace(/:/g, '');

  useEffect(() => {
    setImgError(false);
  }, [bannerUrl]);

  const isUploaded = Boolean(bannerUrl && !bannerUrl.startsWith('preset:') && !imgError);
  const preset = findBannerPreset(bannerUrl);
  const accent = accentColor || preset.glowColor;
  const posClass = /\b(absolute|fixed)\b/.test(className) ? '' : 'relative';
  const gridId = `grid-${svgUid}`;
  const glowId = `glow-${svgUid}`;

  if (isUploaded && bannerUrl) {
    return (
      <div className={`${posClass} overflow-hidden ${className}`.trim()}>
        <img
          src={bannerUrl}
          alt="Bannière de profil"
          onError={() => setImgError(true)}
          className="absolute inset-0 w-full h-full object-cover"
        />
        <div className="absolute inset-0 bg-gradient-to-t from-[#090d18] via-[#090d18]/45 to-[#090d18]/20" />
      </div>
    );
  }

  return (
    <div
      className={`${posClass} overflow-hidden ${className}`.trim()}
      style={{ background: preset.gradientCss }}
    >
      {/* Retro perspective grid & scanlines SVG */}
      <svg
        className="absolute inset-0 w-full h-full opacity-80 pointer-events-none"
        preserveAspectRatio="none"
        viewBox="0 0 800 300"
      >
        <defs>
          <pattern
            id={gridId}
            width="36"
            height="36"
            patternUnits="userSpaceOnUse"
          >
            <path
              d="M 36 0 L 0 0 0 36"
              fill="none"
              stroke={preset.gridColor}
              strokeWidth="1"
            />
          </pattern>
          <radialGradient id={glowId} cx="78%" cy="22%" r="55%">
            <stop offset="0%" stopColor={accent} stopOpacity="0.45" />
            <stop offset="100%" stopColor={accent} stopOpacity="0" />
          </radialGradient>
        </defs>
        <rect width="800" height="300" fill={`url(#${gridId})`} />
        <rect width="800" height="300" fill={`url(#${glowId})`} />
        {/* Horizon accent line */}
        <line
          x1="0"
          y1="210"
          x2="800"
          y2="210"
          stroke={preset.glowColor}
          strokeOpacity="0.28"
          strokeWidth="1.5"
        />
      </svg>
      <div className="absolute inset-0 bg-gradient-to-t from-[#090d18] via-[#090d18]/30 to-transparent" />
    </div>
  );
};
