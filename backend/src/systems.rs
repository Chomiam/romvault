use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Command, Stdio};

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
        extensions: &["gcm", "gcz", "rvz", "ciso", "iso", "wia", "dol", "m3u", "7z", "zip"],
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
        extensions: &["wbfs", "rvz", "iso", "ciso", "wia", "wad", "m3u", "7z", "zip"],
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
        extensions: &["wua", "wux", "wud", "rpx", "7z", "zip"],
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
        extensions: &["nsp", "xci", "nca", "nro", "nsz", "xcz", "7z", "zip"],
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
        extensions: &["3ds", "cci", "cxi", "cia", "3dsx", "7z", "zip"],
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
        extensions: &["chd", "cue", "bin", "iso", "m3u", "7z", "zip"],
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
        extensions: &["chd", "cue", "bin", "iso", "mdf", "m3u", "7z", "zip"],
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
        extensions: &["cdi", "gdi", "chd", "cue", "m3u", "7z", "zip"],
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
        extensions: &["chd", "pbp", "cue", "bin", "iso", "img", "m3u", "ccd", "7z", "zip"],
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
        extensions: &["chd", "iso", "cso", "bin", "gz", "m3u", "7z", "zip"],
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
        extensions: &["iso", "pkg", "ps3", "7z", "zip"],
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
        extensions: &["iso", "cso", "chd", "pbp", "7z", "zip"],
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
        extensions: &["vpk", "zip", "7z"],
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
        extensions: &["xiso", "iso", "7z", "zip"],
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
        extensions: &["iso", "xex", "zar", "7z", "zip"],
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
        extensions: &["chd", "cue", "ccd", "m3u", "7z", "zip"],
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

#[derive(Debug, Clone)]
pub struct ArchiveEntryInfo {
    pub path: String,
    pub size: u64,
    pub crc32: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionStrategy {
    ChdCd,
    ChdDvd,
    Rvz,
    ZipUltra,
    SevenZipMax,
    SwitchNszOr7z,
    Skip,
}

#[derive(Debug, Clone, Copy)]
pub struct CompressionPolicy {
    #[allow(dead_code)]
    pub system_id: &'static str,
    pub strategy: CompressionStrategy,
    pub target_ext: &'static str,
    pub playable_directly: bool,
    pub is_arcade_set: bool,
    pub estimated_ratio: f64,
    pub optimal_extensions: &'static [&'static str],
    pub skip_extensions: &'static [&'static str],
    pub profile_id: &'static str,
}

