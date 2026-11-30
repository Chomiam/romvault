use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct RegionLangInfo {
    pub region: Option<String>,    // e.g. "EU", "FR", "US", "JP", "WORLD", "EU,US"
    pub languages: Option<String>, // e.g. "EN,FR,DE,ES,IT"
}

fn push_unique(vec: &mut Vec<String>, val: &str) {
    if !vec.iter().any(|x| x == val) {
        vec.push(val.to_string());
    }
}

/// Parse region and language tags from No-Intro / Redump / Scene filenames,
/// e.g. `Mario Smash Football (Europe) (En,Fr,De,Es,It).rvz` or `Animal Crossing Eur NSP`.
pub fn detect_from_filename(filename: &str) -> RegionLangInfo {
    let mut regions: Vec<String> = Vec::new();
    let mut langs: Vec<String> = Vec::new();

    // 1. Inspect parenthesized and bracketed groups first (highest precision)
    for segment in filename.split(&['(', ')', '[', ']'][..]) {
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_lowercase();

        // Multi-language shorthand like M5, Multi5, M6
        if lower == "m5" || lower == "multi5" || lower == "multi-5" {
            for l in ["EN", "FR", "DE", "ES", "IT"] {
                push_unique(&mut langs, l);
            }
            continue;
        }
        if lower == "m6" || lower == "multi6" || lower == "multi-6" {
            for l in ["EN", "FR", "DE", "ES", "IT", "NL"] {
                push_unique(&mut langs, l);
            }
            continue;
        }
        if lower == "m3" || lower == "multi3" {
            for l in ["EN", "FR", "DE"] {
                push_unique(&mut langs, l);
            }
            continue;
        }

        // Comma-separated tokens inside (...) e.g. "En,Fr,De,Es,It" or "USA, Europe"
        let parts: Vec<&str> = trimmed.split(',').map(|p| p.trim()).collect();

        // Check if this group is a language list (e.g. En,Fr,De,Es,It)
        let mut group_langs = Vec::new();
        let mut all_lang_tokens = !parts.is_empty();
        for p in &parts {
            let pl = p.to_lowercase();
            let code = match pl.as_str() {
                "en" | "en-us" | "en-gb" => Some("EN"),
                "fr" | "fr-fr" | "fr-ca" => Some("FR"),
                "de" => Some("DE"),
                "es" | "es-es" | "es-xl" => Some("ES"),
                "it" => Some("IT"),
                "nl" => Some("NL"),
                "pt" | "pt-br" => Some("PT"),
                "ja" | "jp" if parts.len() > 1 => Some("JA"),
                "ko" => Some("KO"),
                "zh" | "zh-hans" | "zh-hant" => Some("ZH"),
                "ru" => Some("RU"),
                "sv" => Some("SV"),
                "no" => Some("NO"),
                "da" => Some("DA"),
                "fi" => Some("FI"),
                "pl" => Some("PL"),
                _ => None,
            };
            if let Some(c) = code {
                group_langs.push(c);
            } else {
                all_lang_tokens = false;
            }
        }
        if all_lang_tokens && !group_langs.is_empty() {
            // Single "(Fr)" or "(En)" is also unambiguous as language/region
            for c in group_langs {
                push_unique(&mut langs, c);
            }
            if parts.len() == 1 && parts[0].eq_ignore_ascii_case("fr") {
                push_unique(&mut regions, "FR");
            }
            continue;
        }

        // Region group check
        for p in &parts {
            match p.to_lowercase().as_str() {
                "europe" | "eur" | "eu" | "pal" => push_unique(&mut regions, "EU"),
                "france" | "fra" => push_unique(&mut regions, "FR"),
                "usa" | "us" | "u" | "ntsc-u" => push_unique(&mut regions, "US"),
                "japan" | "jpn" | "jp" | "j" | "ntsc-j" => push_unique(&mut regions, "JP"),
                "world" | "w" => push_unique(&mut regions, "WORLD"),
                "germany" | "ger" | "deu" => push_unique(&mut regions, "DE"),
                "spain" | "spa" | "esp" => push_unique(&mut regions, "ES"),
                "italy" | "ita" => push_unique(&mut regions, "IT"),
                "uk" | "united kingdom" | "gb" => push_unique(&mut regions, "GB"),
                "australia" | "aus" => push_unique(&mut regions, "AU"),
                "korea" | "kor" => push_unique(&mut regions, "KR"),
                "china" | "chn" => push_unique(&mut regions, "CN"),
                "brazil" | "bra" => push_unique(&mut regions, "BR"),
                "canada" | "can" => push_unique(&mut regions, "CA"),
                _ => {}
            }
        }
    }

    // 2. Fallback: loose scene tokens in filename (e.g. "Animal Crossing v0 Eur NSP", "Game USA", "SLES-12345")
    if regions.is_empty() {
        let lower = filename.to_lowercase();
        if lower.contains("sles") || lower.contains("sces") || lower.contains("ules") || lower.contains("bles") {
            push_unique(&mut regions, "EU");
        } else if lower.contains("slus") || lower.contains("scus") || lower.contains("ulus") || lower.contains("blus") {
            push_unique(&mut regions, "US");
        } else if lower.contains("slps") || lower.contains("slpm") || lower.contains("scps") || lower.contains("bljs") {
            push_unique(&mut regions, "JP");
        } else {
            for tok in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
                match tok {
                    "eur" | "europe" | "pal" => push_unique(&mut regions, "EU"),
                    "usa" => push_unique(&mut regions, "US"),
                    "jpn" | "japan" => push_unique(&mut regions, "JP"),
                    "fra" | "france" => push_unique(&mut regions, "FR"),
                    _ => {}
                }
            }
        }
    }

    // 3. Infer default language from region if no explicit language list was found
    if langs.is_empty() {
        for r in &regions {
            match r.as_str() {
                "FR" => push_unique(&mut langs, "FR"),
                "US" | "GB" | "AU" => push_unique(&mut langs, "EN"),
                "JP" => push_unique(&mut langs, "JA"),
                "DE" => push_unique(&mut langs, "DE"),
                "ES" => push_unique(&mut langs, "ES"),
                "IT" => push_unique(&mut langs, "IT"),
                "KR" => push_unique(&mut langs, "KO"),
                "CN" => push_unique(&mut langs, "ZH"),
                "BR" => push_unique(&mut langs, "PT"),
                _ => {}
            }
        }
    }

    RegionLangInfo {
        region: if regions.is_empty() {
            None
        } else {
            Some(regions.join(","))
        },
        languages: if langs.is_empty() {
            None
        } else {
            Some(langs.join(","))
        },
    }
}

