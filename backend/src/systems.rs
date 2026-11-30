use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::models::DetectionCandidate;

#[derive(Debug, Clone)]
pub struct SystemDef {
    pub id: &'static str, // Exact ES-DE folder name
    pub name: &'static str,
    pub short_name: &'static str,
    pub manufacturer: &'static str,
    pub release_year: u16,
    pub category: &'static str, // "console", "handheld", "arcade", "computer"
    pub accent_color: &'static str,
    pub extensions: &'static [&'static str],
    pub unique_extensions: &'static [&'static str],
    pub screenscraper_id: Option<u32>,
    pub ra_console_id: Option<u32>,
}

pub const ESDE_SYSTEMS: &[SystemDef] = &[
    // Nintendo Home
    SystemDef {
        id: "nes",
        name: "Nintendo Entertainment System",
        short_name: "NES",
        manufacturer: "Nintendo",
        release_year: 1983,
        category: "console",
        accent_color: "#e11d48",
        extensions: &["nes", "unf", "unif", "zip", "7z"],
        unique_extensions: &["nes", "unf", "unif"],
        screenscraper_id: Some(3),
        ra_console_id: Some(7),
    },
    SystemDef {
        id: "fds",
        name: "Famicom Disk System",
        short_name: "FDS",
        manufacturer: "Nintendo",
        release_year: 1986,
        category: "console",
        accent_color: "#dc2626",
        extensions: &["fds", "zip", "7z"],
        unique_extensions: &["fds"],
        screenscraper_id: Some(106),
        ra_console_id: Some(7),
    },
    SystemDef {
        id: "snes",
        name: "Super Nintendo (SNES)",
        short_name: "SNES",
        manufacturer: "Nintendo",
        release_year: 1990,
        category: "console",
        accent_color: "#7c3aed",
        extensions: &["sfc", "smc", "fig", "swc", "bs", "zip", "7z"],
        unique_extensions: &["sfc", "smc", "fig", "swc"],
        screenscraper_id: Some(4),
        ra_console_id: Some(3),
    },
    SystemDef {
        id: "n64",
        name: "Nintendo 64",
        short_name: "N64",
        manufacturer: "Nintendo",
        release_year: 1996,
        category: "console",
        accent_color: "#16a34a",
        extensions: &["z64", "n64", "v64", "ndd", "zip", "7z"],
        unique_extensions: &["z64", "n64", "v64", "ndd"],
        screenscraper_id: Some(14),
        ra_console_id: Some(2),
    },
    SystemDef {
        id: "gc",
        name: "Nintendo GameCube",
        short_name: "GameCube",
        manufacturer: "Nintendo",
        release_year: 2001,
        category: "console",
        accent_color: "#6366f1",
        extensions: &["gcm", "gcz", "rvz", "ciso", "iso", "wia", "dol", "m3u"],
        unique_extensions: &["gcm", "gcz"],
        screenscraper_id: Some(13),
        ra_console_id: Some(16),
    },
    SystemDef {
        id: "wii",
        name: "Nintendo Wii",
        short_name: "Wii",
        manufacturer: "Nintendo",
        release_year: 2006,
        category: "console",
        accent_color: "#38bdf8",
        extensions: &["wbfs", "rvz", "iso", "ciso", "wia", "wad", "m3u"],
        unique_extensions: &["wbfs", "wad"],
        screenscraper_id: Some(16),
        ra_console_id: Some(19),
    },
    SystemDef {
        id: "wiiu",
        name: "Nintendo Wii U",
        short_name: "Wii U",
        manufacturer: "Nintendo",
        release_year: 2012,
        category: "console",
        accent_color: "#0284c7",
        extensions: &["wua", "wux", "wud", "rpx"],
        unique_extensions: &["wua", "wux", "wud", "rpx"],
        screenscraper_id: Some(18),
        ra_console_id: None,
    },
    SystemDef {
        id: "switch",
        name: "Nintendo Switch",
        short_name: "Switch",
        manufacturer: "Nintendo",
        release_year: 2017,
        category: "console",
        accent_color: "#ef4444",
        extensions: &["nsp", "xci", "nca", "nro", "nsz", "xcz"],
        unique_extensions: &["nsp", "xci", "nsz", "xcz", "nro"],
        screenscraper_id: Some(225),
        ra_console_id: None,
    },
    // Nintendo Handhelds
    SystemDef {
        id: "gb",
        name: "Game Boy",
        short_name: "GB",
        manufacturer: "Nintendo",
        release_year: 1989,
        category: "handheld",
        accent_color: "#84cc16",
        extensions: &["gb", "dmg", "zip", "7z"],
        unique_extensions: &["gb"],
        screenscraper_id: Some(9),
        ra_console_id: Some(4),
    },
    SystemDef {
        id: "gbc",
        name: "Game Boy Color",
        short_name: "GBC",
        manufacturer: "Nintendo",
        release_year: 1998,
        category: "handheld",
        accent_color: "#a855f7",
        extensions: &["gbc", "zip", "7z"],
        unique_extensions: &["gbc"],
        screenscraper_id: Some(10),
        ra_console_id: Some(6),
    },
    SystemDef {
        id: "gba",
        name: "Game Boy Advance",
        short_name: "GBA",
        manufacturer: "Nintendo",
        release_year: 2001,
        category: "handheld",
        accent_color: "#4f46e5",
        extensions: &["gba", "agb", "zip", "7z"],
        unique_extensions: &["gba", "agb"],
        screenscraper_id: Some(12),
        ra_console_id: Some(5),
    },
    SystemDef {
        id: "nds",
        name: "Nintendo DS",
        short_name: "NDS",
        manufacturer: "Nintendo",
        release_year: 2004,
        category: "handheld",
        accent_color: "#94a3b8",
        extensions: &["nds", "dsi", "zip", "7z"],
        unique_extensions: &["nds", "dsi"],
        screenscraper_id: Some(15),
        ra_console_id: Some(18),
    },
    SystemDef {
        id: "n3ds",
        name: "Nintendo 3DS",
        short_name: "3DS",
        manufacturer: "Nintendo",
        release_year: 2011,
        category: "handheld",
        accent_color: "#f43f5e",
        extensions: &["3ds", "cci", "cxi", "cia", "3dsx"],
        unique_extensions: &["3ds", "cci", "cxi", "cia", "3dsx"],
        screenscraper_id: Some(17),
        ra_console_id: Some(62),
    },
    SystemDef {
        id: "virtualboy",
        name: "Virtual Boy",
        short_name: "VB",
        manufacturer: "Nintendo",
        release_year: 1995,
        category: "handheld",
        accent_color: "#b91c1c",
        extensions: &["vb", "vboy", "zip", "7z"],
        unique_extensions: &["vb", "vboy"],
        screenscraper_id: Some(11),
        ra_console_id: Some(28),
    },
    // Sega
    SystemDef {
        id: "mastersystem",
        name: "Sega Master System",
        short_name: "SMS",
        manufacturer: "Sega",
        release_year: 1985,
        category: "console",
        accent_color: "#2563eb",
        extensions: &["sms", "sg", "zip", "7z"],
        unique_extensions: &["sms"],
        screenscraper_id: Some(2),
        ra_console_id: Some(11),
    },
    SystemDef {
        id: "megadrive",
        name: "Sega Mega Drive / Genesis",
        short_name: "Mega Drive",
        manufacturer: "Sega",
        release_year: 1988,
        category: "console",
        accent_color: "#1d4ed8",
        extensions: &["md", "gen", "smd", "bin", "zip", "7z"],
        unique_extensions: &["md", "gen", "smd"],
        screenscraper_id: Some(1),
        ra_console_id: Some(1),
    },
    SystemDef {
        id: "segacd",
        name: "Sega CD / Mega-CD",
        short_name: "Sega CD",
        manufacturer: "Sega",
        release_year: 1991,
        category: "console",
        accent_color: "#0ea5e9",
        extensions: &["chd", "cue", "bin", "iso", "m3u"],
        unique_extensions: &[],
        screenscraper_id: Some(20),
        ra_console_id: Some(9),
    },
    SystemDef {
        id: "sega32x",
        name: "Sega 32X",
        short_name: "32X",
        manufacturer: "Sega",
        release_year: 1994,
        category: "console",
        accent_color: "#f59e0b",
        extensions: &["32x", "zip", "7z"],
        unique_extensions: &["32x"],
        screenscraper_id: Some(19),
        ra_console_id: Some(10),
    },
    SystemDef {
        id: "saturn",
        name: "Sega Saturn",
        short_name: "Saturn",
        manufacturer: "Sega",
        release_year: 1994,
        category: "console",
        accent_color: "#3b82f6",
        extensions: &["chd", "cue", "bin", "iso", "mdf", "m3u"],
        unique_extensions: &[],
        screenscraper_id: Some(22),
        ra_console_id: Some(39),
    },
    SystemDef {
        id: "dreamcast",
        name: "Sega Dreamcast",
        short_name: "Dreamcast",
        manufacturer: "Sega",
        release_year: 1998,
        category: "console",
        accent_color: "#f97316",
        extensions: &["cdi", "gdi", "chd", "cue", "m3u"],
        unique_extensions: &["cdi", "gdi"],
        screenscraper_id: Some(23),
        ra_console_id: Some(40),
    },
    SystemDef {
        id: "gamegear",
        name: "Sega Game Gear",
        short_name: "Game Gear",
        manufacturer: "Sega",
        release_year: 1990,
        category: "handheld",
        accent_color: "#06b6d4",
        extensions: &["gg", "zip", "7z"],
        unique_extensions: &["gg"],
        screenscraper_id: Some(21),
        ra_console_id: Some(15),
    },
    // Sony
    SystemDef {
        id: "psx",
        name: "Sony PlayStation",
        short_name: "PS1",
        manufacturer: "Sony",
        release_year: 1994,
        category: "console",
        accent_color: "#64748b",
        extensions: &["chd", "pbp", "cue", "bin", "iso", "img", "m3u", "ccd"],
        unique_extensions: &["pbp"],
        screenscraper_id: Some(57),
        ra_console_id: Some(12),
    },
    SystemDef {
        id: "ps2",
        name: "Sony PlayStation 2",
        short_name: "PS2",
        manufacturer: "Sony",
        release_year: 2000,
        category: "console",
        accent_color: "#2563eb",
        extensions: &["chd", "iso", "cso", "bin", "gz", "m3u"],
        unique_extensions: &[],
        screenscraper_id: Some(58),
        ra_console_id: Some(21),
    },
    SystemDef {
        id: "ps3",
        name: "Sony PlayStation 3",
        short_name: "PS3",
        manufacturer: "Sony",
        release_year: 2006,
        category: "console",
        accent_color: "#475569",
        extensions: &["iso", "pkg", "ps3"],
        unique_extensions: &["ps3"],
        screenscraper_id: Some(59),
        ra_console_id: None,
    },
    SystemDef {
        id: "psp",
        name: "PlayStation Portable",
        short_name: "PSP",
        manufacturer: "Sony",
        release_year: 2004,
        category: "handheld",
        accent_color: "#0ea5e9",
        extensions: &["iso", "cso", "chd", "pbp"],
        unique_extensions: &["cso"],
        screenscraper_id: Some(61),
        ra_console_id: Some(41),
    },
    SystemDef {
        id: "psvita",
        name: "PlayStation Vita",
        short_name: "PS Vita",
        manufacturer: "Sony",
        release_year: 2011,
        category: "handheld",
        accent_color: "#0284c7",
        extensions: &["vpk", "zip"],
        unique_extensions: &["vpk"],
        screenscraper_id: Some(62),
        ra_console_id: None,
    },
    // Microsoft
    SystemDef {
        id: "xbox",
        name: "Microsoft Xbox",
        short_name: "Xbox",
        manufacturer: "Microsoft",
        release_year: 2001,
        category: "console",
        accent_color: "#22c55e",
        extensions: &["xiso", "iso"],
        unique_extensions: &["xiso"],
        screenscraper_id: Some(32),
        ra_console_id: None,
    },
    SystemDef {
        id: "xbox360",
        name: "Microsoft Xbox 360",
        short_name: "Xbox 360",
        manufacturer: "Microsoft",
        release_year: 2005,
        category: "console",
        accent_color: "#16a34a",
        extensions: &["iso", "xex", "zar"],
        unique_extensions: &["xex", "zar"],
        screenscraper_id: Some(33),
        ra_console_id: None,
    },
    // NEC / SNK / Bandai
    SystemDef {
        id: "pcengine",
        name: "PC Engine / TurboGrafx-16",
        short_name: "PC Engine",
        manufacturer: "NEC",
        release_year: 1987,
        category: "console",
        accent_color: "#f97316",
        extensions: &["pce", "sgx", "zip", "7z"],
        unique_extensions: &["pce", "sgx"],
        screenscraper_id: Some(31),
        ra_console_id: Some(8),
    },
    SystemDef {
        id: "pcenginecd",
        name: "PC Engine CD",
        short_name: "PCE-CD",
        manufacturer: "NEC",
        release_year: 1988,
        category: "console",
        accent_color: "#ea580c",
        extensions: &["chd", "cue", "ccd", "m3u"],
        unique_extensions: &[],
        screenscraper_id: Some(114),
        ra_console_id: Some(76),
    },
    SystemDef {
        id: "neogeo",
        name: "SNK Neo Geo",
        short_name: "Neo Geo",
        manufacturer: "SNK",
        release_year: 1990,
        category: "arcade",
        accent_color: "#eab308",
        extensions: &["zip", "7z", "neo"],
        unique_extensions: &["neo"],
        screenscraper_id: Some(142),
        ra_console_id: Some(27),
    },
    SystemDef {
        id: "ngp",
        name: "Neo Geo Pocket",
        short_name: "NGP",
        manufacturer: "SNK",
        release_year: 1998,
        category: "handheld",
        accent_color: "#ca8a04",
        extensions: &["ngp", "zip", "7z"],
        unique_extensions: &["ngp"],
        screenscraper_id: Some(25),
        ra_console_id: Some(14),
    },
    SystemDef {
        id: "ngpc",
        name: "Neo Geo Pocket Color",
        short_name: "NGPC",
        manufacturer: "SNK",
        release_year: 1999,
        category: "handheld",
        accent_color: "#eab308",
        extensions: &["ngc", "zip", "7z"],
        unique_extensions: &["ngc"],
        screenscraper_id: Some(82),
        ra_console_id: Some(14),
    },
    SystemDef {
        id: "wonderswan",
        name: "WonderSwan",
        short_name: "WS",
        manufacturer: "Bandai",
        release_year: 1999,
        category: "handheld",
        accent_color: "#14b8a6",
        extensions: &["ws", "zip", "7z"],
        unique_extensions: &["ws"],
        screenscraper_id: Some(45),
        ra_console_id: Some(53),
    },
    SystemDef {
        id: "wonderswancolor",
        name: "WonderSwan Color",
        short_name: "WSC",
        manufacturer: "Bandai",
        release_year: 2000,
        category: "handheld",
        accent_color: "#0d9488",
        extensions: &["wsc", "zip", "7z"],
        unique_extensions: &["wsc"],
        screenscraper_id: Some(46),
        ra_console_id: Some(53),
    },
    // Atari
    SystemDef {
        id: "atari2600",
        name: "Atari 2600",
        short_name: "2600",
        manufacturer: "Atari",
        release_year: 1977,
        category: "console",
        accent_color: "#d97706",
        extensions: &["a26", "bin", "zip", "7z"],
        unique_extensions: &["a26"],
        screenscraper_id: Some(26),
        ra_console_id: Some(25),
    },
    SystemDef {
        id: "atari7800",
        name: "Atari 7800",
        short_name: "7800",
        manufacturer: "Atari",
        release_year: 1986,
        category: "console",
        accent_color: "#b45309",
        extensions: &["a78", "zip", "7z"],
        unique_extensions: &["a78"],
        screenscraper_id: Some(41),
        ra_console_id: Some(51),
    },
    SystemDef {
        id: "atarilynx",
        name: "Atari Lynx",
        short_name: "Lynx",
        manufacturer: "Atari",
        release_year: 1989,
        category: "handheld",
        accent_color: "#f59e0b",
        extensions: &["lnx", "o", "zip", "7z"],
        unique_extensions: &["lnx"],
        screenscraper_id: Some(28),
        ra_console_id: Some(13),
    },
    SystemDef {
        id: "atarijaguar",
        name: "Atari Jaguar",
        short_name: "Jaguar",
        manufacturer: "Atari",
        release_year: 1993,
        category: "console",
        accent_color: "#dc2626",
        extensions: &["j64", "jag", "zip", "7z"],
        unique_extensions: &["j64", "jag"],
        screenscraper_id: Some(27),
        ra_console_id: Some(17),
    },
    // Arcade & Computers
    SystemDef {
        id: "arcade",
        name: "Arcade",
        short_name: "Arcade",
        manufacturer: "Various",
        release_year: 1978,
        category: "arcade",
        accent_color: "#ec4899",
        extensions: &["zip", "7z", "chd"],
        unique_extensions: &[],
        screenscraper_id: Some(75),
        ra_console_id: Some(27),
    },
    SystemDef {
        id: "fbneo",
        name: "FinalBurn Neo",
        short_name: "FBNeo",
        manufacturer: "Arcade",
        release_year: 1990,
        category: "arcade",
        accent_color: "#f43f5e",
        extensions: &["zip", "7z"],
        unique_extensions: &[],
        screenscraper_id: Some(75),
        ra_console_id: Some(27),
    },
    SystemDef {
        id: "mame",
        name: "MAME",
        short_name: "MAME",
        manufacturer: "Arcade",
        release_year: 1980,
        category: "arcade",
        accent_color: "#8b5cf6",
        extensions: &["zip", "7z", "chd"],
        unique_extensions: &[],
        screenscraper_id: Some(75),
        ra_console_id: Some(27),
    },
    SystemDef {
        id: "amiga",
        name: "Commodore Amiga",
        short_name: "Amiga",
        manufacturer: "Commodore",
        release_year: 1985,
        category: "computer",
        accent_color: "#ef4444",
        extensions: &["adf", "adz", "dms", "ipf", "lha", "hdf", "zip"],
        unique_extensions: &["adf", "adz", "dms", "ipf", "lha", "hdf"],
        screenscraper_id: Some(64),
        ra_console_id: Some(35),
    },
    SystemDef {
        id: "c64",
        name: "Commodore 64",
        short_name: "C64",
        manufacturer: "Commodore",
        release_year: 1982,
        category: "computer",
        accent_color: "#6366f1",
        extensions: &["d64", "t64", "prg", "crt", "tap", "zip"],
        unique_extensions: &["d64", "t64", "prg"],
        screenscraper_id: Some(66),
        ra_console_id: Some(30),
    },
    SystemDef {
        id: "msx",
        name: "MSX",
        short_name: "MSX",
        manufacturer: "Microsoft / ASCII",
        release_year: 1983,
        category: "computer",
        accent_color: "#0ea5e9",
        extensions: &["mx1", "mx2", "dsk", "rom", "zip"],
        unique_extensions: &["mx1", "mx2"],
        screenscraper_id: Some(113),
        ra_console_id: Some(29),
    },
    SystemDef {
        id: "pico8",
        name: "PICO-8",
        short_name: "PICO-8",
        manufacturer: "Lexaloffle",
        release_year: 2015,
        category: "console",
        accent_color: "#ec4899",
        extensions: &["p8", "png"],
        unique_extensions: &["p8"],
        screenscraper_id: Some(234),
        ra_console_id: None,
    },
];

