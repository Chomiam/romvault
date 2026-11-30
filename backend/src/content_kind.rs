use rusqlite::params;
use crate::systems::clean_title_from_filename;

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

/// Extract version token like `[v65536]`, `v1.2.0`, `Update 1.04`, `TU3`
fn extract_version(filename: &str) -> Option<String> {
    let lower = filename.to_lowercase();
    // Look for [v12345] or [v1.2.3]
    for part in filename.split(&['[', ']', '(', ')'][..]) {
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

    // Fallback: scan tokens like v1.2.0
    for token in lower.split(|c: char| !c.is_ascii_alphanumeric() && c != '.') {
        if let Some(rest) = token.strip_prefix('v') {
            if rest.contains('.') && rest.chars().all(|c| c.is_ascii_digit() || c == '.') {
                return Some(token.to_string());
            }
        }
    }
    None
}

/// Strip update/DLC suffixes from a cleaned game title so it matches the base game title.
pub fn strip_extra_markers(title: &str) -> String {
    let mut s = title.to_string();
    let patterns = [
        " - update",
        " update",
        " upd",
        " - dlc",
        " dlc",
        " - patch",
        " patch",
        " title update",
        " season pass",
        " expansion pass",
        " add-on",
        " addon",
    ];
    let lower = s.to_lowercase();
    for pat in patterns {
        if let Some(idx) = lower.find(pat) {
            if idx >= 3 {
                s = s[..idx].trim().to_string();
                break;
            }
        }
    }
    s.trim_end_matches(&['-', '_', ':', ' '][..]).trim().to_string()
}

pub fn normalize_for_matching(s: &str) -> String {
    // Normalize common accents & strip scene/release noise tokens
    let replaced = s
        .replace('é', "e")
        .replace('è', "e")
        .replace('ê', "e")
        .replace('à', "a")
        .replace('â', "a")
        .replace('î', "i")
        .replace('ï', "i")
        .replace('ô', "o")
        .replace('ù', "u")
        .replace('û', "u")
        .replace('ç', "c")
        .replace('É', "e")
        .replace('™', " ")
        .replace('®', " ")
        .replace('\u{A789}', " "); // modifier letter colon ꞉

    let noise = [
        "nsp", "xci", "nsz", "xcz", "eur", "usa", "jpn", "jap", "fr", "en", "clc", "v0", "upd",
        "update", "dlc", "app", "base",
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
    if bytes.len() == 16 {
        if let Some(d12) = (bytes[12] as char).to_digit(16) {
            let base_nibble = d12 & 0xE; // clear LSB: 7->6, 5->4, 1->0, etc.
            return format!("{}{:X}000", &tid[0..12], base_nibble);
        }
    }
    format!("{}000", &tid[0..13.min(tid.len())])
}

/// Classify a ROM file into Base Game, Update, or DLC, extracting TitleID & version when present.
pub fn classify_rom_content(system_id: &str, filename: &str) -> ContentClassification {
    let lower = filename.to_lowercase();
    let tid = extract_16hex_title_id(filename);
    let version = extract_version(filename);
    let raw_clean = clean_title_from_filename(filename);

    let mut kind = ContentKind::Base;
    let mut base_title_id: Option<String> = None;

    // 1. Nintendo Switch TitleID rules (most reliable!)
    if let Some(ref id) = tid {
        if id.starts_with("0100") && id.len() == 16 {
            let suffix = &id[13..16];
            let d12 = (id.as_bytes()[12] as char).to_digit(16).unwrap_or(0);
            if suffix == "000" && (d12 & 1) == 0 {
                kind = ContentKind::Base;
                base_title_id = Some(id.clone());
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
        }
    }

    // 2. Filename tag heuristics (works for Switch without TitleID, PS3, PS Vita, Wii U, 3DS, Xbox 360, PSP...)
    if kind == ContentKind::Base {
        let has_dlc_tag = lower.contains("[dlc]")
            || lower.contains("[dlc ")
            || lower.contains("(dlc)")
            || lower.contains(" dlc ")
            || lower.contains("_dlc_")
            || lower.ends_with(" dlc.nsp")
            || lower.ends_with(" dlc.xci")
            || lower.ends_with(" dlc.nsz")
            || lower.ends_with(" dlc.cia")
            || lower.ends_with(" dlc.pkg")
            || lower.contains("season pass")
            || lower.contains("expansion pass")
            || lower.contains("[add-on]")
            || lower.contains("(add-on)");

        let has_update_tag = lower.contains("[upd]")
            || lower.contains("[update]")
            || lower.contains("(update)")
            || lower.contains(" upd ")
            || lower.contains("_upd_")
            || lower.contains(" update ")
            || lower.contains("_update_")
            || lower.contains("title update")
            || lower.contains("[patch]")
            || lower.contains("(patch)");

        // Switch non-zero version tag e.g. [v65536], [v131072] indicates an update
        let switch_nonzero_v = system_id == "switch"
            && version.as_deref().map_or(false, |v| {
                v.strip_prefix('v')
                    .or_else(|| v.strip_prefix('V'))
                    .and_then(|n| n.parse::<u64>().ok())
                    .map(|num| num > 0)
                    .unwrap_or(false)
            });

        if has_dlc_tag {
            kind = ContentKind::Dlc;
        } else if has_update_tag || switch_nonzero_v {
            kind = ContentKind::Update;
        }
    }

    let clean_base_title = if kind == ContentKind::Base {
        raw_clean.clone()
    } else {
        let stripped = strip_extra_markers(&raw_clean);
        if stripped.is_empty() {
            raw_clean.clone()
        } else {
            stripped
        }
    };

    let extra_label = match kind {
        ContentKind::Base => clean_base_title.clone(),
        ContentKind::Update => match version {
            Some(ref v) => format!("Mise à jour {}", v),
            None => format!("Mise à jour ({})", raw_clean),
        },
        ContentKind::Dlc => {
            if raw_clean.len() > clean_base_title.len() + 2 {
                let tail = raw_clean[clean_base_title.len()..]
                    .trim_start_matches(&['-', '_', ':', ' '][..])
                    .trim();
                if !tail.is_empty() {
                    tail.to_string()
                } else {
                    "DLC".to_string()
                }
            } else if let Some(ref id) = tid {
                format!("DLC [{}]", &id[id.len().saturating_sub(4)..])
            } else {
                "DLC".to_string()
            }
        }
    };

    ContentClassification {
        kind,
        title_id: tid,
        base_title_id,
        version,
        clean_base_title,
        extra_label,
    }
}

/// Find an existing base game in SQLite for the same console by TitleID (exact or 12-char Switch prefix)
/// or by normalized title match.
pub fn find_matching_base_game(
    conn: &rusqlite::Connection,
    system_id: &str,
    base_title_id: Option<&str>,
    clean_base_title: &str,
) -> Option<(i64, String)> {
    // 1. Exact TitleID match
    if let Some(btid) = base_title_id {
        if let Ok(found) = conn.query_row(
            "SELECT id, title FROM games WHERE system_id = ?1 AND UPPER(title_id) = UPPER(?2) LIMIT 1",
            params![system_id, btid],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        ) {
            return Some(found);
        }

        // 2. Switch 12-char TitleID prefix match (covers DLCs with incremented 13th hex digit)
        if btid.len() == 16 && btid.starts_with("0100") {
            let prefix = format!("{}%", &btid[0..12]);
            if let Ok(found) = conn.query_row(
                "SELECT id, title FROM games WHERE system_id = ?1 AND UPPER(title_id) LIKE UPPER(?2) LIMIT 1",
                params![system_id, prefix],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            ) {
                return Some(found);
            }
        }
    }

    // 3. Normalized title match inside same console
    let target_norm = normalize_for_matching(clean_base_title);
    if target_norm.len() < 3 {
        return None;
    }

    let mut stmt = conn
        .prepare("SELECT id, title FROM games WHERE system_id = ?1")
        .ok()?;
    let rows: Vec<(i64, String)> = stmt
        .query_map(params![system_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .ok()?
        .filter_map(|x| x.ok())
        .collect();

    // Exact normalized title match
    if let Some(m) = rows
        .iter()
        .find(|(_, t)| normalize_for_matching(t) == target_norm)
    {
        return Some(m.clone());
    }

    // Prefix / containment match for long titles
    if target_norm.len() >= 6 {
        if let Some(m) = rows.iter().find(|(_, t)| {
            let nt = normalize_for_matching(t);
            nt.len() >= 6 && (nt.starts_with(&target_norm) || target_norm.starts_with(&nt))
        }) {
            return Some(m.clone());
        }
    }

    None
}
