import type { ConsoleSummary } from './types';

export interface StagedImportFile {
  id: string;
  file: File;
  detectedSystemId: string | null; // null => auto-detect on server (7z/Hasheous)
  overrideSystemId: string | null;
  detectionHint: string;
  contentKind: 'base' | 'update' | 'dlc';
  titleId: string | null;
  version: string | null;
}

const UNIQUE_EXT_MAP: Record<string, string> = {
  nes: 'nes',
  unf: 'nes',
  unif: 'nes',
  fds: 'fds',
  sfc: 'snes',
  smc: 'snes',
  fig: 'snes',
  swc: 'snes',
  z64: 'n64',
  n64: 'n64',
  v64: 'n64',
  gcm: 'gc',
  gcz: 'gc',
  wbfs: 'wii',
  wad: 'wii',
  wua: 'wiiu',
  wux: 'wiiu',
  wud: 'wiiu',
  nsp: 'switch',
  xci: 'switch',
  nsz: 'switch',
  xcz: 'switch',
  nro: 'switch',
  gb: 'gb',
  gbc: 'gbc',
  gba: 'gba',
  agb: 'gba',
  nds: 'nds',
  dsi: 'nds',
  '3ds': 'n3ds',
  cci: 'n3ds',
  cxi: 'n3ds',
  cia: 'n3ds',
  vb: 'virtualboy',
  sms: 'mastersystem',
  md: 'megadrive',
  gen: 'megadrive',
  smd: 'megadrive',
  '32x': 'sega32x',
  cdi: 'dreamcast',
  gdi: 'dreamcast',
  gg: 'gamegear',
  pbp: 'psx',
  cso: 'psp',
  vpk: 'psvita',
  xiso: 'xbox',
  xex: 'xbox360',
  pce: 'pcengine',
  sgx: 'pcengine',
  neo: 'neogeo',
  ngp: 'ngp',
  ngc: 'ngpc',
  ws: 'wonderswan',
  wsc: 'wonderswancolor',
  a26: 'atari2600',
  a78: 'atari7800',
  lnx: 'atarilynx',
  j64: 'atarijaguar',
  jag: 'atarijaguar',
  adf: 'amiga',
  d64: 'c64',
  mx1: 'msx',
  mx2: 'msx',
  p8: 'pico8',
};

function bytesContainsAscii(buf: Uint8Array, needle: string): boolean {
  const n = needle.length;
  if (buf.length < n) return false;
  const first = needle.charCodeAt(0);
  outer: for (let i = 0; i <= buf.length - n; i++) {
    if (buf[i] !== first) continue;
    for (let j = 1; j < n; j++) {
      if (buf[i + j] !== needle.charCodeAt(j)) continue outer;
    }
    return true;
  }
  return false;
}

function detectFromHeaderBytes(buf: Uint8Array): [string, string] | null {
  if (buf.length >= 4) {
    // NES
    if (buf[0] === 0x4e && buf[1] === 0x45 && buf[2] === 0x53 && buf[3] === 0x1a) {
      return ['nes', 'En-tête iNES'];
    }
    // N64
    if (
      (buf[0] === 0x80 && buf[1] === 0x37 && buf[2] === 0x12 && buf[3] === 0x40) ||
      (buf[0] === 0x37 && buf[1] === 0x80 && buf[2] === 0x40 && buf[3] === 0x12) ||
      (buf[0] === 0x40 && buf[1] === 0x12 && buf[2] === 0x37 && buf[3] === 0x80)
    ) {
      return ['n64', 'En-tête N64'];
    }
  }
  if (buf.length >= 0x20) {
    // GC
    if (buf[0x1c] === 0xc2 && buf[0x1d] === 0x33 && buf[0x1e] === 0x9f && buf[0x1f] === 0x3d) {
      return ['gc', 'ISO GameCube'];
    }
    // Wii
    if (buf[0x18] === 0x5d && buf[0x19] === 0x1c && buf[0x1a] === 0x9e && buf[0x1b] === 0xa3) {
      return ['wii', 'ISO Wii'];
    }
    // Dolphin RVZ/WIA
    if (
      buf.length >= 0x4c &&
      ((buf[0] === 0x52 && buf[1] === 0x56 && buf[2] === 0x5a && buf[3] === 0x01) ||
        (buf[0] === 0x57 && buf[1] === 0x49 && buf[2] === 0x41 && buf[3] === 0x01))
    ) {
      const discType = (buf[0x48] << 24) | (buf[0x49] << 16) | (buf[0x4a] << 8) | buf[0x4b];
      if (discType === 1) return ['gc', 'RVZ GameCube'];
      if (discType === 2) return ['wii', 'RVZ Wii'];
    }
  }
  if (buf.length >= 0x145 && buf[0x104] === 0xce && buf[0x105] === 0xed && buf[0x106] === 0x66) {
    return buf[0x143] === 0xc0 || buf[0x143] === 0x80
      ? ['gbc', 'En-tête Game Boy Color']
      : ['gb', 'En-tête Game Boy'];
  }
  if (buf.length >= 0x0c && buf[0x04] === 0x24 && buf[0x05] === 0xff && buf[0x06] === 0xae) {
    return ['gba', 'En-tête GBA'];
  }
  if (bytesContainsAscii(buf, 'SEGA MEGA DRIVE') || bytesContainsAscii(buf, 'SEGA GENESIS')) {
    return ['megadrive', 'En-tête Mega Drive'];
  }
  if (bytesContainsAscii(buf, 'SEGA SEGASATURN')) return ['saturn', 'Signature Saturn'];
  if (bytesContainsAscii(buf, 'SEGA SEGAKATANA')) return ['dreamcast', 'Signature Dreamcast'];
  if (bytesContainsAscii(buf, 'SEGADISCSYST')) return ['segacd', 'Signature Sega CD'];
  if (bytesContainsAscii(buf, 'MICROSOFT*XBOX*MEDIA')) return ['xbox', 'Signature Xbox'];
  if (bytesContainsAscii(buf, 'PS3_DISC.SFB') || bytesContainsAscii(buf, 'PS3_GAME')) {
    return ['ps3', 'Signature PS3'];
  }
  if (bytesContainsAscii(buf, 'PSP_GAME') || bytesContainsAscii(buf, 'UMD_DATA.BIN')) {
    return ['psp', 'Signature PSP'];
  }
  if (bytesContainsAscii(buf, 'PLAYSTATION')) {
    if (bytesContainsAscii(buf, 'BOOT2') || bytesContainsAscii(buf, 'cdrom0:')) {
      return ['ps2', 'Signature PS2'];
    }
    return ['psx', 'Signature PS1'];
  }
  return null;
}