pub fn find_system(id: &str) -> Option<&'static SystemDef> {
    ESDE_SYSTEMS.iter().find(|s| s.id.eq_ignore_ascii_case(id))
}

pub fn find_system_by_screenscraper_id(ss_id: u32) -> Option<&'static SystemDef> {
    ESDE_SYSTEMS.iter().find(|s| s.screenscraper_id == Some(ss_id))
}

pub fn is_valid_rom_for_system(sys: &SystemDef, filename: &str) -> bool {
    let lower = filename.to_lowercase();
    if lower.starts_with('.') || lower == "gamelist.xml" || lower == "systeminfo.txt" {
        return false;
    }
    if let Some(ext) = Path::new(&lower).extension().and_then(|e| e.to_str()) {
        sys.extensions.contains(&ext)
    } else {
        false
    }
}

/// Clean a ROM filename into a human-friendly title (strip extension, region tags like (USA), [!], etc.)
pub fn clean_title_from_filename(filename: &str) -> String {
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);

    let mut out = String::new();
    let mut depth_paren = 0i32;
    let mut depth_bracket = 0i32;

    for ch in stem.chars() {
        match ch {
            '(' => depth_paren += 1,
            ')' => {
                if depth_paren > 0 {
                    depth_paren -= 1;
                }
            }
            '[' => depth_bracket += 1,
            ']' => {
                if depth_bracket > 0 {
                    depth_bracket -= 1;
                }
            }
            _ if depth_paren == 0 && depth_bracket == 0 => out.push(ch),
            _ => {}
        }
    }

    let cleaned = out.replace('_', " ").trim().to_string();
    if cleaned.is_empty() {
        stem.to_string()
    } else {
        cleaned
    }
}