/// Exhaustive compression policy for all 46 ES-DE systems.
pub fn compression_policy_for_system(id: &str) -> Option<CompressionPolicy> {
    let lower = id.to_ascii_lowercase();
    let policy = match lower.as_str() {
        // Category A — Optical CD/DVD -> CHD (7 consoles)
        "psx" => CompressionPolicy {
            system_id: "psx",
            strategy: CompressionStrategy::ChdCd,
            target_ext: "chd",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.42,
            optimal_extensions: &["chd", "pbp"],
            skip_extensions: &["m3u"],
            profile_id: "chd-cd-v5",
        },
        "segacd" => CompressionPolicy {
            system_id: "segacd",
            strategy: CompressionStrategy::ChdCd,
            target_ext: "chd",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.45,
            optimal_extensions: &["chd"],
            skip_extensions: &["m3u"],
            profile_id: "chd-cd-v5",
        },
        "saturn" => CompressionPolicy {
            system_id: "saturn",
            strategy: CompressionStrategy::ChdCd,
            target_ext: "chd",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.44,
            optimal_extensions: &["chd"],
            skip_extensions: &["m3u"],
            profile_id: "chd-cd-v5",
        },
        "dreamcast" => CompressionPolicy {
            system_id: "dreamcast",
            strategy: CompressionStrategy::ChdCd,
            target_ext: "chd",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.48,
            optimal_extensions: &["chd"],
            skip_extensions: &["m3u"],
            profile_id: "chd-cd-v5",
        },
        "pcenginecd" => CompressionPolicy {
            system_id: "pcenginecd",
            strategy: CompressionStrategy::ChdCd,
            target_ext: "chd",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.46,
            optimal_extensions: &["chd"],
            skip_extensions: &["m3u"],
            profile_id: "chd-cd-v5",
        },
        "ps2" => CompressionPolicy {
            system_id: "ps2",
            strategy: CompressionStrategy::ChdDvd,
            target_ext: "chd",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.38,
            optimal_extensions: &["chd"],
            skip_extensions: &["m3u"],
            profile_id: "chd-dvd-v5",
        },
        "psp" => CompressionPolicy {
            system_id: "psp",
            strategy: CompressionStrategy::ChdDvd,
            target_ext: "chd",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.35,
            optimal_extensions: &["chd", "pbp"],
            skip_extensions: &["m3u"],
            profile_id: "chd-dvd-v5",
        },

        // Category B — GameCube & Wii -> RVZ (2 consoles)
        "gc" => CompressionPolicy {
            system_id: "gc",
            strategy: CompressionStrategy::Rvz,
            target_ext: "rvz",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.42,
            optimal_extensions: &["rvz"],
            skip_extensions: &["m3u", "dol"],
            profile_id: "rvz-zstd5-v1",
        },
        "wii" => CompressionPolicy {
            system_id: "wii",
            strategy: CompressionStrategy::Rvz,
            target_ext: "rvz",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.48,
            optimal_extensions: &["rvz"],
            skip_extensions: &["m3u", "wad"],
            profile_id: "rvz-zstd5-v1",
        },

        // Category C — Cartridges, Handhelds, Arcade & Computers -> ZIP Deflate Ultra (29 consoles)
        // Nintendo (9)
        "nes" | "fds" | "snes" | "n64" | "gb" | "gbc" | "gba" | "nds" | "virtualboy" => {
            let static_id = match lower.as_str() {
                "nes" => "nes",
                "fds" => "fds",
                "snes" => "snes",
                "n64" => "n64",
                "gb" => "gb",
                "gbc" => "gbc",
                "gba" => "gba",
                "nds" => "nds",
                _ => "virtualboy",
            };
            CompressionPolicy {
                system_id: static_id,
                strategy: CompressionStrategy::ZipUltra,
                target_ext: "zip",
                playable_directly: true,
                is_arcade_set: false,
                estimated_ratio: 0.38,
                optimal_extensions: &["7z"],
                skip_extensions: &[],
                profile_id: "zip-ultra-v1",
            }
        }
        // Sega (4)
        "mastersystem" | "megadrive" | "sega32x" | "gamegear" => {
            let static_id = match lower.as_str() {
                "mastersystem" => "mastersystem",
                "megadrive" => "megadrive",
                "sega32x" => "sega32x",
                _ => "gamegear",
            };
            CompressionPolicy {
                system_id: static_id,
                strategy: CompressionStrategy::ZipUltra,
                target_ext: "zip",
                playable_directly: true,
                is_arcade_set: false,
                estimated_ratio: 0.36,
                optimal_extensions: &["7z"],
                skip_extensions: &[],
                profile_id: "zip-ultra-v1",
            }
        }
        // NEC / SNK / Bandai (5)
        "pcengine" | "ngp" | "ngpc" | "wonderswan" | "wonderswancolor" => {
            let static_id = match lower.as_str() {
                "pcengine" => "pcengine",
                "ngp" => "ngp",
                "ngpc" => "ngpc",
                "wonderswan" => "wonderswan",
                _ => "wonderswancolor",
            };
            CompressionPolicy {
                system_id: static_id,
                strategy: CompressionStrategy::ZipUltra,
                target_ext: "zip",
                playable_directly: true,
                is_arcade_set: false,
                estimated_ratio: 0.36,
                optimal_extensions: &["7z"],
                skip_extensions: &[],
                profile_id: "zip-ultra-v1",
            }
        }
        // Atari (4)
        "atari2600" | "atari7800" | "atarilynx" | "atarijaguar" => {
            let static_id = match lower.as_str() {
                "atari2600" => "atari2600",
                "atari7800" => "atari7800",
                "atarilynx" => "atarilynx",
                _ => "atarijaguar",
            };
            CompressionPolicy {
                system_id: static_id,
                strategy: CompressionStrategy::ZipUltra,
                target_ext: "zip",
                playable_directly: true,
                is_arcade_set: false,
                estimated_ratio: 0.35,
                optimal_extensions: &["7z"],
                skip_extensions: &[],
                profile_id: "zip-ultra-v1",
            }
        }
        // Arcade sets (4) — existing Deflate zips excluded by default, .chd strictly ignored
        "arcade" | "fbneo" | "mame" | "neogeo" => {
            let static_id = match lower.as_str() {
                "arcade" => "arcade",
                "fbneo" => "fbneo",
                "mame" => "mame",
                _ => "neogeo",
            };
            CompressionPolicy {
                system_id: static_id,
                strategy: CompressionStrategy::ZipUltra,
                target_ext: "zip",
                playable_directly: true,
                is_arcade_set: true,
                estimated_ratio: 0.25,
                optimal_extensions: &["7z"],
                skip_extensions: &["chd"],
                profile_id: "zip-ultra-v1",
            }
        }
        // Computers (3)
        "amiga" => CompressionPolicy {
            system_id: "amiga",
            strategy: CompressionStrategy::ZipUltra,
            target_ext: "zip",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.45,
            optimal_extensions: &["7z", "lha", "adz", "dms"],
            skip_extensions: &["lha", "adz", "dms"],
            profile_id: "zip-ultra-v1",
        },
        "c64" | "msx" => {
            let static_id = if lower == "c64" { "c64" } else { "msx" };
            CompressionPolicy {
                system_id: static_id,
                strategy: CompressionStrategy::ZipUltra,
                target_ext: "zip",
                playable_directly: true,
                is_arcade_set: false,
                estimated_ratio: 0.40,
                optimal_extensions: &["7z"],
                skip_extensions: &[],
                profile_id: "zip-ultra-v1",
            }
        }

        // Category D — Modern consoles not playable in .zip -> 7z LZMA2 max or native (7 consoles)
        "switch" => CompressionPolicy {
            system_id: "switch",
            strategy: CompressionStrategy::SwitchNszOr7z,
            target_ext: "7z",
            playable_directly: false,
            is_arcade_set: false,
            estimated_ratio: 0.28,
            optimal_extensions: &["nsz", "xcz", "7z"],
            skip_extensions: &["nro"],
            profile_id: "7z-lzma2-ultra-v1",
        },
        "wiiu" => CompressionPolicy {
            system_id: "wiiu",
            strategy: CompressionStrategy::SevenZipMax,
            target_ext: "7z",
            playable_directly: false,
            is_arcade_set: false,
            estimated_ratio: 0.32,
            optimal_extensions: &["wua", "7z"],
            skip_extensions: &[],
            profile_id: "7z-lzma2-ultra-v1",
        },
        "n3ds" => CompressionPolicy {
            system_id: "n3ds",
            strategy: CompressionStrategy::SevenZipMax,
            target_ext: "7z",
            playable_directly: false,
            is_arcade_set: false,
            estimated_ratio: 0.35,
            optimal_extensions: &["7z"],
            skip_extensions: &["3dsx"],
            profile_id: "7z-lzma2-ultra-v1",
        },
        "ps3" => CompressionPolicy {
            system_id: "ps3",
            strategy: CompressionStrategy::SevenZipMax,
            target_ext: "7z",
            playable_directly: false,
            is_arcade_set: false,
            estimated_ratio: 0.28,
            optimal_extensions: &["7z"],
            skip_extensions: &[],
            profile_id: "7z-lzma2-ultra-v1",
        },
        "psvita" => CompressionPolicy {
            system_id: "psvita",
            strategy: CompressionStrategy::SevenZipMax,
            target_ext: "7z",
            playable_directly: false,
            is_arcade_set: false,
            estimated_ratio: 0.22,
            optimal_extensions: &["7z"],
            // .vpk is kept intact by default (directly installable on Vita3K), opt-in via include_vita_vpk
            skip_extensions: &["vpk"],
            profile_id: "7z-lzma2-ultra-v1",
        },
        "xbox" => CompressionPolicy {
            system_id: "xbox",
            strategy: CompressionStrategy::SevenZipMax,
            target_ext: "7z",
            playable_directly: false,
            is_arcade_set: false,
            estimated_ratio: 0.34,
            optimal_extensions: &["7z"],
            skip_extensions: &[],
            profile_id: "7z-lzma2-ultra-v1",
        },
        "xbox360" => CompressionPolicy {
            system_id: "xbox360",
            strategy: CompressionStrategy::SevenZipMax,
            target_ext: "7z",
            playable_directly: false,
            is_arcade_set: false,
            estimated_ratio: 0.30,
            optimal_extensions: &["zar", "7z"],
            skip_extensions: &[],
            profile_id: "7z-lzma2-ultra-v1",
        },

        // Category E — Excluded (1 console)
        "pico8" => CompressionPolicy {
            system_id: "pico8",
            strategy: CompressionStrategy::Skip,
            target_ext: "",
            playable_directly: true,
            is_arcade_set: false,
            estimated_ratio: 0.0,
            optimal_extensions: &["p8", "png"],
            skip_extensions: &["p8", "png"],
            profile_id: "skip",
        },

        _ => return None,
    };
    Some(policy)
}

