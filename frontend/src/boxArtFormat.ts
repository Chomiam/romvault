export type BoxArtShape = 'tall' | 'dvd' | 'bluray' | 'square' | 'landscape';

export interface BoxArtProfile {
  shape: BoxArtShape;
  label: string;
  /** Tailwind aspect ratio class for the card cover */
  aspectClass: string;
  /** Tailwind grid columns class for a single-console library view */
  gridClass: string;
  /** Tailwind size + aspect class for the GameDetailModal hero box art */
  modalBoxClass: string;
}

const PROFILES: Record<BoxArtShape, BoxArtProfile> = {
  tall: {
    shape: 'tall',
    label: 'Boîtier haut (10:16)',
    aspectClass: 'aspect-[10/16]',
    gridClass: 'grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-4',
    modalBoxClass: 'w-24 sm:w-32 aspect-[10/16]',
  },
  dvd: {
    shape: 'dvd',
    label: 'Boîtier standard (5:7)',
    aspectClass: 'aspect-[5/7]',
    gridClass: 'grid-cols-2 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-5 gap-4',
    modalBoxClass: 'w-28 sm:w-36 aspect-[5/7]',
  },
  bluray: {
    shape: 'bluray',
    label: 'Boîtier Blu-ray (4:5)',
    aspectClass: 'aspect-[4/5]',
    gridClass: 'grid-cols-2 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-5 gap-4',
    modalBoxClass: 'w-28 sm:w-36 aspect-[4/5]',
  },
  square: {
    shape: 'square',
    label: 'Boîtier carré (1:1)',
    aspectClass: 'aspect-square',
    gridClass: 'grid-cols-2 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-5 gap-4',
    modalBoxClass: 'w-32 sm:w-40 aspect-square',
  },
  landscape: {
    shape: 'landscape',
    label: 'Boîte paysage (10:7)',
    aspectClass: 'aspect-[10/7]',
    gridClass: 'grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-5',
    modalBoxClass: 'w-40 sm:w-52 aspect-[10/7]',
  },
};

const SYSTEM_BOX_SHAPE: Record<string, BoxArtShape> = {
  // Tall slim cases (Switch, PSP)
  switch: 'tall',
  psp: 'tall',

  // Landscape horizontal boxes (SNES, N64, Lynx)
  snes: 'landscape',
  n64: 'landscape',
  atarilynx: 'landscape',

  // Square / Jewel cases / Square handheld boxes
  psx: 'square',
  dreamcast: 'square',
  gb: 'square',
  gbc: 'square',
  gba: 'square',
  nds: 'square',
  n3ds: 'square',
  gamegear: 'square',
  pcengine: 'square',
  pcenginecd: 'square',
  ngp: 'square',
  ngpc: 'square',
  virtualboy: 'square',
  pico8: 'square',

  // Blu-ray / compact vertical cases
  ps3: 'bluray',
  psvita: 'bluray',
  wonderswan: 'bluray',
  wonderswancolor: 'bluray',

  // Standard DVD / vertical cartridge & arcade boxes
  nes: 'dvd',
  fds: 'dvd',
  gc: 'dvd',
  wii: 'dvd',
  wiiu: 'dvd',
  mastersystem: 'dvd',
  megadrive: 'dvd',
  segacd: 'dvd',
  sega32x: 'dvd',
  saturn: 'dvd',
  ps2: 'dvd',
  xbox: 'dvd',
  xbox360: 'dvd',
  neogeo: 'dvd',
  atari2600: 'dvd',
  atari7800: 'dvd',
  atarijaguar: 'dvd',
  arcade: 'dvd',
  fbneo: 'dvd',
  mame: 'dvd',
  amiga: 'dvd',
  c64: 'dvd',
  msx: 'dvd',
};

export function getBoxArtProfile(systemId?: string | null): BoxArtProfile {
  if (!systemId || systemId === 'all') {
    return PROFILES.dvd;
  }
  const shape = SYSTEM_BOX_SHAPE[systemId.toLowerCase()] || 'dvd';
  return PROFILES[shape];
}
