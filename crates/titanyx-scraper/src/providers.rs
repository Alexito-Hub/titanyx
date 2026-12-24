//! Proveedor de carátulas: repositorio oficial `libretro-thumbnails` en GitHub
//! (con índice de árbol cacheado por consola para coincidencia exacta o difusa).

const GITHUB_RAW_BASE: &str = "https://raw.githubusercontent.com/libretro-thumbnails";
const GITHUB_API_BASE: &str = "https://api.github.com/repos/libretro-thumbnails";

/// libretro-thumbnails sustituye estos caracteres por `_` en los nombres de archivo.
const FORBIDDEN: &[char] = &['&', '*', '/', ':', '`', '<', '>', '?', '\\', '|', '"'];

/// Nombre del repositorio en GitHub `libretro-thumbnails` para un sistema dado
/// (p. ej. `"Sony - PlayStation 2"` → `"Sony_-_PlayStation_2"`).
pub fn libretro_repo_name(system: &str) -> String {
    system.trim().replace(' ', "_")
}

pub fn libretro_thumbnail_url(system: &str, kind: &str, title: &str) -> String {
    let repo = libretro_repo_name(system);
    let safe: String = title
        .chars()
        .map(|c| if FORBIDDEN.contains(&c) { '_' } else { c })
        .collect();
    format!(
        "{GITHUB_RAW_BASE}/{repo}/master/{kind}/{}.png",
        encode_path_segment(&safe)
    )
}

pub fn libretro_exact_file_url(system: &str, kind: &str, filename: &str) -> String {
    let repo = libretro_repo_name(system);
    format!(
        "{GITHUB_RAW_BASE}/{repo}/master/{kind}/{}",
        encode_path_segment(filename)
    )
}

pub fn libretro_tree_api_url(system: &str, kind: &str) -> String {
    let repo = libretro_repo_name(system);
    format!("{GITHUB_API_BASE}/{repo}/git/trees/master:{kind}")
}

/// Genera candidatos directos ordenados por probabilidad (exacto, `(USA)`, `(Europe)`, `(World)`, etc.).
pub fn direct_candidates(title: &str) -> Vec<String> {
    let clean = strip_tags(title);
    let mut out = Vec::new();
    let mut push = |s: String| {
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };
    push(title.trim().to_owned());
    if !clean.is_empty() {
        push(format!("{clean} (USA)"));
        push(format!("{clean} (Europe)"));
        push(format!("{clean} (World)"));
        push(format!("{clean} (USA, Europe)"));
        push(format!("{clean} (Japan)"));
        push(clean);
    }
    out
}

