//! `cargo run -p titanyx-brandgen`
//!
//! Rasteriza `assets/brand/titanyx-mark.svg` (la única fuente de verdad del
//! logo) y escribe en `assets/brand/generated/`:
//! - `titanyx-<n>.png` para 16, 24, 32, 48, 64, 128, 256 y 512 px;
//! - `titanyx.ico` con 16–256 px (icono del ejecutable y del instalador).
//!
//! Se ejecuta a mano cuando cambia el logo; los ficheros generados se versionan
//! para que compilar Titanyx no dependa de esta herramienta.

use std::path::{Path, PathBuf};

use anyhow::Context;
use resvg::{tiny_skia, usvg};

const PNG_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256, 512];
const ICO_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];

fn main() -> anyhow::Result<()> {
    let root = workspace_root();
    let svg_path = root.join("assets/brand/titanyx-mark.svg");
    let out = root.join("assets/brand/generated");
    std::fs::create_dir_all(&out)?;

    let svg = std::fs::read(&svg_path)
        .with_context(|| format!("no se pudo leer {}", svg_path.display()))?;
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default(), &usvg::Resolvers::default())?;

    let mut icon_dir = ico::IconDir::new(ico::ResourceType::Icon);
    for &size in PNG_SIZES {
        let pixmap = render(&tree, size)?;
        let png = out.join(format!("titanyx-{size}.png"));
        pixmap.save_png(&png)?;
        if ICO_SIZES.contains(&size) {
            let image = ico::IconImage::from_rgba_data(size, size, unpremultiplied_rgba(&pixmap));
            icon_dir.add_entry(ico::IconDirEntry::encode(&image)?);
        }
        println!("{}", png.display());
    }
    let ico_path = out.join("titanyx.ico");
    icon_dir.write(std::fs::File::create(&ico_path)?)?;
    println!("{}", ico_path.display());
    Ok(())
}

/// Dibuja el SVG centrado y escalado a `size`×`size`.
fn render(tree: &usvg::Tree, size: u32) -> anyhow::Result<tiny_skia::Pixmap> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).context("tamaño de icono inválido")?;
    let svg = tree.size();
    let scale = size as f32 / svg.width().max(svg.height());
    let dx = (size as f32 - svg.width() * scale) / 2.0;
    let dy = (size as f32 - svg.height() * scale) / 2.0;
    let transform = tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, dx, dy);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    Ok(pixmap)
}

/// tiny-skia guarda alfa premultiplicado; ICO espera RGBA normal.
fn unpremultiplied_rgba(pixmap: &tiny_skia::Pixmap) -> Vec<u8> {
    pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("."))
}
