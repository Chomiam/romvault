use rusqlite::params;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::systems::{clean_title_from_filename, inspect_archive_entries, peek_archive_entry_bytes};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentKind {
    Base,
    Update,
    Dlc,
}

impl ContentKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ContentKind::Base => "base",
            ContentKind::Update => "update",
            ContentKind::Dlc => "dlc",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ContentClassification {
    pub kind: ContentKind,
    pub title_id: Option<String>,
    pub base_title_id: Option<String>,
    pub version: Option<String>,
    pub clean_base_title: String,
    pub extra_label: String,
}

/// Fold common Latin accents, strip Unicode combining diacritics (NFD), and normalize trademark symbols.
pub fn fold_accents_and_symbols(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        // Skip Unicode combining diacritical marks (fixes NFD "Poke\u{0301}mon" -> "Pokemon")
        if ('\u{0300}'..='\u{036F}').contains(&ch) {
            continue;
        }
        match ch {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => out.push('a'),
            'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => out.push('i'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' => out.push('o'),
            'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => out.push('u'),
            'ç' | 'Ç' => out.push('c'),
            'ñ' | 'Ñ' => out.push('n'),
            'ý' | 'ÿ' | 'Ý' | 'Ÿ' => out.push('y'),
            'œ' | 'Œ' => out.push_str("oe"),
            'æ' | 'Æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            '™' | '®' | '©' | '\u{A789}' => out.push(' '), // modifier letter colon ꞉
            _ => out.push(ch),
        }
    }
    out
}

/// Extract a 16-hex Nintendo Switch / Wii U / 3DS TitleID from a filename (e.g. `[0100F2C0115B6800]`).
fn extract_16hex_title_id(filename: &str) -> Option<String> {
    let bytes = filename.as_bytes();
    let mut i = 0;
    while i + 16 <= bytes.len() {
        let slice = &bytes[i..i + 16];
        let all_hex = slice.iter().all(|b| b.is_ascii_hexdigit());
        if all_hex {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_hexdigit();
            let next_ok = i + 16 == bytes.len() || !bytes[i + 16].is_ascii_hexdigit();
            if prev_ok && next_ok {
                let tid = std::str::from_utf8(slice).ok()?.to_uppercase();
                // Switch (0100...), Wii U (000500...), 3DS (000400...)
                if tid.starts_with("0100")
                    || tid.starts_with("000500")
                    || tid.starts_with("000400")
                {
                    return Some(tid);
                }
            }
        }
        i += 1;
    }
    None
}

/// Parse a Nintendo Switch PFS0 (`.nsp` / `.nsz`) header to extract the 16-hex TitleID
/// from its `.tik` / `.cert` entry names (e.g. `0100abf0089690010000000000000000.tik`).
pub fn extract_switch_title_id_from_pfs0_bytes(data: &[u8]) -> Option<String> {
    if data.len() < 16 || &data[0..4] != b"PFS0" {
        return None;
    }
    let file_count = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let str_table_size = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
    if file_count == 0 || file_count > 512 || str_table_size == 0 {
        return None;
    }
    let str_table_start = 16usize.checked_add(file_count.checked_mul(24)?)?;
    if str_table_start >= data.len() {
        return None;
    }
    let str_table_end = str_table_start.saturating_add(str_table_size).min(data.len());
    let str_table = &data[str_table_start..str_table_end];

    for raw_name in str_table.split(|&b| b == 0) {
        let Ok(name) = std::str::from_utf8(raw_name) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if (lower.ends_with(".tik") || lower.ends_with(".cert"))
            && lower.len() >= 16
            && lower.is_char_boundary(16)
        {
            let prefix = &lower[0..16];
            if prefix.starts_with("0100") && prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(prefix.to_uppercase());
            }
        }
    }
    None
}