/// Busca el mejor archivo `.png` dentro del índice de `Named_Boxarts` de un sistema.
pub fn best_tree_match<'a>(title: &str, entries: &'a [String]) -> Option<&'a str> {
    let query_norm = normalize_words(&strip_tags(title));
    if query_norm.is_empty() {
        return None;
    }
    let query_tokens: Vec<&str> = query_norm.split_whitespace().collect();

    let mut best: Option<(f64, &'a str)> = None;
    for entry in entries {
        let Some(stem) = entry
            .strip_suffix(".png")
            .or_else(|| entry.strip_suffix(".PNG"))
        else {
            continue;
        };
        let stem_clean = strip_tags(stem);
        let cand_norm = normalize_words(&stem_clean);
        if cand_norm.is_empty() {
            continue;
        }

        let base_score = if cand_norm == query_norm {
            1.0
        } else if let Some(rest) = cand_norm.strip_prefix(&query_norm)
            && (rest.is_empty() || rest.starts_with(' '))
        {
            let next_tok = rest.split_whitespace().next().unwrap_or("");
            let is_sequel_marker = matches!(
                next_tok,
                "2" | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "x"
                    | "xx"
                    | "ii"
                    | "iii"
                    | "iv"
                    | "v"
                    | "ex"
                    | "dx"
                    | "plus"
                    | "zero"
                    | "turbo"
                    | "special"
                    | "alpha"
                    | "gaiden"
                    | "advance"
            );
            let ratio = query_norm.len() as f64 / cand_norm.len().max(1) as f64;
            if is_sequel_marker {
                0.55 + 0.10 * ratio
            } else {
                0.84 + 0.14 * ratio
            }
        } else if let Some(rest) = query_norm.strip_prefix(&cand_norm)
            && (rest.is_empty() || rest.starts_with(' '))
        {
            let ratio = cand_norm.len() as f64 / query_norm.len().max(1) as f64;
            0.78 + 0.16 * ratio
        } else {
            let cand_tokens: Vec<&str> = cand_norm.split_whitespace().collect();
            let hits = query_tokens
                .iter()
                .filter(|qt| cand_tokens.contains(qt))
                .count();
            if hits == 0 {
                continue;
            }
            let precision = hits as f64 / cand_tokens.len().max(1) as f64;
            let recall = hits as f64 / query_tokens.len().max(1) as f64;
            if recall < 0.75 {
                continue;
            }
            0.55 * recall + 0.35 * precision
        };

        if base_score < 0.72 {
            continue;
        }

        let lower = stem.to_ascii_lowercase();
        let mut score = base_score;
        if lower.contains("(usa)") || lower.contains("(usa ") || lower.contains("(world") {
            score += 0.06;
        } else if lower.contains("(europe") || lower.contains("(euro ") {
            score += 0.05;
        } else if lower.contains("(ngm-") || lower.contains("(ngh-") {
            score += 0.04;
        } else if lower.contains("(japan") {
            score += 0.01;
        }
        if lower.contains("(hack)")
            || lower.contains("(beta")
            || lower.contains("(proto")
            || lower.contains("(demo")
            || lower.contains("bootleg")
            || lower.contains("cheats")
        {
            score -= 0.18;
        }

        if best.is_none_or(|(b_score, _)| score > b_score) {
            best = Some((score, entry.as_str()));
        }
    }
    best.map(|(_, name)| name)
}

pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut round = 0usize;
    let mut square = 0usize;
    for ch in s.chars() {
        match ch {
            '(' => round += 1,
            ')' => round = round.saturating_sub(1),
            '[' => square += 1,
            ']' => square = square.saturating_sub(1),
            _ if round == 0 && square == 0 => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn normalize_words(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            for low in ch.to_lowercase() {
                out.push(low);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_owned()
}

pub fn encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_title_to_github_raw() {
        let url = libretro_thumbnail_url(
            "Sony - PlayStation 2",
            "Named_Boxarts",
            "Ratchet & Clank (USA)",
        );
        assert_eq!(
            url,
            "https://raw.githubusercontent.com/libretro-thumbnails/Sony_-_PlayStation_2/master/Named_Boxarts/Ratchet%20_%20Clank%20%28USA%29.png"
        );
    }

    #[test]
    fn fuzzy_matches_arcade_and_console_tree_entries() {
        let entries = vec![
            "Metal Slug - Super Vehicle-001.png".to_owned(),
            "Metal Slug 2 - Super Vehicle-001_II (NGM-2410).png".to_owned(),
            "The King of Fighters 2002 (NGM-2650)(NGH-2650).png".to_owned(),
            "Street Fighter III 3rd Strike_ Fight for the Future (Euro 990608).png".to_owned(),
        ];
        assert_eq!(
            best_tree_match("Metal Slug", &entries),
            Some("Metal Slug - Super Vehicle-001.png")
        );
        assert_eq!(
            best_tree_match("The King of Fighters 2002", &entries),
            Some("The King of Fighters 2002 (NGM-2650)(NGH-2650).png")
        );
        assert_eq!(
            best_tree_match("Street Fighter III: 3rd Strike", &entries),
            Some("Street Fighter III 3rd Strike_ Fight for the Future (Euro 990608).png")
        );
    }
}
