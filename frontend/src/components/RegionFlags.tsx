import React from 'react';

const REGION_LABELS: Record<string, string> = {
  EU: 'Europe',
  FR: 'France',
  US: 'USA',
  JP: 'Japon',
  JA: 'Japonais',
  EN: 'Anglais',
  DE: 'Allemagne',
  ES: 'Espagne',
  IT: 'Italie',
  GB: 'Royaume-Uni',
  NL: 'Pays-Bas',
  PT: 'Portugais',
  RU: 'Russe',
  KR: 'Corée',
  KO: 'Coréen',
  CN: 'Chine',
  ZH: 'Chinois',
  AU: 'Australie',
  BR: 'Brésil',
  CA: 'Canada',
  WORLD: 'Monde (Region-Free)',
};

export const FlagIcon: React.FC<{ code: string; className?: string }> = ({
  code,
  className = 'w-4 h-3 rounded-[2px] shrink-0 shadow-sm',
}) => {
  const c = code.trim().toUpperCase();

  switch (c) {
    case 'FR':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="8" height="16" fill="#0055A4" />
          <rect x="8" width="8" height="16" fill="#FFFFFF" />
          <rect x="16" width="8" height="16" fill="#EF4135" />
        </svg>
      );
    case 'EU':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="16" fill="#003399" />
          {[0, 45, 90, 135, 180, 225, 270, 315].map((deg) => {
            const rad = (deg * Math.PI) / 180;
            const cx = 12 + Math.cos(rad) * 4.5;
            const cy = 8 + Math.sin(rad) * 4.5;
            return <circle key={deg} cx={cx} cy={cy} r="0.85" fill="#FFCC00" />;
          })}
        </svg>
      );
    case 'US':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="16" fill="#B22234" />
          <rect y="2.3" width="24" height="2" fill="#FFFFFF" />
          <rect y="6.3" width="24" height="2" fill="#FFFFFF" />
          <rect y="10.3" width="24" height="2" fill="#FFFFFF" />
          <rect y="14" width="24" height="2" fill="#FFFFFF" />
          <rect width="11" height="8.5" fill="#3C3B6E" />
        </svg>
      );
    case 'GB':
    case 'EN':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="16" fill="#012169" />
          <path d="M0 0l24 16M24 0L0 16" stroke="#FFF" strokeWidth="2.8" />
          <path d="M0 0l24 16M24 0L0 16" stroke="#C8102E" strokeWidth="1.2" />
          <path d="M12 0v16M0 8h24" stroke="#FFF" strokeWidth="4.2" />
          <path d="M12 0v16M0 8h24" stroke="#C8102E" strokeWidth="2.2" />
        </svg>
      );
    case 'JP':
    case 'JA':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="16" fill="#FFFFFF" />
          <circle cx="12" cy="8" r="4.5" fill="#BC002D" />
        </svg>
      );
    case 'DE':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="5.33" fill="#000000" />
          <rect y="5.33" width="24" height="5.34" fill="#DD0000" />
          <rect y="10.67" width="24" height="5.33" fill="#FFCE00" />
        </svg>
      );
    case 'ES':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="4" fill="#AA151B" />
          <rect y="4" width="24" height="8" fill="#F1BF00" />
          <rect y="12" width="24" height="4" fill="#AA151B" />
        </svg>
      );
    case 'IT':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="8" height="16" fill="#009246" />
          <rect x="8" width="8" height="16" fill="#FFFFFF" />
          <rect x="16" width="8" height="16" fill="#CE2B37" />
        </svg>
      );
    case 'NL':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="5.33" fill="#AE1C28" />
          <rect y="5.33" width="24" height="5.34" fill="#FFFFFF" />
          <rect y="10.67" width="24" height="5.33" fill="#21468B" />
        </svg>
      );
    case 'PT':
    case 'BR':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="9" height="16" fill="#006600" />
          <rect x="9" width="15" height="16" fill="#FF0000" />
          <circle cx="9" cy="8" r="2.8" fill="#FFCC00" />
        </svg>
      );
    case 'RU':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="5.33" fill="#FFFFFF" />
          <rect y="5.33" width="24" height="5.34" fill="#0039A6" />
          <rect y="10.67" width="24" height="5.33" fill="#D52B1E" />
        </svg>
      );
    case 'KR':
    case 'KO':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="16" fill="#FFFFFF" />
          <circle cx="12" cy="8" r="4" fill="#CD2E3A" />
          <path d="M8 8a4 4 0 008 0z" fill="#0047A0" />
        </svg>
      );
    case 'CN':
    case 'ZH':
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="16" fill="#DE2910" />
          <circle cx="5.5" cy="5" r="2.2" fill="#FFDE00" />
        </svg>
      );
    default:
      // WORLD / Region-Free globe icon
      return (
        <svg viewBox="0 0 24 16" className={className}>
          <rect width="24" height="16" fill="#0f172a" />
          <circle cx="12" cy="8" r="5.5" stroke="#38bdf8" strokeWidth="1.2" fill="#0284c7" fillOpacity="0.35" />
          <ellipse cx="12" cy="8" rx="2.6" ry="5.5" stroke="#7dd3fc" strokeWidth="0.9" fill="none" />
          <path d="M6.5 8h11" stroke="#7dd3fc" strokeWidth="0.9" />
        </svg>
      );
  }
};

export const RegionBadges: React.FC<{
  region: string | null;
  languages?: string | null;
  compact?: boolean;
}> = ({ region, languages, compact = false }) => {
  if (!region) return null;
  const codes = region
    .split(',')
    .map((s) => s.trim().toUpperCase())
    .filter(Boolean);
  if (codes.length === 0) return null;

  const titleText =
    codes.map((c) => REGION_LABELS[c] || c).join(' / ') +
    (languages ? ` • Langues : ${languages}` : '');

  return (
    <span
      title={titleText}
      className={`inline-flex items-center gap-1 rounded-md bg-slate-950/80 border border-white/15 backdrop-blur-md ${
        compact ? 'px-1.5 py-0.5' : 'px-2 py-0.5'
      }`}
    >
      {codes.slice(0, 2).map((code) => (
        <FlagIcon key={code} code={code} className={compact ? 'w-3.5 h-2.5 rounded-[1.5px]' : 'w-4 h-3 rounded-[2px]'} />
      ))}
      {!compact && (
        <span className="text-[11px] font-semibold text-slate-200 ml-0.5">
          {codes.map((c) => REGION_LABELS[c] || c).join(' / ')}
        </span>
      )}
    </span>
  );
};

export const LanguageChips: React.FC<{ languages: string | null }> = ({ languages }) => {
  if (!languages) return <span className="text-slate-500 text-xs">—</span>;
  const list = languages
    .split(',')
    .map((s) => s.trim().toUpperCase())
    .filter(Boolean);
  if (list.length === 0) return <span className="text-slate-500 text-xs">—</span>;

  return (
    <div className="flex flex-wrap gap-1.5 justify-end">
      {list.map((lang) => (
        <span
          key={lang}
          title={REGION_LABELS[lang] || lang}
          className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-white/8 border border-white/10 text-[10px] font-mono font-semibold text-slate-200"
        >
          <FlagIcon code={lang} className="w-3 h-2 rounded-[1px]" />
          {lang}
        </span>
      ))}
    </div>
  );
};
