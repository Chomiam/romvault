import React from 'react';

interface Props {
  systemId: string;
  accentColor: string;
  className?: string;
}

/**
 * Stylized vector hardware silhouettes & iconic brand symbols for each ES-DE console.
 */
export const ConsoleArtwork: React.FC<Props> = ({
  systemId,
  accentColor,
  className = 'w-28 h-20',
}) => {
  switch (systemId) {
    // NES / FDS — iconic rectangular controller with D-pad + 2 red round buttons
    case 'nes':
    case 'fds':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <rect x="8" y="14" width="124" height="52" rx="7" fill="#1e2436" stroke="#94a3b8" strokeWidth="2.2" />
          <rect x="14" y="20" width="112" height="40" rx="4" fill="#0f1320" />
          {/* D-pad */}
          <path d="M32 30h8v8h8v8h-8v8h-8v-8h-8v-8h8v-8z" fill="#e2e8f0" />
          {/* Start/Select */}
          <rect x="56" y="42" width="11" height="5" rx="2.5" fill="#64748b" />
          <rect x="71" y="42" width="11" height="5" rx="2.5" fill="#64748b" />
          <rect x="55" y="27" width="28" height="4" rx="1.5" fill="#475569" />
          {/* B & A red buttons */}
          <rect x="90" y="34" width="14" height="14" rx="3" fill="#1e293b" />
          <circle cx="97" cy="41" r="5.2" fill="#ef4444" />
          <rect x="108" y="34" width="14" height="14" rx="3" fill="#1e293b" />
          <circle cx="115" cy="41" r="5.2" fill="#ef4444" />
        </svg>
      );

    // SNES — iconic rounded dogbone controller with 4 colorful buttons (EU/JP)
    case 'snes':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <path d="M36 18h68c16 0 28 11 28 24s-12 24-28 24c-10 0-16-6-22-6H58c-6 0-12 6-22 6-16 0-28-11-28-24s12-24 28-24z" fill="#272c40" stroke="#a78bfa" strokeWidth="2.2" />
          {/* D-pad */}
          <path d="M33 31h7v7h7v7h-7v7h-7v-7h-7v-7h7v-7z" fill="#cbd5e1" />
          {/* Select / Start */}
          <rect x="57" y="42" width="10" height="4" rx="2" transform="rotate(-28 57 42)" fill="#64748b" />
          <rect x="71" y="42" width="10" height="4" rx="2" transform="rotate(-28 71 42)" fill="#64748b" />
          {/* 4 colorful buttons */}
          <circle cx="104" cy="30" r="5" fill="#3b82f6" />
          <circle cx="93" cy="41" r="5" fill="#22c55e" />
          <circle cx="115" cy="41" r="5" fill="#ef4444" />
          <circle cx="104" cy="52" r="5" fill="#eab308" />
        </svg>
      );

    // Nintendo 64 — unmistakable 3-prong trident controller
    case 'n64':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <path d="M34 14h72c12 0 20 12 20 28 0 14-6 26-14 26-7 0-10-12-16-18l-8-4c-4 10-7 24-18 24s-14-14-18-24l-8 4c-6 6-9 18-16 18-8 0-14-12-14-26 0-16 8-28 20-28z" fill="#1e293b" stroke="#22c55e" strokeWidth="2.2" />
          {/* D-pad */}
          <path d="M32 24h5v5h5v5h-5v5h-5v-5h-5v-5h5v-5z" fill="#94a3b8" />
          {/* Analog stick center */}
          <circle cx="70" cy="48" r="8" fill="#0f172a" stroke="#cbd5e1" strokeWidth="2" />
          <circle cx="70" cy="48" r="3.5" fill="#e2e8f0" />
          {/* Start red */}
          <circle cx="70" cy="30" r="4" fill="#ef4444" />
          {/* A/B & C buttons */}
          <circle cx="95" cy="42" r="4.5" fill="#3b82f6" />
          <circle cx="88" cy="34" r="4" fill="#22c55e" />
          <circle cx="106" cy="24" r="3" fill="#eab308" />
          <circle cx="106" cy="34" r="3" fill="#eab308" />
          <circle cx="101" cy="29" r="3" fill="#eab308" />
          <circle cx="111" cy="29" r="3" fill="#eab308" />
        </svg>
      );

    // GameCube — iconic purple isometric cube
    case 'gc':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <polygon points="70,10 108,28 108,58 70,74 32,58 32,28" fill="#312e81" stroke="#818cf8" strokeWidth="2.4" />
          <polygon points="70,10 108,28 70,45 32,28" fill="#6366f1" fillOpacity="0.6" />
          <polygon points="70,45 108,28 108,58 70,74" fill="#4338ca" fillOpacity="0.7" />
          <path d="M70 22l22 10v20l-22 10-22-10V32l22-10z" stroke="#e0e7ff" strokeWidth="2.2" fill="none" />
          <circle cx="70" cy="44" r="6" fill="#c7d2fe" />
        </svg>
      );

    // Wii / Wii U
    case 'wii':
    case 'wiiu':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          {systemId === 'wiiu' ? (
            <>
              <rect x="16" y="14" width="108" height="52" rx="12" fill="#1e293b" stroke="#38bdf8" strokeWidth="2.2" />
              <rect x="42" y="22" width="56" height="36" rx="4" fill="#0284c7" fillOpacity="0.35" stroke="#7dd3fc" strokeWidth="1.5" />
              <circle cx="29" cy="30" r="5" fill="#cbd5e1" />
              <circle cx="111" cy="30" r="5" fill="#cbd5e1" />
              <path d="M27 42h4v4h4v4h-4v4h-4v-4h-4v-4h4v-4z" fill="#94a3b8" />
            </>
          ) : (
            <>
              {/* Wii Remote */}
              <rect x="54" y="8" width="32" height="64" rx="7" fill="#e2e8f0" stroke="#38bdf8" strokeWidth="2.2" />
              <path d="M68 18h4v4h4v4h-4v4h-4v-4h-4v-4h4v-4z" fill="#475569" />
              <circle cx="70" cy="39" r="5" fill="#38bdf8" />
              <circle cx="70" cy="54" r="3" fill="#64748b" />
              <circle cx="70" cy="63" r="3" fill="#64748b" />
            </>
          )}
        </svg>
      );

    // Nintendo Switch — unmistakable blue & red Joy-Con + screen
    case 'switch':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          {/* Left Blue Joy-Con */}
          <path d="M28 16h14v48H28c-8 0-14-6-14-14V30c0-8 6-14 14-14z" fill="#06b6d4" />
          <circle cx="28" cy="31" r="4.5" fill="#0f172a" />
          <circle cx="28" cy="48" r="2.2" fill="#0f172a" />
          <circle cx="28" cy="55" r="2.2" fill="#0f172a" />
          {/* Screen */}
          <rect x="42" y="16" width="56" height="48" fill="#0f172a" stroke="#475569" strokeWidth="2" />
          <rect x="47" y="21" width="46" height="38" rx="2" fill="#1e293b" />
          {/* Right Red Joy-Con */}
          <path d="M98 16h14c8 0 14 6 14 14v20c0 8-6 14-14 14H98V16z" fill="#ef4444" />
          <circle cx="112" cy="49" r="4.5" fill="#0f172a" />
          <circle cx="112" cy="27" r="2.2" fill="#0f172a" />
          <circle cx="112" cy="34" r="2.2" fill="#0f172a" />
        </svg>
      );

    // Game Boy / Game Boy Color — iconic vertical handheld with green/color screen
    case 'gb':
    case 'gbc':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <path d="M46 8h48a4 4 0 014 4v52a10 10 0 01-10 10H46a4 4 0 01-4-4V12a4 4 0 014-4z" fill={systemId === 'gbc' ? '#4c1d95' : '#334155'} stroke={accentColor} strokeWidth="2.2" />
          <rect x="50" y="14" width="40" height="27" rx="3" fill="#0f172a" />
          <rect x="54" y="18" width="32" height="19" rx="1.5" fill={systemId === 'gbc' ? '#38bdf8' : '#84cc16'} fillOpacity="0.75" />
          {/* D-pad */}
          <path d="M55 48h4v4h4v4h-4v4h-4v-4h-4v-4h4v-4z" fill="#e2e8f0" />
          {/* A / B magenta buttons */}
          <circle cx="80" cy="57" r="4" fill="#ec4899" />
          <circle cx="89" cy="51" r="4" fill="#ec4899" />
        </svg>
      );

    // Game Boy Advance — iconic wide horizontal purple handheld
    case 'gba':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <rect x="12" y="16" width="116" height="48" rx="16" fill="#312e81" stroke="#818cf8" strokeWidth="2.2" />
          <rect x="42" y="22" width="56" height="36" rx="4" fill="#0f172a" />
          <rect x="46" y="26" width="48" height="28" rx="2" fill="#4f46e5" fillOpacity="0.55" />
          <path d="M26 32h4v4h4v4h-4v4h-4v-4h-4v-4h4v-4z" fill="#cbd5e1" />
          <circle cx="109" cy="43" r="4.2" fill="#cbd5e1" />
          <circle cx="118" cy="36" r="4.2" fill="#cbd5e1" />
        </svg>
      );

    // Nintendo DS / 3DS — unmistakable dual-screen clamshell
    case 'nds':
    case 'n3ds':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          {/* Top clamshell */}
          <rect x="30" y="6" width="80" height="32" rx="5" fill="#1e293b" stroke={accentColor} strokeWidth="2" />
          <rect x="44" y="11" width="52" height="22" rx="2" fill={accentColor} fillOpacity="0.35" stroke="#94a3b8" strokeWidth="1" />
          {/* Hinge */}
          <rect x="34" y="38" width="72" height="4" rx="2" fill="#475569" />
          {/* Bottom screen + controls */}
          <rect x="30" y="42" width="80" height="32" rx="5" fill="#1e293b" stroke={accentColor} strokeWidth="2" />
          <rect x="48" y="47" width="44" height="22" rx="2" fill="#0f172a" stroke="#64748b" strokeWidth="1" />
          <circle cx="39" cy="58" r="4" fill="#cbd5e1" />
          <circle cx="101" cy="54" r="2.2" fill="#e2e8f0" />
          <circle cx="101" cy="62" r="2.2" fill="#e2e8f0" />
          <circle cx="97" cy="58" r="2.2" fill="#e2e8f0" />
          <circle cx="105" cy="58" r="2.2" fill="#e2e8f0" />
        </svg>
      );

    // Sega Mega Drive / Saturn / Master System / Sega CD / 32X
    case 'megadrive':
    case 'mastersystem':
    case 'segacd':
    case 'sega32x':
    case 'saturn':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <path d="M36 18c22-4 46-4 68 0 15 3 24 14 24 27 0 12-10 21-22 21-10 0-16-6-26-6H60c-10 0-16 6-26 6-12 0-22-9-22-21 0-13 9-24 24-27z" fill="#111827" stroke={accentColor} strokeWidth="2.3" />
          {/* Round Sega D-pad */}
          <circle cx="38" cy="40" r="11" fill="#1e293b" stroke="#64748b" strokeWidth="1.5" />
          <path d="M36 33h4v5h5v4h-5v5h-4v-5h-5v-4h5v-5z" fill="#e2e8f0" />
          {/* 3/6 buttons arc */}
          <circle cx="90" cy="46" r="4.5" fill={accentColor} />
          <circle cx="101" cy="41" r="4.5" fill={accentColor} />
          <circle cx="112" cy="36" r="4.5" fill={accentColor} />
          <circle cx="93" cy="32" r="3" fill="#94a3b8" />
          <circle cx="102" cy="28" r="3" fill="#94a3b8" />
          <circle cx="111" cy="24" r="3" fill="#94a3b8" />
        </svg>
      );

    // Sega Dreamcast — iconic orange swirl!
    case 'dreamcast':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <path
            d="M70 42c-3 0-6-3-6-6 0-5 5-9 11-9 8 0 14 7 14 15 0 11-10 19-21 19-14 0-24-11-24-25 0-16 14-28 31-28 19 0 33 14 33 32"
            stroke="#f97316"
            strokeWidth="5.5"
            strokeLinecap="round"
          />
          <circle cx="70" cy="38" r="3" fill="#fb923c" />
        </svg>
      );

    // Game Gear / Lynx / WonderSwan / Neo Geo Pocket
    case 'gamegear':
    case 'atarilynx':
    case 'wonderswan':
    case 'wonderswancolor':
    case 'ngp':
    case 'ngpc':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <rect x="14" y="16" width="112" height="48" rx="14" fill="#181c2c" stroke={accentColor} strokeWidth="2.2" />
          <rect x="44" y="23" width="52" height="34" rx="4" fill="#0f172a" stroke="#475569" strokeWidth="1.5" />
          <rect x="48" y="27" width="44" height="26" rx="2" fill={accentColor} fillOpacity="0.3" />
          <circle cx="29" cy="40" r="8" fill="#0f172a" stroke="#94a3b8" strokeWidth="1.8" />
          <circle cx="109" cy="44" r="4.5" fill={accentColor} />
          <circle cx="117" cy="34" r="4.5" fill="#e2e8f0" />
        </svg>
      );

    // PlayStation 1 / 2 / 3 — iconic Triangle, Circle, Cross, Square symbols!
    case 'psx':
    case 'ps2':
    case 'ps3':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          {/* Triangle (green) */}
          <polygon points="28,26 16,50 40,50" stroke="#10b981" strokeWidth="3.5" strokeLinejoin="round" />
          {/* Circle (red) */}
          <circle cx="58" cy="38" r="12" stroke="#f43f5e" strokeWidth="3.5" />
          {/* Cross (blue) */}
          <path d="M78 27l22 22M100 27L78 49" stroke="#3b82f6" strokeWidth="3.5" strokeLinecap="round" />
          {/* Square (pink) */}
          <rect x="110" y="27" width="21" height="21" rx="2" stroke="#ec4899" strokeWidth="3.5" />
        </svg>
      );

    // PSP / PS Vita — sleek pill handheld
    case 'psp':
    case 'psvita':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <rect x="10" y="17" width="120" height="46" rx="22" fill="#0f172a" stroke={accentColor} strokeWidth="2.2" />
          <rect x="38" y="23" width="64" height="34" rx="4" fill="#1e293b" stroke="#38bdf8" strokeWidth="1.4" />
          <path d="M23 32h4v4h4v4h-4v4h-4v-4h-4v-4h4v-4z" fill="#cbd5e1" />
          <circle cx="115" cy="31" r="2.6" fill="#10b981" />
          <circle cx="122" cy="38" r="2.6" fill="#f43f5e" />
          <circle cx="115" cy="45" r="2.6" fill="#3b82f6" />
          <circle cx="108" cy="38" r="2.6" fill="#ec4899" />
        </svg>
      );

    // Xbox / Xbox 360 — iconic glowing green X sphere
    case 'xbox':
    case 'xbox360':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <circle cx="70" cy="40" r="28" fill="#14532d" fillOpacity="0.45" stroke="#22c55e" strokeWidth="2.6" />
          <path d="M51 22c9 6 19 18 38 36M89 22c-9 6-19 18-38 36" stroke="#4ade80" strokeWidth="5" strokeLinecap="round" />
        </svg>
      );

    // Arcade / MAME / FBNeo / Neo Geo — classic arcade joystick + buttons
    case 'arcade':
    case 'mame':
    case 'fbneo':
    case 'neogeo':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <rect x="18" y="34" width="104" height="34" rx="8" fill="#1e2436" stroke={accentColor} strokeWidth="2.2" />
          {/* Joystick */}
          <rect x="43" y="24" width="5" height="22" rx="2" fill="#cbd5e1" />
          <circle cx="45.5" cy="20" r="9" fill="#ef4444" stroke="#fca5a5" strokeWidth="1.5" />
          <ellipse cx="45.5" cy="46" rx="11" ry="4" fill="#0f172a" />
          {/* 6 Arcade buttons */}
          <circle cx="78" cy="46" r="5" fill="#eab308" />
          <circle cx="92" cy="44" r="5" fill="#22c55e" />
          <circle cx="106" cy="46" r="5" fill="#3b82f6" />
          <circle cx="78" cy="58" r="5" fill="#ef4444" />
          <circle cx="92" cy="56" r="5" fill="#a855f7" />
          <circle cx="106" cy="58" r="5" fill="#ec4899" />
        </svg>
      );

    // Atari 2600 / 7800 / Jaguar — iconic Atari joystick
    case 'atari2600':
    case 'atari7800':
    case 'atarijaguar':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <rect x="38" y="38" width="64" height="32" rx="6" fill="#18181b" stroke="#f59e0b" strokeWidth="2.2" />
          <circle cx="51" cy="49" r="5.5" fill="#ef4444" />
          <path d="M68 14h12l-2 28H70l-2-28z" fill="#3f3f46" stroke="#e4e4e7" strokeWidth="1.6" />
          <ellipse cx="74" cy="46" rx="12" ry="5" fill="#27272a" stroke="#f59e0b" strokeWidth="1.4" />
        </svg>
      );

    // Retro Computers (Amiga, C64, MSX) — classic home computer keyboard
    case 'amiga':
    case 'c64':
    case 'msx':
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <rect x="14" y="18" width="112" height="44" rx="6" fill="#1e2436" stroke={accentColor} strokeWidth="2.2" />
          <rect x="22" y="25" width="96" height="28" rx="3" fill="#0f172a" />
          {/* Key rows */}
          <rect x="26" y="29" width="88" height="4" rx="1" fill="#475569" />
          <rect x="26" y="36" width="88" height="4" rx="1" fill="#64748b" />
          <rect x="34" y="43" width="72" height="5" rx="1.5" fill={accentColor} fillOpacity="0.8" />
        </svg>
      );

    // Default / PC Engine / Virtual Boy / PICO-8 — sleek modern gamepad
    default:
      return (
        <svg viewBox="0 0 140 80" fill="none" className={className}>
          <rect x="18" y="18" width="104" height="44" rx="18" fill="#1e2436" stroke={accentColor} strokeWidth="2.2" />
          <path d="M40 31h6v6h6v6h-6v6h-6v-6h-6v-6h6v-6z" fill="#e2e8f0" />
          <circle cx="94" cy="44" r="5" fill={accentColor} />
          <circle cx="106" cy="34" r="5" fill="#e2e8f0" />
        </svg>
      );
  }
};