function classifyClientContent(name: string, systemId: string | null): {
  kind: 'base' | 'update' | 'dlc';
  titleId: string | null;
  version: string | null;
} {
  const lower = name.toLowerCase();
  const tidMatch = name.match(/(?:^|[^0-9a-fA-F])((?:0100|000500|000400)[0-9a-fA-F]{10,12})(?:$|[^0-9a-fA-F])/);
  const tid = tidMatch && tidMatch[1].length === 16 ? tidMatch[1].toUpperCase() : null;

  const verMatch = name.match(/[\[(](v[0-9]+(?:\.[0-9]+)*)[\])]/i) || name.match(/\b(v[0-9]+\.[0-9]+(?:\.[0-9]+)?)\b/i);
  const version = verMatch ? verMatch[1] : null;

  if (tid && tid.startsWith('0100')) {
    const d12 = parseInt(tid[12], 16);
    const suffix = tid.slice(13);
    if (suffix === '000' && (d12 & 1) === 0) return { kind: 'base', titleId: tid, version };
    if (suffix === '800' && (d12 & 1) === 0) return { kind: 'update', titleId: tid, version };
    return { kind: 'dlc', titleId: tid, version };
  }
  if (tid && (tid.startsWith('0005000E') || tid.startsWith('0004000E'))) {
    return { kind: 'update', titleId: tid, version };
  }
  if (tid && (tid.startsWith('0005000C') || tid.startsWith('0004008C'))) {
    return { kind: 'dlc', titleId: tid, version };
  }

  if (
    lower.includes('[dlc') ||
    lower.includes('(dlc)') ||
    lower.includes(' dlc ') ||
    lower.includes('season pass') ||
    lower.includes('expansion pass')
  ) {
    return { kind: 'dlc', titleId: tid, version };
  }

  if (
    lower.includes('[upd]') ||
    lower.includes('[update]') ||
    lower.includes('(update)') ||
    lower.includes(' upd ') ||
    lower.includes(' update ') ||
    lower.includes('[patch]')
  ) {
    return { kind: 'update', titleId: tid, version };
  }

  if (systemId === 'switch' && version && /^v[1-9][0-9]*$/i.test(version)) {
    return { kind: 'update', titleId: tid, version };
  }

  return { kind: 'base', titleId: tid, version };
}

export async function analyzeFileLocally(
  file: File,
  preselectedSystem: string | null,
  _consoles: ConsoleSummary[]
): Promise<StagedImportFile> {
  const name = file.name;
  const ext = name.includes('.') ? name.split('.').pop()!.toLowerCase() : '';
  let detected: string | null = preselectedSystem || null;
  let hint = preselectedSystem ? 'Pré-sélection' : 'Détection serveur (7z / Hasheous)';

  if (!detected && UNIQUE_EXT_MAP[ext]) {
    detected = UNIQUE_EXT_MAP[ext];
    hint = `Extension .${ext}`;
  }

  if (!detected) {
    const up = name.toUpperCase();
    if (/(?:^|[^0-9A-F])0100[0-9A-F]{12}(?:$|[^0-9A-F])/.test(up)) {
      detected = 'switch';
      hint = 'TitleID Switch';
    } else if (up.includes('BLES') || up.includes('BLUS') || up.includes('BCES')) {
      detected = 'ps3';
      hint = 'Code produit PS3';
    } else if (up.includes('PCSE') || up.includes('PCSB')) {
      detected = 'psvita';
      hint = 'Code produit Vita';
    } else if (up.includes('ULES') || up.includes('ULUS')) {
      detected = 'psp';
      hint = 'Code produit PSP';
    }
  }

  // Peek first 128 KB locally in browser for ISO / BIN / RVZ / IMG / ROM!
  if (!detected && !['zip', '7z', 'rar'].includes(ext)) {
    try {
      const slice = await file.slice(0, 131072).arrayBuffer();
      const hdr = detectFromHeaderBytes(new Uint8Array(slice));
      if (hdr) {
        detected = hdr[0];
        hint = hdr[1];
      }
    } catch {
      // ignore read errors
    }
  } else if (!detected && ['zip', '7z', 'rar'].includes(ext)) {
    hint = `Archive .${ext} (inspection 7zz côté serveur)`;
  }

  const cls = classifyClientContent(name, detected);

  return {
    id: `${file.name}-${file.size}-${Math.random().toString(36).slice(2, 8)}`,
    file,
    detectedSystemId: detected,
    overrideSystemId: null,
    detectionHint: hint,
    contentKind: cls.kind,
    titleId: cls.titleId,
    version: cls.version,
  };
}