/// Inspect binary ROM header for region code when filename has no region tag.
pub fn detect_region_from_binary(system_id: &str, path: &Path) -> Option<String> {
    if !path.exists() || !path.is_file() {
        return None;
    }
    let mut f = File::open(path).ok()?;
    let mut buf = vec![0u8; 65536];
    let n = f.read(&mut buf).ok()?;
    let s = &buf[..n];

    let map_nintendo_char = |ch: u8| -> Option<&'static str> {
        match ch as char {
            'E' => Some("US"),
            'P' | 'X' | 'Y' | 'Z' | 'V' => Some("EU"),
            'F' => Some("FR"),
            'D' => Some("DE"),
            'S' => Some("ES"),
            'I' => Some("IT"),
            'J' => Some("JP"),
            'K' => Some("KR"),
            'U' => Some("AU"),
            'A' => Some("WORLD"),
            _ => None,
        }
    };

    match system_id {
        // GameCube & Wii ISO: 4th byte (0x03) of Disc ID is region code
        "gc" | "wii" if s.len() >= 0x20 => {
            if &s[0x1C..0x20] == [0xC2, 0x33, 0x9F, 0x3D]
                || &s[0x18..0x1C] == [0x5D, 0x1C, 0x9E, 0xA3]
            {
                return map_nintendo_char(s[3]).map(|r| r.to_string());
            }
            None
        }
        // GBA: 0xAF is 4th char of game code
        "gba" if s.len() >= 0xB4 => map_nintendo_char(s[0xAF]).map(|r| r.to_string()),
        // NDS: 0x0F is 4th char of game code
        "nds" if s.len() >= 0x14 => map_nintendo_char(s[0x0F]).map(|r| r.to_string()),
        // N64: 0x3E (big-endian .z64) or 0x3F (byte-swapped .v64)
        "n64" if s.len() >= 0x40 => {
            let code = if &s[0..4] == [0x80, 0x37, 0x12, 0x40] {
                s[0x3E]
            } else if &s[0..4] == [0x37, 0x80, 0x40, 0x12] {
                s[0x3F]
            } else {
                s[0x3D]
            };
            map_nintendo_char(code).map(|r| r.to_string())
        }
        // SNES: country byte at 0x7FD9 (LoROM) or 0xFFD9 (HiROM)
        "snes" if s.len() >= 0x8000 => {
            let off = if s.len() % 1024 == 512 { 512 } else { 0 };
            let country = s[off + 0x7FD9];
            match country {
                0x00 => Some("JP".to_string()),
                0x01 => Some("US".to_string()),
                0x02 => Some("EU".to_string()),
                0x06 => Some("FR".to_string()),
                0x07 => Some("NL".to_string()),
                0x08 => Some("ES".to_string()),
                0x09 => Some("DE".to_string()),
                0x0A => Some("IT".to_string()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Combined detection: filename tags first, then binary header fallback.
pub fn detect_region_and_languages(system_id: &str, filename: &str, path: Option<&Path>) -> RegionLangInfo {
    let mut info = detect_from_filename(filename);

    if info.region.is_none() {
        if let Some(p) = path {
            if let Some(bin_reg) = detect_region_from_binary(system_id, p) {
                info.region = Some(bin_reg.clone());
                if info.languages.is_none() {
                    info.languages = match bin_reg.as_str() {
                        "FR" => Some("FR".to_string()),
                        "US" | "AU" => Some("EN".to_string()),
                        "JP" => Some("JA".to_string()),
                        "DE" => Some("DE".to_string()),
                        "ES" => Some("ES".to_string()),
                        "IT" => Some("IT".to_string()),
                        _ => None,
                    };
                }
            }
        }
    }

    // Modern Nintendo Switch retail games are region-free / multi-language by default if unspecified
    if info.region.is_none() && system_id == "switch" {
        info.region = Some("WORLD".to_string());
    }

    info
}
