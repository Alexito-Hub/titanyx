//! Proveedores de metadatos. Hoy: libretro-thumbnails (gratuito, sin clave).
//! Siguientes: ScreenScraper e IGDB (requieren credenciales del usuario,
//! nunca embebidas en el binario público).

const THUMBNAILS_BASE: &str = "https://thumbnails.libretro.com";

/// libretro-thumbnails sustituye estos caracteres por `_` en los nombres.
const FORBIDDEN: &[char] = &['&', '*', '/', ':', '`', '<', '>', '?', '\\', '|', '"'];

pub fn libretro_thumbnail_url(system: &str, kind: &str, title: &str) -> String {
    let safe: String = title.chars().map(|c| if FORBIDDEN.contains(&c) { '_' } else { c }).collect();
    format!(
        "{THUMBNAILS_BASE}/{}/{kind}/{}.png",
        encode_path_segment(system),
        encode_path_segment(&safe)
    )
}

fn encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_title() {
        let url = libretro_thumbnail_url("Sony - PlayStation 2", "Named_Boxarts", "Ratchet & Clank (USA)");
        assert_eq!(
            url,
            "https://thumbnails.libretro.com/Sony%20-%20PlayStation%202/Named_Boxarts/Ratchet%20_%20Clank%20%28USA%29.png"
        );
    }
}