/// Extract a Nintendo Switch TitleID from a `.nsp`/`.nsz` file on disk or inside a `.7z`/`.zip`/`.rar` archive.
pub fn extract_switch_title_id_from_file(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "nsp" | "nsz" => {
            let mut f = File::open(path).ok()?;
            let mut buf = vec![0u8; 8192];
            let n = f.read(&mut buf).ok()?;
            extract_switch_title_id_from_pfs0_bytes(&buf[..n])
        }
        "7z" | "zip" | "rar" => {
            let entries = inspect_archive_entries(path);
            // First check if an inner filename already carries a Switch TitleID
            for entry in &entries {
                if let Some(tid) = extract_16hex_title_id(&entry.path) {
                    if tid.starts_with("0100") {
                        return Some(tid);
                    }
                }
            }
            // Otherwise peek the first 8 KB of the first .nsp / .nsz entry inside the archive
            for entry in &entries {
                let lower = entry.path.to_ascii_lowercase();
                if lower.ends_with(".nsp") || lower.ends_with(".nsz") {
                    if let Some(peek) = peek_archive_entry_bytes(path, &entry.path, 8192) {
                        if let Some(tid) = extract_switch_title_id_from_pfs0_bytes(&peek) {
                            return Some(tid);
                        }
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Extract version token like `[v65536]`, `v1.2.0`, `Update 1.04`, `TU3`
fn extract_version(filename: &str) -> Option<String> {
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    let lower = stem.to_lowercase();
    // Look for [v12345] or [v1.2.3]
    for part in stem.split(&['[', ']', '(', ')'][..]) {
        let trimmed = part.trim();
        let tl = trimmed.to_lowercase();
        if let Some(rest) = tl.strip_prefix('v') {
            if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '.') {
                return Some(trimmed.to_string());
            }
        }
        if tl.starts_with("update ") || tl.starts_with("upd ") || tl.starts_with("patch ") {
            return Some(trimmed.to_string());
        }
    }

    // Fallback: scan tokens like v1.2.0 (on extension-stripped stem so "v1.3.2.7z" -> "v1.3.2")
    for token in lower.split(|c: char| !c.is_ascii_alphanumeric() && c != '.') {
        let trimmed = token.trim_end_matches('.');
        if let Some(rest) = trimmed.strip_prefix('v') {
            if rest.contains('.') && rest.chars().all(|c| c.is_ascii_digit() || c == '.') {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Strip update/DLC suffixes from a cleaned game title so it matches the base game title.
/// Finds the EARLIEST matching extra marker (not the first one in array order), so e.g.
/// `"Pokemon Sword Expansion Pass DLC 002"` strips `" Expansion Pass DLC 002"` -> `"Pokemon Sword"`.
pub fn strip_extra_markers(title: &str) -> String {
    let patterns = [
        " + expansion pass",
        " - expansion pass",
        " expansion pass",
        " + season pass",
        " - season pass",
        " season pass",
        " - pass d'extension",
        " pass d'extension",
        " - pass extension",
        " pass extension",
        " - title update",
        " title update",
        " - update",
        " update",
        " - upd",
        " upd",
        " - dlc",
        " dlc",
        " - patch",
        " patch",
        " - add-on",
        " add-on",
        " - addon",
        " addon",
    ];

    let mut earliest: Option<usize> = None;

    for (pos, _) in title.char_indices() {
        if pos < 3 {
            continue;
        }
        let rest = &title[pos..];
        for pat in patterns {
            let pat_len = pat.len();
            if rest.len() >= pat_len
                && rest.is_char_boundary(pat_len)
                && rest[..pat_len].eq_ignore_ascii_case(pat)
            {
                // Avoid slicing in the middle of a word (e.g. "updated", "patching"),
                // while still allowing digits/punctuation after marker (e.g. "DLC1", "DLC 001", "Upd v1.3.2").
                let next_ok = rest[pat_len..]
                    .chars()
                    .next()
                    .map(|c| !c.is_ascii_alphabetic())
                    .unwrap_or(true);
                if next_ok {
                    earliest = Some(match earliest {
                        Some(prev) => prev.min(pos),
                        None => pos,
                    });
                }
            }
        }
    }

    let mut s = match earliest {
        Some(idx) => title[..idx].trim().to_string(),
        None => title.trim().to_string(),
    };

    // Strip trailing dotted version tokens like "v1.3.2" / "v2.0.0" left over in scene titles
    loop {
        let trimmed = s.trim_end_matches(&['-', '_', ':', ' '][..]).trim();
        if let Some(last_space) = trimmed.rfind(' ') {
            let last_tok = &trimmed[last_space + 1..];
            let tl = last_tok.to_ascii_lowercase();
            let is_version_tok = tl
                .strip_prefix('v')
                .map(|r| {
                    (r.contains('.') && r.chars().all(|c| c.is_ascii_digit() || c == '.'))
                        || (r.len() >= 4 && r.chars().all(|c| c.is_ascii_digit()))
                })
                .unwrap_or(false);
            if is_version_tok && last_space >= 3 {
                s = trimmed[..last_space].trim().to_string();
                continue;
            }
        }
        s = trimmed.to_string();
        break;
    }

    s.trim_end_matches(&['-', '_', ':', ' '][..]).trim().to_string()
}

pub fn normalize_for_matching(s: &str) -> String {
    let replaced = fold_accents_and_symbols(s);

    let noise = [
        "nsp", "xci", "nsz", "xcz", "eur", "usa", "jpn", "jap", "world", "fr", "en", "clc", "v0",
        "upd", "update", "dlc", "app", "base", "game",
    ];

    replaced
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .filter(|tok| !noise.contains(tok))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Compute the Switch base game TitleID from any Switch TitleID (Base, Update, or DLC).
/// On Nintendo Switch, Base ends with `000` (even 13th hex digit), Update ends with `800` (same 13th hex digit),
/// and DLCs increment the 13th hex digit by +1 (odd) with suffix `001`..`FFF`.
fn switch_base_title_id(tid: &str) -> String {
    let bytes = tid.as_bytes();
    if bytes.len() == 16 && tid.is_ascii() {
        if let Some(d12) = (bytes[12] as char).to_digit(16) {
            let base_nibble = d12 & 0xE; // clear LSB: 7->6, 5->4, 1->0, etc.
            return format!("{}{:X}000", &tid[0..12], base_nibble);
        }
    }
    let prefix: String = tid.chars().take(13).collect();
    format!("{}000", prefix)
}

fn compute_clean_title_and_label(
    kind: &ContentKind,
    raw_clean: &str,
    version: Option<&str>,
    tid: Option<&str>,
) -> (String, String) {
    let clean_base_title = if *kind == ContentKind::Base {
        raw_clean.to_string()
    } else {
        let stripped = strip_extra_markers(raw_clean);
        if stripped.is_empty() {
            raw_clean.to_string()
        } else {
            stripped
        }
    };

    let extra_label = match kind {
        ContentKind::Base => clean_base_title.clone(),
        ContentKind::Update => match version {
            Some(v) => format!("Mise à jour {}", v),
            None => format!("Mise à jour ({})", raw_clean),
        },
        ContentKind::Dlc => {
            if raw_clean.len() > clean_base_title.len() + 2
                && raw_clean.is_char_boundary(clean_base_title.len())
            {
                let tail = raw_clean[clean_base_title.len()..]
                    .trim_start_matches(&['-', '_', ':', '+', ' '][..])
                    .trim();
                if !tail.is_empty() {
                    tail.to_string()
                } else {
                    "DLC".to_string()
                }
            } else if let Some(id) = tid {
                let tail: String = id
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                format!("DLC [{}]", tail)
            } else {
                "DLC".to_string()
            }
        }
    };

    (clean_base_title, extra_label)
}

/// Recompute `clean_base_title` and `extra_label` when an external signal (like `_updates`/`_dlc` folder)
/// overrides `ContentKind::Base` into `Update` or `Dlc`.
pub fn apply_forced_kind(
    class: &mut ContentClassification,
    forced_kind: ContentKind,
    filename: &str,
) {
    class.kind = forced_kind;
    let raw_clean = clean_title_from_filename(filename);
    let (clean_base_title, extra_label) = compute_clean_title_and_label(
        &class.kind,
        &raw_clean,
        class.version.as_deref(),
        class.title_id.as_deref(),
    );
    class.clean_base_title = clean_base_title;
    class.extra_label = extra_label;
}

/// Classify a ROM file into Base Game, Update, or DLC, extracting TitleID & version when present.
pub fn classify_rom_content(system_id: &str, filename: &str) -> ContentClassification {
    classify_rom_content_with_path(system_id, filename, None)
}

/// Classify a ROM file into Base Game, Update, or DLC, optionally inspecting the binary file
/// (e.g. Switch `.nsp` PFS0 header, raw or inside `.7z`/`.zip`) when the filename lacks a TitleID.
pub fn classify_rom_content_with_path(
    system_id: &str,
    filename: &str,
    path: Option<&Path>,
) -> ContentClassification {
    let lower = filename.to_lowercase();
    let tid = extract_16hex_title_id(filename).or_else(|| {
        if system_id == "switch" {
            path.and_then(extract_switch_title_id_from_file)
        } else {
            None
        }
    });
    let version = extract_version(filename);
    let raw_clean = clean_title_from_filename(filename);

    let mut kind = ContentKind::Base;
    let mut base_title_id: Option<String> = None;
    let mut explicit_base_tid = false;

    // 1. Nintendo Switch / Wii U / 3DS TitleID rules (most reliable!)
    if let Some(ref id) = tid {
        if id.starts_with("0100") && id.len() == 16 {
            let suffix = &id[13..16];
            let d12 = (id.as_bytes()[12] as char).to_digit(16).unwrap_or(0);
            if suffix == "000" && (d12 & 1) == 0 {
                kind = ContentKind::Base;
                base_title_id = Some(id.clone());
                explicit_base_tid = true;
            } else if suffix == "800" && (d12 & 1) == 0 {
                kind = ContentKind::Update;
                base_title_id = Some(switch_base_title_id(id));
            } else {
                kind = ContentKind::Dlc;
                base_title_id = Some(switch_base_title_id(id));
            }
        } else if id.starts_with("0005000E") || id.starts_with("0004000E") {
            // Wii U (0005000E) or 3DS (0004000E) Update
            kind = ContentKind::Update;
            base_title_id = Some(format!("{}00{}", &id[0..6], &id[8..16]));
        } else if id.starts_with("0005000C") || id.starts_with("0004008C") {
            // Wii U (0005000C) or 3DS (0004008C) DLC
            kind = ContentKind::Dlc;
            base_title_id = Some(format!("{}00{}", &id[0..6], &id[8..16]));
        } else if id.starts_with("00050000") || id.starts_with("00040000") {
            kind = ContentKind::Base;
            base_title_id = Some(id.clone());
            explicit_base_tid = true;
        }
    }

    // 2. Filename tag heuristics (works for Switch without TitleID, PS3, PS Vita, Wii U, 3DS, Xbox 360, PSP...)
    if kind == ContentKind::Base {
        let stem_lower = Path::new(&lower)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&lower);

        let is_explicit_base_marker = lower.contains("(base game)")
            || lower.contains("[base]")
            || lower.contains("[app]")
            || lower.contains("(base)");

        let has_strict_dlc_tag = lower.contains("[dlc]")
            || lower.contains("[dlc ")
            || lower.contains("[dlc1")
            || lower.contains("[dlc2")
            || lower.contains("(dlc)")
            || lower.contains("(dlc ")
            || lower.contains(" dlc ")
            || lower.contains("_dlc_")
            || lower.contains("-dlc-")
            || stem_lower.ends_with(" dlc")
            || stem_lower.ends_with("_dlc")
            || stem_lower.ends_with("-dlc")
            || lower.contains("[add-on]")
            || lower.contains("(add-on)");

        let has_soft_dlc_tag = !explicit_base_tid
            && !is_explicit_base_marker
            && (lower.contains("season pass")
                || lower.contains("expansion pass")
                || lower.contains("pass d'extension")
                || lower.contains("pass extension"));

        let has_update_tag = lower.contains("[upd]")
            || lower.contains("[upd ")
            || lower.contains("(upd)")
            || lower.contains("(upd ")
            || lower.contains("[update]")
            || lower.contains("[update ")
            || lower.contains("(update)")
            || lower.contains("(update ")
            || lower.contains(" upd ")
            || lower.contains("_upd_")
            || lower.contains("-upd-")
            || stem_lower.ends_with(" upd")
            || stem_lower.ends_with("_upd")
            || lower.contains(" update ")
            || lower.contains("_update_")
            || lower.contains("-update-")
            || stem_lower.ends_with(" update")
            || stem_lower.ends_with("_update")
            || lower.contains("title update")
            || lower.contains("[patch]")
            || lower.contains("[patch ")
            || lower.contains("(patch)")
            || lower.contains("(patch ");

        // Switch non-zero version tag e.g. [v65536], [v131072] indicates an update
        let switch_nonzero_v = system_id == "switch"
            && version.as_deref().map_or(false, |v| {
                v.strip_prefix('v')
                    .or_else(|| v.strip_prefix('V'))
                    .and_then(|n| n.parse::<u64>().ok())
                    .map(|num| num > 0)
                    .unwrap_or(false)
            });

        if has_strict_dlc_tag || has_soft_dlc_tag {
            kind = ContentKind::Dlc;
        } else if has_update_tag || switch_nonzero_v {
            kind = ContentKind::Update;
        }
    }

    let (clean_base_title, extra_label) =
        compute_clean_title_and_label(&kind, &raw_clean, version.as_deref(), tid.as_deref());

    ContentClassification {
        kind,
        title_id: tid,
        base_title_id,
        version,
        clean_base_title,
        extra_label,
    }
}

/// Returns true if `shorter` matches `longer` on a whole-word boundary prefix.
fn is_word_prefix(longer: &str, shorter: &str) -> bool {
    if shorter.is_empty() || longer.len() < shorter.len() {
        return false;
    }
    longer == shorter
        || (longer.starts_with(shorter) && longer.as_bytes().get(shorter.len()) == Some(&b' '))
}

/// Build all normalized matching keys for a `games` row (using both scraped `title` and original `filename`).
fn candidate_match_keys(title: &str, filename: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let mut push = |raw: &str| {
        let norm = normalize_for_matching(raw);
        if norm.len() >= 3 && !keys.iter().any(|k| k == &norm) {
            keys.push(norm);
        }
    };

    push(title);
    push(&strip_extra_markers(title));

    // Handle bundle titles like "Pokémon Sword + Pokémon Sword Expansion Pass"
    if let Some((before_plus, _)) = title.split_once(" + ") {
        push(before_plus);
        push(&strip_extra_markers(before_plus));
    }

    // Also match against original ROM filename (survives FR/EN ScreenScraper renaming like "Pokémon Épée" vs "Pokemon Sword.7z")
    let clean_fname_raw = filename
        .replace("(Jeu de base non importé)", "")
        .trim()
        .to_string();
    let clean_fname = clean_title_from_filename(&clean_fname_raw);
    push(&clean_fname);
    push(&strip_extra_markers(&clean_fname));

    keys
}

/// Check if a target base title (already stripped or raw) matches a candidate game's title/filename.
fn titles_match(target_norm: &str, cand_title: &str, cand_filename: &str, allow_prefix: bool) -> bool {
    if target_norm.len() < 3 {
        return false;
    }
    let keys = candidate_match_keys(cand_title, cand_filename);
    if keys.iter().any(|k| k == target_norm) {
        return true;
    }
    if allow_prefix && target_norm.len() >= 6 {
        return keys
            .iter()
            .any(|k| k.len() >= 6 && (is_word_prefix(k, target_norm) || is_word_prefix(target_norm, k)));
    }
    false
}

/// Find an existing base game in SQLite for the same console by TitleID (exact or 12-char Switch prefix)
/// or by normalized title/filename match. Always prefers real games over `pending://` shells.
pub fn find_matching_base_game(
    conn: &rusqlite::Connection,
    system_id: &str,
    base_title_id: Option<&str>,
    clean_base_title: &str,
) -> Option<(i64, String)> {
    // 1. Exact TitleID match (prefer real games over pending:// shells)
    if let Some(btid) = base_title_id {
        if let Ok(found) = conn.query_row(
            "SELECT id, title FROM games
             WHERE system_id = ?1 AND UPPER(title_id) = UPPER(?2)
             ORDER BY CASE WHEN file_path LIKE 'pending://%' THEN 1 ELSE 0 END, id ASC
             LIMIT 1",
            params![system_id, btid],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        ) {
            return Some(found);
        }

        // 2. Switch 12-char TitleID prefix match (covers DLCs with incremented 13th hex digit)
        if btid.len() == 16 && btid.is_ascii() && btid.starts_with("0100") {
            let prefix = format!("{}%", &btid[0..12]);
            if let Ok(found) = conn.query_row(
                "SELECT id, title FROM games
                 WHERE system_id = ?1 AND UPPER(title_id) LIKE UPPER(?2)
                 ORDER BY CASE WHEN file_path LIKE 'pending://%' THEN 1 ELSE 0 END, id ASC
                 LIMIT 1",
                params![system_id, prefix],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            ) {
                return Some(found);
            }
        }
    }

    // 3. Normalized title & filename match inside same console (real games ordered first)
    let stripped_target = strip_extra_markers(clean_base_title);
    let target_norm = normalize_for_matching(if stripped_target.len() >= 3 {
        &stripped_target
    } else {
        clean_base_title
    });
    if target_norm.len() < 3 {
        return None;
    }

    let mut stmt = conn
        .prepare(
            "SELECT id, title, filename FROM games
             WHERE system_id = ?1
             ORDER BY CASE WHEN file_path LIKE 'pending://%' THEN 1 ELSE 0 END, id ASC",
        )
        .ok()?;
    let rows: Vec<(i64, String, String)> = stmt
        .query_map(params![system_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .ok()?
        .filter_map(|x| x.ok())
        .collect();

    // Pass 3a: Exact normalized match (against title, bundle base title, or original filename)
    if let Some((id, title, _)) = rows
        .iter()
        .find(|(_, t, f)| titles_match(&target_norm, t, f, false))
    {
        return Some((*id, title.clone()));
    }

    // Pass 3b: Word-boundary prefix match for long titles
    if target_norm.len() >= 6 {
        if let Some((id, title, _)) = rows
            .iter()
            .find(|(_, t, f)| titles_match(&target_norm, t, f, true))
        {
            return Some((*id, title.clone()));
        }
    }

    None
}

fn title_ids_match(system_id: &str, a: Option<&str>, b: Option<&str>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return false;
    };
    let au = a.to_ascii_uppercase();
    let bu = b.to_ascii_uppercase();
    if au == bu {
        return true;
    }
    system_id == "switch"
        && au.len() == 16
        && bu.len() == 16
        && au.starts_with("0100")
        && bu.starts_with("0100")
        && switch_base_title_id(&au) == switch_base_title_id(&bu)
}

fn remove_game_cached_media(conn: &rusqlite::Connection, game_id: i64, media_dir: Option<&Path>) {
    let Some(mdir) = media_dir else {
        return;
    };
    let urls: Option<(Option<String>, Option<String>, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT box_art_url, screenshot_url, fanart_url, wheel_url FROM games WHERE id = ?1",
            params![game_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok();
    if let Some((b, s, f, w)) = urls {
        for url in [b, s, f, w].into_iter().flatten() {
            let clean = url.split('?').next().unwrap_or(&url);
            if let Some(rel) = clean.strip_prefix("/media/") {
                let _ = std::fs::remove_file(mdir.join(rel));
            }
        }
    }
}

/// Merge all matching `pending://` shells (and their attached `game_extras`) into `target_game_id`.
/// Returns the number of consolidated shells deleted.
pub fn consolidate_pending_shells_for_game(
    conn: &rusqlite::Connection,
    system_id: &str,
    target_game_id: i64,
    target_title_id: Option<&str>,
    target_title: &str,
    target_filename: &str,
    media_dir: Option<&Path>,
) -> usize {
    let target_keys = candidate_match_keys(target_title, target_filename);

    let shells: Vec<(i64, String, String, Option<String>)> = {
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, title, filename, title_id FROM games
             WHERE system_id = ?1 AND id != ?2 AND file_path LIKE 'pending://%'
             ORDER BY id ASC",
        ) else {
            return 0;
        };
        stmt.query_map(params![system_id, target_game_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map(|iter| iter.filter_map(|x| x.ok()).collect())
        .unwrap_or_default()
    };

    let mut merged = 0usize;
    let mut effective_tid = target_title_id.map(|s| s.to_string());

    for (shell_id, shell_title, shell_filename, shell_tid) in shells {
        let mut matches = title_ids_match(system_id, effective_tid.as_deref(), shell_tid.as_deref());

        if !matches {
            for tk in &target_keys {
                if titles_match(tk, &shell_title, &shell_filename, true) {
                    matches = true;
                    break;
                }
            }
        }

        // Also check the extras attached to this shell (their TitleIDs or cleaned base titles)
        let mut extra_base_tid: Option<String> = None;
        if !matches || effective_tid.is_none() {
            if let Ok(mut estmt) = conn
                .prepare("SELECT filename, title_id FROM game_extras WHERE game_id = ?1")
            {
                if let Ok(erows) = estmt.query_map(params![shell_id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                }) {
                    for (efname, etid) in erows.flatten() {
                        let eclass = classify_rom_content(system_id, &efname);
                        let e_btid = etid
                            .as_deref()
                            .map(|id| {
                                if system_id == "switch" && id.len() == 16 && id.starts_with("0100") {
                                    switch_base_title_id(id)
                                } else {
                                    id.to_string()
                                }
                            })
                            .or(eclass.base_title_id);
                        if extra_base_tid.is_none() {
                            extra_base_tid = e_btid.clone();
                        }
                        if !matches {
                            if title_ids_match(system_id, effective_tid.as_deref(), e_btid.as_deref()) {
                                matches = true;
                            } else {
                                let e_norm = normalize_for_matching(&eclass.clean_base_title);
                                if titles_match(&e_norm, target_title, target_filename, true) {
                                    matches = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        if !matches {
            continue;
        }

        let _ = conn.execute(
            "UPDATE game_extras SET game_id = ?1 WHERE game_id = ?2",
            params![target_game_id, shell_id],
        );

        let backfill_tid = shell_tid.or(extra_base_tid);
        if effective_tid.is_none() {
            if let Some(ref btid) = backfill_tid {
                let _ = conn.execute(
                    "UPDATE games SET title_id = COALESCE(title_id, ?1) WHERE id = ?2",
                    params![btid, target_game_id],
                );
                effective_tid = Some(btid.clone());
            }
        }

        remove_game_cached_media(conn, shell_id, media_dir);
        let _ = conn.execute("DELETE FROM games WHERE id = ?1", params![shell_id]);
        merged += 1;
    }

    merged
}

/// Consolidate all orphaned/duplicate `pending://` shells across the entire database:
/// 1. Merge matching `pending://` shells into real base games.
/// 2. Merge duplicate `pending://` shells for the same unimported game into the earliest shell.
pub fn consolidate_all_pending_shells(
    conn: &rusqlite::Connection,
    media_dir: Option<&Path>,
) -> usize {
    let mut total_merged = 0usize;

    // 1. Real base games absorb any matching pending:// shells
    let real_games: Vec<(i64, String, String, String, Option<String>)> = {
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, system_id, title, filename, title_id FROM games
             WHERE file_path NOT LIKE 'pending://%'
             ORDER BY id ASC",
        ) else {
            return 0;
        };
        stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .map(|iter| iter.filter_map(|x| x.ok()).collect())
        .unwrap_or_default()
    };

    for (gid, sys_id, title, filename, tid) in real_games {
        total_merged += consolidate_pending_shells_for_game(
            conn,
            &sys_id,
            gid,
            tid.as_deref(),
            &title,
            &filename,
            media_dir,
        );
    }

    // 2. Deduplicate remaining pending:// shells among themselves
    let pending_ids: Vec<i64> = {
        let Ok(mut stmt) = conn.prepare(
            "SELECT id FROM games WHERE file_path LIKE 'pending://%' ORDER BY id ASC",
        ) else {
            return total_merged;
        };
        stmt.query_map([], |r| r.get(0))
            .map(|iter| iter.filter_map(|x| x.ok()).collect())
            .unwrap_or_default()
    };

    for pid in pending_ids {
        let row: Option<(String, String, String, Option<String>)> = conn
            .query_row(
                "SELECT system_id, title, filename, title_id FROM games WHERE id = ?1",
                params![pid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .ok();
        if let Some((sys_id, title, filename, tid)) = row {
            total_merged += consolidate_pending_shells_for_game(
                conn,
                &sys_id,
                pid,
                tid.as_deref(),
                &title,
                &filename,
                media_dir,
            );
        }
    }

    total_merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_test_db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            CREATE TABLE games (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                system_id TEXT NOT NULL,
                filename TEXT NOT NULL,
                file_path TEXT NOT NULL UNIQUE,
                file_size INTEGER NOT NULL DEFAULT 0,
                title TEXT NOT NULL,
                title_id TEXT,
                box_art_url TEXT,
                screenshot_url TEXT,
                fanart_url TEXT,
                wheel_url TEXT,
                created_at TEXT NOT NULL DEFAULT '',
                updated_at TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE game_extras (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
                kind TEXT NOT NULL,
                title TEXT NOT NULL,
                version TEXT,
                title_id TEXT,
                filename TEXT NOT NULL,
                file_path TEXT NOT NULL UNIQUE,
                file_size INTEGER NOT NULL DEFAULT 0,
                crc32 TEXT,
                created_at TEXT NOT NULL DEFAULT ''
            );
            ",
        )
        .unwrap();
        conn
    }

    #[test]
    fn strip_extra_markers_strips_earliest_marker_pokemon_sword_expansion_pass_dlc() {
        assert_eq!(
            strip_extra_markers("Pokemon Sword Expansion Pass DLC 001"),
            "Pokemon Sword"
        );
        assert_eq!(
            strip_extra_markers("Pokemon Sword Expansion Pass DLC 002"),
            "Pokemon Sword"
        );
        assert_eq!(
            strip_extra_markers("Pokemon Sword Upd v1.3.2"),
            "Pokemon Sword"
        );
        assert_eq!(
            strip_extra_markers("Pokemon Legends Arceus Upd v1.1.1"),
            "Pokemon Legends Arceus"
        );
        assert_eq!(
            strip_extra_markers("Pokémon Legends Z-A v2.0.0"),
            "Pokémon Legends Z-A"
        );
    }

    #[test]
    fn classify_pokemon_sword_files_from_nas() {
        let base = classify_rom_content("switch", "Pokemon Sword.7z");
        assert_eq!(base.kind, ContentKind::Base);
        assert_eq!(base.clean_base_title, "Pokemon Sword");

        let upd = classify_rom_content("switch", "Pokemon Sword Upd v1.3.2.7z");
        assert_eq!(upd.kind, ContentKind::Update);
        assert_eq!(upd.clean_base_title, "Pokemon Sword");
        assert_eq!(upd.version.as_deref(), Some("v1.3.2"));

        let dlc1 = classify_rom_content("switch", "Pokemon Sword Expansion Pass DLC 001.7z");
        assert_eq!(dlc1.kind, ContentKind::Dlc);
        assert_eq!(dlc1.clean_base_title, "Pokemon Sword");
        assert_eq!(dlc1.extra_label, "Expansion Pass DLC 001");

        let dlc2 = classify_rom_content("switch", "Pokemon Sword Expansion Pass DLC 002.7z");
        assert_eq!(dlc2.kind, ContentKind::Dlc);
        assert_eq!(dlc2.clean_base_title, "Pokemon Sword");
        assert_eq!(dlc2.extra_label, "Expansion Pass DLC 002");
    }

    #[test]
    fn retail_bundle_with_explicit_base_title_id_stays_base() {
        let bundle = classify_rom_content(
            "switch",
            "Pokemon Sword + Expansion Pass [0100ABF008968000][v0].xci",
        );
        assert_eq!(bundle.kind, ContentKind::Base);
        assert_eq!(bundle.base_title_id.as_deref(), Some("0100ABF008968000"));
    }

    #[test]
    fn normalize_handles_nfd_and_nfc_accents() {
        let nfc = "Pokémon Sword";
        let nfd = "Poke\u{0301}mon Sword";
        assert_eq!(normalize_for_matching(nfc), "pokemon sword");
        assert_eq!(normalize_for_matching(nfd), "pokemon sword");
        assert_eq!(normalize_for_matching("POKÉMON ÉPÉE"), "pokemon epee");
    }

    #[test]
    fn pfs0_header_extracts_switch_title_id() {
        // Minimal synthetic PFS0 header with 2 entries: .cert and .tik
        let names = b"0100abf0089690010000000000000000.cert\00100abf0089690010000000000000000.tik\0";
        let mut buf = Vec::new();
        buf.extend_from_slice(b"PFS0");
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&(names.len() as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.resize(16 + 2 * 24, 0);
        buf.extend_from_slice(names);

        assert_eq!(
            extract_switch_title_id_from_pfs0_bytes(&buf).as_deref(),
            Some("0100ABF008969001")
        );
        assert_eq!(switch_base_title_id("0100ABF008969001"), "0100ABF008968000");
        assert_eq!(switch_base_title_id("0100ABF008968800"), "0100ABF008968000");
    }

    #[test]
    fn matching_survives_screenscraper_bundle_and_french_renaming() {
        let conn = setup_test_db();
        // Simulate shell created by Update and renamed by ScreenScraper to bundle title
        conn.execute(
            "INSERT INTO games (system_id, filename, file_path, title) VALUES (?1, ?2, ?3, ?4)",
            params![
                "switch",
                "Pokemon Sword (Jeu de base non importé)",
                "pending://switch/shell-1",
                "Pokémon Sword + Pokémon Sword Expansion Pass"
            ],
        )
        .unwrap();

        let dlc = classify_rom_content("switch", "Pokemon Sword Expansion Pass DLC 001.7z");
        let found = find_matching_base_game(&conn, "switch", None, &dlc.clean_base_title);
        assert_eq!(found.map(|(id, _)| id), Some(1));

        // Simulate real base game whose scraped title is French ("Pokémon Épée") while filename is English
        conn.execute(
            "INSERT INTO games (system_id, filename, file_path, file_size, title) VALUES (?1, ?2, ?3, 1000, ?4)",
            params![
                "switch",
                "Pokemon Sword.7z",
                "/roms/switch/Pokemon Sword.7z",
                "Pokémon Épée"
            ],
        )
        .unwrap();

        // Must prefer the real game (id=2) over the pending shell (id=1)!
        let found_real = find_matching_base_game(&conn, "switch", None, &dlc.clean_base_title);
        assert_eq!(found_real.map(|(id, _)| id), Some(2));
    }

    #[test]
    fn consolidate_all_pending_shells_merges_existing_pokemon_sword_split() {
        let conn = setup_test_db();
        // Reproduce exact NAS DB state: game 35 (real) + game 36 & 37 (orphaned pending shells)
        conn.execute(
            "INSERT INTO games (id, system_id, filename, file_path, file_size, title) VALUES (35, 'switch', 'Pokemon Sword.7z', '/roms/switch/Pokemon Sword.7z', 15971910167, 'Pokémon Sword')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, system_id, filename, file_path, file_size, title) VALUES (36, 'switch', 'Pokemon Sword Expansion Pass (Jeu de base non importé)', 'pending://switch/shell-36', 0, 'Pokémon Sword + Pokémon Sword Expansion Pass')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, system_id, filename, file_path, file_size, title) VALUES (37, 'switch', 'Pokemon Sword Expansion Pass (Jeu de base non importé)', 'pending://switch/shell-37', 0, 'Pokémon Sword + Pokémon Sword Expansion Pass')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_extras (game_id, kind, title, filename, file_path) VALUES (35, 'update', 'Mise à jour v1.3.2', 'Pokemon Sword Upd v1.3.2.7z', '/roms/switch/_updates/Pokemon Sword Upd v1.3.2.7z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_extras (game_id, kind, title, filename, file_path) VALUES (36, 'dlc', 'DLC 002', 'Pokemon Sword Expansion Pass DLC 002.7z', '/roms/switch/_dlc/Pokemon Sword Expansion Pass DLC 002.7z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_extras (game_id, kind, title, filename, file_path) VALUES (37, 'dlc', 'DLC 001', 'Pokemon Sword Expansion Pass DLC 001.7z', '/roms/switch/_dlc/Pokemon Sword Expansion Pass DLC 001.7z')",
            [],
        )
        .unwrap();

        let merged = consolidate_all_pending_shells(&conn, None);
        assert_eq!(merged, 2);

        let games_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))
            .unwrap();
        assert_eq!(games_count, 1);

        let extras_on_35: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM game_extras WHERE game_id = 35",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(extras_on_35, 3);
    }

    #[test]
    fn existing_working_switch_games_still_classify_correctly() {
        let ac_upd = classify_rom_content(
            "switch",
            "Animal Crossing New Horizons [01006F8002326800] [v2228224].nsp",
        );
        assert_eq!(ac_upd.kind, ContentKind::Update);
        assert_eq!(ac_upd.base_title_id.as_deref(), Some("01006F8002326000"));

        let ac_dlc = classify_rom_content(
            "switch",
            "Animal Crossing™꞉ New Horizons - Happy Home Paradise [01006F80023273E8][v0].nsp",
        );
        assert_eq!(ac_dlc.kind, ContentKind::Dlc);
        assert_eq!(ac_dlc.base_title_id.as_deref(), Some("01006F8002326000"));

        let za_base = classify_rom_content(
            "switch",
            "Pokémon Legends Z-A v1.0.0[0100F43008C44000][v0][APP].nsp",
        );
        assert_eq!(za_base.kind, ContentKind::Base);
        assert_eq!(za_base.base_title_id.as_deref(), Some("0100F43008C44000"));

        let za_upd = classify_rom_content(
            "switch",
            "Pokémon Legends Z-A v2.0.0[0100F43008C44800][v262144][UPD].nsp",
        );
        assert_eq!(za_upd.kind, ContentKind::Update);
        assert_eq!(za_upd.base_title_id.as_deref(), Some("0100F43008C44000"));

        let botw_base = classify_rom_content(
            "switch",
            "The Legend of Zelda Breath of the Wild (NSP)(Base Game).7z",
        );
        assert_eq!(botw_base.kind, ContentKind::Base);
    }

    #[test]
    fn utf8_multibyte_strings_never_panic_on_byte_slicing() {
        // 1. PFS0 entry name with multi-byte UTF-8 / emoji / CJK around byte 16
        let names = "🎮ポケモン日本語テスト.tik\0🔥éééééééé.cert\0".as_bytes();
        let mut buf = Vec::new();
        buf.extend_from_slice(b"PFS0");
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&(names.len() as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.resize(16 + 2 * 24, 0);
        buf.extend_from_slice(names);
        assert_eq!(extract_switch_title_id_from_pfs0_bytes(&buf), None);

        // 2. switch_base_title_id with multi-byte UTF-8 (including exact 16-byte non-ASCII string)
        let utf8_16_bytes = "0100éééééé"; // 4 + 6*2 = 16 bytes
        assert_eq!(utf8_16_bytes.len(), 16);
        let _ = switch_base_title_id(utf8_16_bytes);
        let _ = switch_base_title_id("🎮🎮🎮🎮🎮");
        let _ = switch_base_title_id("日本語タイトル");

        // 3. find_matching_base_game with 16-byte non-ASCII base_title_id starting with "0100"
        let conn = setup_test_db();
        let res = find_matching_base_game(&conn, "switch", Some(utf8_16_bytes), "🎮 ポケットモンスター");
        assert!(res.is_none());

        // 4. classify_rom_content & strip_extra_markers with emoji & CJK
        let c1 = classify_rom_content("switch", "🎮 ポケットモンスター DLC 001.nsp");
        assert_eq!(c1.kind, ContentKind::Dlc);
        let _ = strip_extra_markers("🔥 ゼルダの伝説 - Update v1.2.0");
    }
}