pub(crate) fn sevenzip_bin() -> &'static str {
    if Path::new("/usr/bin/7zz").exists() {
        "7zz"
    } else {
        "7z"
    }
}

/// Inspect `.zip`, `.7z`, `.rar` contents via `7zz`/`7z l -slt` without extracting the archive,
/// returning a detailed French error if the archive is empty, password-protected, corrupted or truncated.
pub fn inspect_archive_checked(archive_path: &Path) -> Result<Vec<ArchiveEntryInfo>, String> {
    let meta = std::fs::metadata(archive_path)
        .map_err(|e| format!("Impossible de lire l'archive : {}", e))?;
    if meta.len() == 0 {
        return Err("Archive vide (0 octet)".to_string());
    }

    let output = Command::new(sevenzip_bin())
        .arg("l")
        .arg("-slt")
        .arg("-p")
        .arg(archive_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Impossible d'exécuter l'inspecteur d'archive (7z/7zz) : {}", e))?;

    let stdout_text = String::from_utf8_lossy(&output.stdout);
    let stderr_text = String::from_utf8_lossy(&output.stderr);
    let combined_lower = format!("{}\n{}", stderr_text, stdout_text).to_lowercase();

    // Detect password-protected archives first (7z may exit non-zero with header encryption, or 0 with Encrypted = +)
    if combined_lower.contains("wrong password")
        || combined_lower.contains("enter password")
        || combined_lower.contains("cannot open encrypted archive")
        || combined_lower.contains("can not open encrypted archive")
    {
        return Err("Archive protégée par mot de passe (non prise en charge)".to_string());
    }

    // Detect truncation, corruption, or non-archive files from stdout/stderr or exit code
    if combined_lower.contains("unexpected end") {
        return Err("Archive tronquée ou incomplète (fin de fichier inattendue)".to_string());
    }
    if combined_lower.contains("can not open the file as archive")
        || combined_lower.contains("cannot open the file as")
        || combined_lower.contains("is not archive")
    {
        return Err("Fichier non reconnu comme une archive valide ou en-tête corrompu".to_string());
    }
    if combined_lower.contains("headers error") {
        return Err("Archive corrompue (erreur d'en-têtes)".to_string());
    }
    if combined_lower.contains("data error") || combined_lower.contains("crc failed") {
        return Err("Archive corrompue (erreur de données ou CRC invalide)".to_string());
    }
    if !output.status.success() {
        let code = output.status.code().unwrap_or(-1);
        return Err(format!("Archive corrompue ou illisible (code de sortie {})", code));
    }

    // Parse entries section (after the "----------" separator line)
    let mut in_entries = false;
    let mut entries = Vec::new();
    let mut cur_path: Option<String> = None;
    let mut cur_size: u64 = 0;
    let mut cur_crc: Option<String> = None;
    let mut is_folder = false;
    let mut any_encrypted = false;

    for line in stdout_text.lines() {
        let trimmed = line.trim();
        if !in_entries {
            if trimmed == "----------" {
                in_entries = true;
            }
            continue;
        }
        if trimmed.is_empty() {
            if let Some(p) = cur_path.take() {
                if !is_folder && !p.is_empty() {
                    entries.push(ArchiveEntryInfo {
                        path: p,
                        size: cur_size,
                        crc32: cur_crc.take(),
                    });
                }
            }
            cur_size = 0;
            cur_crc = None;
            is_folder = false;
            continue;
        }
        if let Some(v) = trimmed.strip_prefix("Path = ") {
            cur_path = Some(v.to_string());
        } else if let Some(v) = trimmed.strip_prefix("Size = ") {
            cur_size = v.parse::<u64>().unwrap_or(0);
        } else if let Some(v) = trimmed.strip_prefix("CRC = ") {
            let c = v.trim().to_uppercase();
            if c.len() == 8 {
                cur_crc = Some(c);
            }
        } else if let Some(v) = trimmed.strip_prefix("Folder = ") {
            if v == "+" {
                is_folder = true;
            }
        } else if let Some(v) = trimmed.strip_prefix("Attributes = ") {
            // In .7z archives, 7z/7zz omits "Folder = +" and signals directories via "Attributes = D..."
            if v.starts_with('D') || v.starts_with('d') {
                is_folder = true;
            }
        } else if let Some(v) = trimmed.strip_prefix("Encrypted = ") {
            if v.trim() == "+" {
                any_encrypted = true;
            }
        }
    }
    if let Some(p) = cur_path {
        if !is_folder && !p.is_empty() {
            entries.push(ArchiveEntryInfo {
                path: p,
                size: cur_size,
                crc32: cur_crc,
            });
        }
    }

    if any_encrypted {
        return Err("Archive protégée par mot de passe (fichiers chiffrés)".to_string());
    }
    if entries.is_empty() {
        return Err("Archive vide (aucun fichier trouvé à l'intérieur)".to_string());
    }

    Ok(entries)
}

/// Inspect `.zip`, `.7z`, `.rar` contents via `7zz`/`7z l -slt` without extracting the archive.
/// Returns list of files inside (with their uncompressed CRC32!).
pub fn inspect_archive_entries(archive_path: &Path) -> Vec<ArchiveEntryInfo> {
    inspect_archive_checked(archive_path).unwrap_or_default()
}

/// Extract only the first `max_bytes` of a specific file inside an archive into memory using `7z e -so`.
pub(crate) fn peek_archive_entry_bytes(archive_path: &Path, inner_path: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let mut child = Command::new(sevenzip_bin())
        .arg("e")
        .arg("-so")
        .arg("-p")
        .arg("--")
        .arg(archive_path)
        .arg(inner_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let mut out = Vec::with_capacity(max_bytes);
    if let Some(mut stdout) = child.stdout.take() {
        let mut limited = stdout.by_ref().take(max_bytes as u64);
        let _ = limited.read_to_end(&mut out);
    }
    let _ = child.kill();
    let _ = child.wait();
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Detect console from binary header bytes (supports up to 128 KB slice).
fn detect_system_from_bytes(
    slice: &[u8],
    uncompressed_size: u64,
) -> (Option<(&'static str, String)>, Vec<DetectionCandidate>) {
    let mut candidates = Vec::new();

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

    // GameCube / Wii ISO magic (and RVZ/WIA Dolphin container!)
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
        // Dolphin RVZ/WIA header: "RVZ\x01" or "WIA\x01", disc type at 0x48 (1=GC, 2=Wii)
        if slice.len() >= 0x50 && (&slice[0..4] == b"RVZ\x01" || &slice[0..4] == b"WIA\x01") {
            let disc_type = u32::from_be_bytes([slice[0x48], slice[0x49], slice[0x4A], slice[0x4B]]);
            if disc_type == 1 {
                return (
                    Some(("gc", "Conteneur Dolphin RVZ/WIA (GameCube)".to_string())),
                    vec![DetectionCandidate {
                        system_id: "gc".into(),
                        system_name: "Nintendo GameCube".into(),
                        confidence: 0.99,
                        reason: "En-tête RVZ GameCube".into(),
                    }],
                );
            } else if disc_type == 2 {
                return (
                    Some(("wii", "Conteneur Dolphin RVZ/WIA (Wii)".to_string())),
                    vec![DetectionCandidate {
                        system_id: "wii".into(),
                        system_name: "Nintendo Wii".into(),
                        confidence: 0.99,
                        reason: "En-tête RVZ Wii".into(),
                    }],
                );
            }
        }
    }

    // Game Boy / Game Boy Color Nintendo Logo at 0x104
    const GB_LOGO_START: [u8; 8] = [0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B];
    if slice.len() >= 0x145 && slice[0x104..0x10C] == GB_LOGO_START {
        let cgb = slice[0x143];
        if cgb == 0xC0 || cgb == 0x80 {
            return (
                Some(("gbc", "En-tête binaire Game Boy Color".to_string())),
                vec![DetectionCandidate {
                    system_id: "gbc".into(),
                    system_name: "Game Boy Color".into(),
                    confidence: 0.98,
                    reason: "Logo Nintendo + flag CGB".into(),
                }],
            );
        }
        return (
            Some(("gb", "En-tête binaire Game Boy".to_string())),
            vec![DetectionCandidate {
                system_id: "gb".into(),
                system_name: "Game Boy".into(),
                confidence: 0.98,
                reason: "Logo Nintendo Game Boy".into(),
            }],
        );
    }

    // GBA Nintendo Logo at 0x04
    const GBA_LOGO_START: [u8; 8] = [0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21];
    if slice.len() >= 0xC0 && slice[0x04..0x0C] == GBA_LOGO_START {
        return (
            Some(("gba", "En-tête binaire Game Boy Advance".to_string())),
            vec![DetectionCandidate {
                system_id: "gba".into(),
                system_name: "Game Boy Advance".into(),
                confidence: 0.99,
                reason: "Logo Nintendo GBA détecté".into(),
            }],
        );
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

    // Master System / Game Gear ("TMR SEGA" at 0x7FF0)
    if slice.len() >= 0x7FF8 && &slice[0x7FF0..0x7FF8] == b"TMR SEGA" {
        candidates.push(DetectionCandidate {
            system_id: "mastersystem".into(),
            system_name: "Sega Master System".into(),
            confidence: 0.85,
            reason: "Signature TMR SEGA détectée".into(),
        });
        candidates.push(DetectionCandidate {
            system_id: "gamegear".into(),
            system_name: "Sega Game Gear".into(),
            confidence: 0.70,
            reason: "Signature TMR SEGA compatible Game Gear".into(),
        });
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

    // Microsoft Xbox ISO ("MICROSOFT*XBOX*MEDIA" at 0x10000)
    if slice.windows(20).any(|w| w == b"MICROSOFT*XBOX*MEDIA") {
        return (
            Some(("xbox", "Signature ISO Microsoft Xbox".to_string())),
            vec![DetectionCandidate {
                system_id: "xbox".into(),
                system_name: "Microsoft Xbox".into(),
                confidence: 0.98,
                reason: "Signature MICROSOFT*XBOX*MEDIA détectée".into(),
            }],
        );
    }

    // Sony PS3 / PSP / PS2 / PS1 ISO hints
    if slice.windows(12).any(|w| w == b"PS3_DISC.SFB") || slice.windows(8).any(|w| w == b"PS3_GAME") {
        return (
            Some(("ps3", "Signature ISO PlayStation 3".to_string())),
            vec![DetectionCandidate {
                system_id: "ps3".into(),
                system_name: "Sony PlayStation 3".into(),
                confidence: 0.98,
                reason: "Signature PS3_DISC.SFB / PS3_GAME".into(),
            }],
        );
    }
    if slice.windows(8).any(|w| w == b"PSP_GAME") || slice.windows(12).any(|w| w == b"UMD_DATA.BIN") {
        return (
            Some(("psp", "Signature ISO PSP_GAME".to_string())),
            vec![DetectionCandidate {
                system_id: "psp".into(),
                system_name: "PlayStation Portable".into(),
                confidence: 0.97,
                reason: "Signature PSP_GAME / UMD_DATA.BIN détectée".into(),
            }],
        );
    }
    if slice.windows(11).any(|w| w == b"PLAYSTATION") {
        // ISO-9660 Primary Volume Descriptor volume space size (sectors * 2048) at 0x8050
        let iso_pvd_bytes: u64 = if slice.len() >= 0x8054 && &slice[0x8000..0x8006] == b"\x01CD001" {
            let sectors = u32::from_le_bytes([
                slice[0x8050],
                slice[0x8051],
                slice[0x8052],
                slice[0x8053],
            ]) as u64;
            sectors * 2048
        } else {
            0
        };

        let is_dvd_size = uncompressed_size > 780_000_000 || iso_pvd_bytes > 780_000_000;
        let has_udf = slice.windows(5).any(|w| w == b"BEA01" || w == b"NSR02" || w == b"NSR03");
        let has_ps2_sig = slice.windows(5).any(|w| w == b"BOOT2")
            || slice.windows(7).any(|w| w == b"cdrom0:")
            || slice.windows(6).any(|w| {
                w == b"SLES_5"
                    || w == b"SLUS_2"
                    || w == b"SCES_5"
                    || w == b"SLPM_6"
                    || w == b"SLPS_2"
            })
            || slice.windows(7).any(|w| w == b"SCUS_97");

        if is_dvd_size || has_udf || has_ps2_sig {
            let reason = if has_ps2_sig {
                "Signature PLAYSTATION + BOOT2/cdrom0".to_string()
            } else if has_udf {
                "Image DVD PlayStation 2 (ISO9660 + UDF)".to_string()
            } else {
                "Image DVD PlayStation 2 (> 780 Mo)".to_string()
            };
            return (
                Some(("ps2", format!("Signature ISO PlayStation 2"))),
                vec![DetectionCandidate {
                    system_id: "ps2".into(),
                    system_name: "Sony PlayStation 2".into(),
                    confidence: 0.98,
                    reason,
                }],
            );
        }

        let is_ps1_sig = slice.windows(16).any(|w| w == b"LICENSED BY SONY")
            || slice.windows(8).any(|w| w == b"CD-XA001")
            || slice.windows(6).any(|w| {
                w == b"SLES_0" || w == b"SLUS_0" || w == b"SCES_0"
            })
            || slice.windows(7).any(|w| w == b"SCUS_94");

        if is_ps1_sig {
            return (
                Some(("psx", "Signature ISO PlayStation 1".to_string())),
                vec![
                    DetectionCandidate {
                        system_id: "psx".into(),
                        system_name: "Sony PlayStation".into(),
                        confidence: 0.96,
                        reason: "Signature CD-ROM PlayStation 1 (CD-XA / licence)".into(),
                    },
                    DetectionCandidate {
                        system_id: "ps2".into(),
                        system_name: "Sony PlayStation 2".into(),
                        confidence: 0.45,
                        reason: "Image disque PlayStation".into(),
                    },
                ],
            );
        }

        // Small PlayStation CD image (< 780 MB) without definitive PS1/PS2 marker in first 128 KB:
        // let Hasheous or manual selection decide rather than misclassifying PS2 CD games as PS1.
        return (
            None,
            vec![
                DetectionCandidate {
                    system_id: "ps2".into(),
                    system_name: "Sony PlayStation 2".into(),
                    confidence: 0.65,
                    reason: "Image disque PlayStation (CD)".into(),
                },
                DetectionCandidate {
                    system_id: "psx".into(),
                    system_name: "Sony PlayStation".into(),
                    confidence: 0.65,
                    reason: "Image disque PlayStation (CD)".into(),
                },
            ],
        );
    }

    (None, candidates)
}

/// Detect console from product codes / TitleIDs present in the filename.
fn detect_system_from_product_codes(filename: &str) -> Option<(&'static str, String)> {
    let up = filename.to_uppercase();
    if up.contains("0100") && up.as_bytes().windows(16).any(|w| w.starts_with(b"0100") && w.iter().all(|b| b.is_ascii_hexdigit())) {
        return Some(("switch", "TitleID Nintendo Switch (0100...)".to_string()));
    }
    if up.contains("00050000") || up.contains("0005000E") || up.contains("0005000C") {
        return Some(("wiiu", "TitleID Nintendo Wii U".to_string()));
    }
    if up.contains("00040000") || up.contains("0004000E") || up.contains("0004008C") {
        return Some(("n3ds", "TitleID Nintendo 3DS".to_string()));
    }
    if up.contains("BLES") || up.contains("BLUS") || up.contains("BCES") || up.contains("BCUS") || up.contains("NPUB") || up.contains("NPEB") {
        return Some(("ps3", "Code produit PlayStation 3".to_string()));
    }
    if up.contains("PCSE") || up.contains("PCSB") || up.contains("PCSA") || up.contains("PCSG") {
        return Some(("psvita", "Code produit PlayStation Vita".to_string()));
    }
    if up.contains("ULES") || up.contains("ULUS") || up.contains("UCES") || up.contains("UCUS") || up.contains("ULJM") {
        return Some(("psp", "Code produit PSP".to_string()));
    }
    None
}

/// Detect console locally using extension, product codes, 7z/zip/rar archive inspection, and 128 KB binary header magic bytes.
/// Returns (Option<(system_id, method)>, Vec<DetectionCandidate>, Option<inner_crc32>)
pub fn detect_system_local(
    path: &Path,
    original_filename: &str,
) -> (Option<(&'static str, String)>, Vec<DetectionCandidate>, Option<String>) {
    let mut candidates: Vec<DetectionCandidate> = Vec::new();
    let mut inner_crc32: Option<String> = None;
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
                    None,
                );
            }
        }
    }

    // 2. Product code / TitleID in filename
    if let Some((sys_id, reason)) = detect_system_from_product_codes(original_filename) {
        if let Some(sys) = find_system(sys_id) {
            candidates.push(DetectionCandidate {
                system_id: sys.id.to_string(),
                system_name: sys.name.to_string(),
                confidence: 0.96,
                reason: reason.clone(),
            });
            return (Some((sys.id, reason)), candidates, None);
        }
    }

    // 3. Archive inspection (.zip, .7z, .rar) using `7z l -slt` (fast, zero full extraction)
    if matches!(ext.as_str(), "zip" | "7z" | "rar") {
        let mut entries = inspect_archive_entries(path);
        // Sort largest file first (main ROM / ISO inside archive)
        entries.sort_by(|a, b| b.size.cmp(&a.size));

        // Capture uncompressed CRC32 of the largest inner file for Hasheous lookup!
        if let Some(biggest) = entries.first() {
            inner_crc32 = biggest.crc32.clone();
        }

        // 3a. Check unique extension inside archive
        for entry in entries.iter().take(20) {
            if let Some(inner_ext) = Path::new(&entry.path)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_lowercase())
            {
                for sys in ESDE_SYSTEMS {
                    if sys.unique_extensions.contains(&inner_ext.as_str()) {
                        let reason = format!("Archive ({}) : {}", ext.to_uppercase(), entry.path);
                        candidates.push(DetectionCandidate {
                            system_id: sys.id.to_string(),
                            system_name: sys.name.to_string(),
                            confidence: 0.96,
                            reason: reason.clone(),
                        });
                        return (Some((sys.id, reason)), candidates, entry.crc32.clone().or(inner_crc32));
                    }
                }
            }
            if let Some((sys_id, reason)) = detect_system_from_product_codes(&entry.path) {
                if let Some(sys) = find_system(sys_id) {
                    candidates.push(DetectionCandidate {
                        system_id: sys.id.to_string(),
                        system_name: sys.name.to_string(),
                        confidence: 0.95,
                        reason: format!("{} (dans l'archive)", reason),
                    });
                    return (Some((sys.id, reason)), candidates, entry.crc32.clone().or(inner_crc32));
                }
            }
        }

        // 3b. If archive contains an ambiguous ROM/ISO (.iso, .bin, .img, .rom, .rvz),
        // peek only its first 128 KB in memory to inspect binary headers!
        if let Some(biggest) = entries.first() {
            if let Some(peek) = peek_archive_entry_bytes(path, &biggest.path, 131072) {
                let (byte_match, byte_cands) = detect_system_from_bytes(&peek, biggest.size);
                for c in byte_cands {
                    if !candidates.iter().any(|x| x.system_id == c.system_id) {
                        candidates.push(c);
                    }
                }
                if let Some((sys_id, method)) = byte_match {
                    return (
                        Some((sys_id, format!("{} (dans {})", method, biggest.path))),
                        candidates,
                        biggest.crc32.clone().or(inner_crc32),
                    );
                }
            }
        }
    }

    // 4. Direct binary header inspection on uncompressed file (128 KB)
    if let Ok(mut f) = File::open(path) {
        let file_len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let mut buf = vec![0u8; 131072];
        if let Ok(n) = f.read(&mut buf) {
            let (byte_match, byte_cands) = detect_system_from_bytes(&buf[..n], file_len);
            for c in byte_cands {
                if !candidates.iter().any(|x| x.system_id == c.system_id) {
                    candidates.push(c);
                }
            }
            if let Some((sys_id, method)) = byte_match {
                return (Some((sys_id, method)), candidates, inner_crc32);
            }
        }
        // Check ISO9660 PVD deeper for PS2 BOOT2 if needed
        if f.seek(SeekFrom::Start(0x8000)).is_ok() {
            let mut pvd = vec![0u8; 4096];
            if let Ok(m) = f.read(&mut pvd) {
                if pvd[..m].windows(5).any(|w| w == b"BOOT2") {
                    return (
                        Some(("ps2", "Signature ISO PlayStation 2 (PVD)".to_string())),
                        vec![DetectionCandidate {
                            system_id: "ps2".into(),
                            system_name: "Sony PlayStation 2".into(),
                            confidence: 0.95,
                            reason: "BOOT2 détecté dans l'ISO".into(),
                        }],
                        inner_crc32,
                    );
                }
            }
        }
    }

    // 5. Ambiguous extension candidates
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

    (None, candidates, inner_crc32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_inspect_archive_checked_valid_corrupt_truncated_empty() {
        let base = std::env::temp_dir().join(format!("romvault_test_arch_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();

        // 1. Valid ZIP created via zip crate
        let valid_zip = base.join("valid.zip");
        {
            let f = std::fs::File::create(&valid_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zw.start_file("mario.nes", opts).unwrap();
            let mut payload = b"NES\x1a".to_vec();
            payload.extend_from_slice(&vec![0xAB; 256]);
            zw.write_all(&payload).unwrap();
            zw.finish().unwrap();
        }
        let entries = inspect_archive_checked(&valid_zip).expect("valid zip should pass");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "mario.nes");
        assert_eq!(entries[0].size, 260);
        assert!(entries[0].crc32.is_some());

        // 2. Truncated ZIP (cut in half)
        let truncated_zip = base.join("truncated.zip");
        let full_bytes = std::fs::read(&valid_zip).unwrap();
        std::fs::write(&truncated_zip, &full_bytes[..full_bytes.len() / 2]).unwrap();
        let trunc_err = inspect_archive_checked(&truncated_zip)
            .expect_err("truncated zip must fail integrity check");
        assert!(
            trunc_err.to_lowercase().contains("tronqu")
                || trunc_err.to_lowercase().contains("corromp")
                || trunc_err.to_lowercase().contains("incompl"),
            "unexpected truncated error: {}",
            trunc_err
        );

        // 3. Corrupt / non-archive .zip and .7z
        let corrupt_zip = base.join("corrupt.zip");
        std::fs::write(&corrupt_zip, b"not a zip archive at all 1234567890").unwrap();
        assert!(inspect_archive_checked(&corrupt_zip).is_err());

        let corrupt_7z = base.join("corrupt.7z");
        std::fs::write(&corrupt_7z, b"7z\xbc\xaf\x27\x1cCORRUPTED_HEADER_BYTES").unwrap();
        assert!(inspect_archive_checked(&corrupt_7z).is_err());

        // 4. Empty ZIP (0 files inside)
        let empty_zip = base.join("empty.zip");
        {
            let f = std::fs::File::create(&empty_zip).unwrap();
            let zw = zip::ZipWriter::new(f);
            zw.finish().unwrap();
        }
        let empty_err =
            inspect_archive_checked(&empty_zip).expect_err("empty zip must be rejected");
        assert!(empty_err.to_lowercase().contains("vide"), "got: {}", empty_err);

        // 5. Zero-byte file
        let zero_zip = base.join("zero.zip");
        std::fs::write(&zero_zip, b"").unwrap();
        assert!(inspect_archive_checked(&zero_zip).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_all_46_systems_have_explicit_compression_policy() {
        assert_eq!(ESDE_SYSTEMS.len(), 46, "Expected 46 ES-DE systems");

        let mut chd_cd = 0;
        let mut chd_dvd = 0;
        let mut rvz = 0;
        let mut zip_ultra = 0;
        let mut sevenzip_max = 0;
        let mut switch_nsz = 0;
        let mut skip = 0;

        for sys in ESDE_SYSTEMS {
            let policy = compression_policy_for_system(sys.id)
                .unwrap_or_else(|| panic!("Missing compression policy for system '{}'", sys.id));
            assert_eq!(policy.system_id, sys.id);
            match policy.strategy {
                CompressionStrategy::ChdCd => chd_cd += 1,
                CompressionStrategy::ChdDvd => chd_dvd += 1,
                CompressionStrategy::Rvz => rvz += 1,
                CompressionStrategy::ZipUltra => zip_ultra += 1,
                CompressionStrategy::SevenZipMax => sevenzip_max += 1,
                CompressionStrategy::SwitchNszOr7z => switch_nsz += 1,
                CompressionStrategy::Skip => skip += 1,
            }
            // unique_extensions must never contain generic archive formats
            assert!(
                !sys.unique_extensions.contains(&"zip") && !sys.unique_extensions.contains(&"7z"),
                "System '{}' must not have zip/7z in unique_extensions",
                sys.id
            );
        }

        assert_eq!(chd_cd, 5);
        assert_eq!(chd_dvd, 2);
        assert_eq!(rvz, 2);
        assert_eq!(zip_ultra, 29);
        assert_eq!(sevenzip_max, 6);
        assert_eq!(switch_nsz, 1);
        assert_eq!(skip, 1);
        assert_eq!(
            chd_cd + chd_dvd + rvz + zip_ultra + sevenzip_max + switch_nsz + skip,
            46
        );

        // Verify modern & optical consoles accept zip and 7z in extensions
        for id in [
            "wiiu", "n3ds", "ps3", "psvita", "xbox", "xbox360", "gc", "wii", "segacd", "saturn",
            "dreamcast", "psx", "ps2", "psp", "pcenginecd",
        ] {
            let sys = find_system(id).unwrap();
            assert!(sys.extensions.contains(&"7z"), "{} should include 7z", id);
            assert!(sys.extensions.contains(&"zip"), "{} should include zip", id);
        }
    }
}