/// Detect console locally using extension, ZIP inner contents, and binary header magic bytes.
/// Returns (Option<(system_id, method)>, Vec<DetectionCandidate>)
pub fn detect_system_local(
    path: &Path,
    original_filename: &str,
) -> (Option<(&'static str, String)>, Vec<DetectionCandidate>) {
    let mut candidates: Vec<DetectionCandidate> = Vec::new();
    let ext = Path::new(original_filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    // 1. Check unique (unambiguous) extensions first
    if !ext.is_empty() {
        for sys in ESDE_SYSTEMS {
            if sys.unique_extensions.contains(&ext.as_str()) {
                candidates.push(DetectionCandidate {
                    system_id: sys.id.to_string(),
                    system_name: sys.name.to_string(),
                    confidence: 0.98,
                    reason: format!("Extension unique .{}", ext),
                });
                return (
                    Some((sys.id, format!("Extension unique (.{})", ext))),
                    candidates,
                );
            }
        }
    }

    // 2. If ZIP archive, inspect inner file extensions
    if ext == "zip" {
        if let Ok(file) = File::open(path) {
            if let Ok(mut archive) = zip::ZipArchive::new(file) {
                let mut inner_matches: Vec<(&'static SystemDef, String)> = Vec::new();
                for i in 0..archive.len().min(32) {
                    if let Ok(entry) = archive.by_index(i) {
                        let name = entry.name().to_string();
                        if let Some(inner_ext) = Path::new(&name)
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|s| s.to_lowercase())
                        {
                            for sys in ESDE_SYSTEMS {
                                if sys.unique_extensions.contains(&inner_ext.as_str()) {
                                    inner_matches.push((sys, name.clone()));
                                }
                            }
                        }
                    }
                }
                if let Some((sys, inner_name)) = inner_matches.first() {
                    candidates.push(DetectionCandidate {
                        system_id: sys.id.to_string(),
                        system_name: sys.name.to_string(),
                        confidence: 0.95,
                        reason: format!("Fichier interne dans l'archive ZIP : {}", inner_name),
                    });
                    return (
                        Some((sys.id, format!("Contenu ZIP ({})", inner_name))),
                        candidates,
                    );
                }
            }
        }
    }

    // 3. Binary header / magic bytes inspection
    if let Ok(mut f) = File::open(path) {
        let mut buf = vec![0u8; 65536];
        if let Ok(n) = f.read(&mut buf) {
            let slice = &buf[..n];

            // iNES header: "NES\x1A"
            if slice.len() >= 4 && &slice[0..4] == b"NES\x1a" {
                return (
                    Some(("nes", "En-tête binaire iNES".to_string())),
                    vec![DetectionCandidate {
                        system_id: "nes".into(),
                        system_name: "Nintendo Entertainment System".into(),
                        confidence: 0.99,
                        reason: "Signature iNES détectée".into(),
                    }],
                );
            }

            // N64 magic bytes (big/little/byte-swapped)
            if slice.len() >= 4 {
                let m = &slice[0..4];
                if m == [0x80, 0x37, 0x12, 0x40]
                    || m == [0x37, 0x80, 0x40, 0x12]
                    || m == [0x40, 0x12, 0x37, 0x80]
                {
                    return (
                        Some(("n64", "En-tête binaire N64".to_string())),
                        vec![DetectionCandidate {
                            system_id: "n64".into(),
                            system_name: "Nintendo 64".into(),
                            confidence: 0.99,
                            reason: "Signature binaire N64 détectée".into(),
                        }],
                    );
                }
            }

            // GameCube / Wii ISO magic
            if slice.len() >= 0x20 {
                if &slice[0x1C..0x20] == [0xC2, 0x33, 0x9F, 0x3D] {
                    return (
                        Some(("gc", "En-tête ISO GameCube".to_string())),
                        vec![DetectionCandidate {
                            system_id: "gc".into(),
                            system_name: "Nintendo GameCube".into(),
                            confidence: 0.99,
                            reason: "Magic GameCube (0xC2339F3D)".into(),
                        }],
                    );
                }
                if &slice[0x18..0x1C] == [0x5D, 0x1C, 0x9E, 0xA3] {
                    return (
                        Some(("wii", "En-tête ISO Wii".to_string())),
                        vec![DetectionCandidate {
                            system_id: "wii".into(),
                            system_name: "Nintendo Wii".into(),
                            confidence: 0.99,
                            reason: "Magic Wii (0x5D1C9EA3)".into(),
                        }],
                    );
                }
            }

            // Mega Drive / Genesis header at 0x100
            if slice.len() >= 0x110 {
                let hdr = &slice[0x100..0x110];
                if hdr.starts_with(b"SEGA MEGA DRIVE") || hdr.starts_with(b"SEGA GENESIS") {
                    return (
                        Some(("megadrive", "En-tête binaire SEGA Mega Drive".to_string())),
                        vec![DetectionCandidate {
                            system_id: "megadrive".into(),
                            system_name: "Sega Mega Drive / Genesis".into(),
                            confidence: 0.99,
                            reason: "Signature SEGA MEGA DRIVE / GENESIS".into(),
                        }],
                    );
                }
            }

            // Sega Saturn / Dreamcast / Sega CD
            if slice.windows(15).any(|w| w == b"SEGA SEGASATURN") {
                return (
                    Some(("saturn", "Signature SEGA SEGASATURN".to_string())),
                    vec![DetectionCandidate {
                        system_id: "saturn".into(),
                        system_name: "Sega Saturn".into(),
                        confidence: 0.97,
                        reason: "Signature SEGA SEGASATURN détectée".into(),
                    }],
                );
            }
            if slice.windows(15).any(|w| w == b"SEGA SEGAKATANA") {
                return (
                    Some(("dreamcast", "Signature SEGA SEGAKATANA".to_string())),
                    vec![DetectionCandidate {
                        system_id: "dreamcast".into(),
                        system_name: "Sega Dreamcast".into(),
                        confidence: 0.97,
                        reason: "Signature SEGA SEGAKATANA détectée".into(),
                    }],
                );
            }
            if slice.windows(12).any(|w| w == b"SEGADISCSYST") {
                return (
                    Some(("segacd", "Signature SEGADISCSYSTEM".to_string())),
                    vec![DetectionCandidate {
                        system_id: "segacd".into(),
                        system_name: "Sega CD / Mega-CD".into(),
                        confidence: 0.97,
                        reason: "Signature Sega CD détectée".into(),
                    }],
                );
            }

            // PlayStation / PSP / PS2 ISO hints
            if slice.windows(8).any(|w| w == b"PSP_GAME") {
                return (
                    Some(("psp", "Signature ISO PSP_GAME".to_string())),
                    vec![DetectionCandidate {
                        system_id: "psp".into(),
                        system_name: "PlayStation Portable".into(),
                        confidence: 0.97,
                        reason: "Signature PSP_GAME détectée".into(),
                    }],
                );
            }
            if slice.windows(11).any(|w| w == b"PLAYSTATION") {
                // Could be PS1 or PS2 — check deeper for BOOT2 (PS2)
                let mut is_ps2 = slice.windows(5).any(|w| w == b"BOOT2");
                if !is_ps2 && f.seek(SeekFrom::Start(0x8000)).is_ok() {
                    let mut pvd = vec![0u8; 4096];
                    if let Ok(m) = f.read(&mut pvd) {
                        if pvd[..m].windows(5).any(|w| w == b"BOOT2") {
                            is_ps2 = true;
                        }
                    }
                }
                if is_ps2 {
                    return (
                        Some(("ps2", "Signature ISO PlayStation 2".to_string())),
                        vec![DetectionCandidate {
                            system_id: "ps2".into(),
                            system_name: "Sony PlayStation 2".into(),
                            confidence: 0.95,
                            reason: "Signature PLAYSTATION + BOOT2".into(),
                        }],
                    );
                } else {
                    candidates.push(DetectionCandidate {
                        system_id: "psx".into(),
                        system_name: "Sony PlayStation".into(),
                        confidence: 0.85,
                        reason: "Signature PLAYSTATION dans l'image disque".into(),
                    });
                    candidates.push(DetectionCandidate {
                        system_id: "ps2".into(),
                        system_name: "Sony PlayStation 2".into(),
                        confidence: 0.60,
                        reason: "Image disque PlayStation compatible PS2".into(),
                    });
                }
            }
        }
    }

    // 4. Ambiguous extension candidates
    if !ext.is_empty() {
        for sys in ESDE_SYSTEMS {
            if sys.extensions.contains(&ext.as_str())
                && !candidates.iter().any(|c| c.system_id == sys.id)
            {
                candidates.push(DetectionCandidate {
                    system_id: sys.id.to_string(),
                    system_name: sys.name.to_string(),
                    confidence: 0.40,
                    reason: format!("Extension compatible .{}", ext),
                });
            }
        }
    }

    (None, candidates)
}
