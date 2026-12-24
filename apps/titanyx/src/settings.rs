//! Ajustes persistentes del usuario (`data/settings.toml`) y perfilador de hardware
//! para adaptar automáticamente el rendimiento entre Máximo rendimiento, Equilibrado HD
//! y Alta calidad visual.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use titanyx_launcher::options::GraphicsPrefs;
#[cfg(windows)]
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PerformanceProfile {
    /// Detecta CPU, RAM y GPU del dispositivo y elige el perfil óptimo (Equilibrado por defecto).
    Auto,
    /// Prioridad absoluta a 60 fps estables (consolas 3D a su resolución original).
    Performance,
    /// Predeterminado de fábrica: consolas 3D a 2x, o a 1x con gráfica integrada.
    #[default]
    Balanced,
    /// Máxima nitidez: consolas 3D a 3x o más.
    HighQuality,
}

impl PerformanceProfile {
    pub const ALL: [Self; 4] = [
        Self::Auto,
        Self::Performance,
        Self::Balanced,
        Self::HighQuality,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automático",
            Self::Performance => "Máximo rendimiento",
            Self::Balanced => "Equilibrado HD",
            Self::HighQuality => "Alta calidad",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Performance => "Rendimiento",
            Self::Balanced => "Equilibrado",
            Self::HighQuality => "Alta calidad",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Auto => "Se adapta automáticamente a la CPU, RAM y GPU de este equipo.",
            Self::Performance => "Consolas 3D a su resolución original · máxima fluidez.",
            Self::Balanced => {
                "Consolas 3D a 2x HD, o a su resolución original si la gráfica es integrada."
            }
            Self::HighQuality => "Consolas 3D a 3x Full HD o más · para gráficas dedicadas.",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AspectRatio {
    #[default]
    Auto,
    Classic4x3,
    Widescreen16x9,
    Fill,
}

impl AspectRatio {
    pub const ALL: [Self; 4] = [
        Self::Auto,
        Self::Classic4x3,
        Self::Widescreen16x9,
        Self::Fill,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automático",
            Self::Classic4x3 => "4:3 Clásico",
            Self::Widescreen16x9 => "16:9 Panorámico",
            Self::Fill => "Llenar pantalla",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VideoFilter {
    #[default]
    Sharp,
    Smooth,
}

impl VideoFilter {
    pub const ALL: [Self; 2] = [Self::Sharp, Self::Smooth];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sharp => "Nítido (píxel)",
            Self::Smooth => "Suave (bilineal)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ps2Resolution {
    #[default]
    FollowProfile,
    X1,
    X2,
    X3,
    X4,
}

impl Ps2Resolution {
    pub const ALL: [Self; 5] = [Self::FollowProfile, Self::X1, Self::X2, Self::X3, Self::X4];

    pub fn label(self) -> &'static str {
        match self {
            Self::FollowProfile => "Según perfil",
            Self::X1 => "1x Nativa",
            Self::X2 => "2x HD (720p)",
            Self::X3 => "3x Full HD",
            Self::X4 => "4x (1440p)",
        }
    }
}

/// Capacidades detectadas del equipo local (para perfil Automático y recomendaciones).
#[derive(Debug, Clone)]
pub struct HardwareProfile {
    pub cpu_threads: usize,
    pub ram_gb: u32,
    pub gpu_name: String,
    /// Gráfica integrada: comparte memoria y potencia con el procesador.
    pub integrated_gpu: bool,
    pub recommended: PerformanceProfile,
}

impl HardwareProfile {
    pub fn detect(gpu_name: String) -> Self {
        let cpu_threads = std::thread::available_parallelism().map_or(4, usize::from);
        let ram_gb = system_ram_gb();
        let recommended = recommend_tier(cpu_threads, ram_gb, &gpu_name);
        Self {
            cpu_threads,
            ram_gb,
            integrated_gpu: is_integrated_gpu(&gpu_name),
            gpu_name,
            recommended,
        }
    }

    pub fn summary(&self) -> String {
        let gpu = if self.gpu_name.is_empty() {
            "GPU del sistema".to_owned()
        } else {
            shorten_gpu_name(&self.gpu_name)
        };
        format!(
            "{} hilos · {} GB RAM · {}",
            self.cpu_threads, self.ram_gb, gpu
        )
    }
}

/// Las Intel Arc y las Radeon RX son dedicadas; el resto de Intel y las
/// «Radeon Graphics» a secas van dentro del procesador.
fn is_integrated_gpu(gpu: &str) -> bool {
    let g = gpu.to_ascii_lowercase();
    (g.contains("intel") && !g.contains("arc"))
        || (g.contains("radeon") && g.contains("graphics") && !g.contains(" rx "))
        || g.contains("microsoft basic")
}

/// Extrae el nombre del adaptador GPU desde el contexto OpenGL de `eframe` (si está disponible).
pub fn extract_gpu_name(cc: &eframe::CreationContext<'_>) -> String {
    if let Some(gl) = &cc.gl {
        use eframe::glow::HasContext;
        // SAFETY: `cc.gl` es el contexto GL activo en el hilo principal durante la creación.
        let renderer = unsafe { gl.get_parameter_string(eframe::glow::RENDERER) };
        if !renderer.trim().is_empty() {
            return renderer.trim().to_owned();
        }
    }
    String::new()
}

/// Memoria RAM total del sistema en GiB (redondeada al entero más cercano).
fn system_ram_gb() -> u32 {
    #[cfg(windows)]
    {
        // SAFETY: estructura C sin punteros: todo ceros es un valor válido.
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: `dwLength` inicializado al tamaño exacto de `MEMORYSTATUSEX`.
        if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 {
            let gb = (status.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0)).round() as u32;
            return gb.max(1);
        }
    }
    8
}

fn recommend_tier(cpu_threads: usize, ram_gb: u32, gpu: &str) -> PerformanceProfile {
    let g = gpu.to_ascii_lowercase();
    let low_gpu = g.contains("microsoft basic")
        || g.contains("llvmpipe")
        || g.contains("swiftshader")
        || g.contains("intel(r) hd")
        || g.contains("intel hd")
        || g.contains("uhd graphics 6")
        || g.contains("celeron");
    if cpu_threads <= 4 || ram_gb <= 6 || low_gpu {
        return PerformanceProfile::Performance;
    }
    let strong_gpu = g.contains("rtx")
        || g.contains("gtx 16")
        || g.contains("gtx 107")
        || g.contains("gtx 108")
        || g.contains("rx 6")
        || g.contains("rx 7")
        || g.contains("rx 8")
        || g.contains("rx 5700")
        || g.contains("rx 5600")
        || g.contains("arc a7")
        || g.contains("arc b");
    if strong_gpu && cpu_threads >= 8 && ram_gb >= 12 {
        return PerformanceProfile::HighQuality;
    }
    PerformanceProfile::Balanced
}

fn shorten_gpu_name(raw: &str) -> String {
    let trimmed = raw
        .split('/')
        .next()
        .unwrap_or(raw)
        .replace("(TM)", "")
        .replace("(R)", "")
        .replace("NVIDIA GeForce ", "GeForce ")
        .replace("AMD Radeon(TM) ", "Radeon ");
    trimmed.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Settings {
    /// `id` del plugin de tema activo; `None` = tema de serie.
    pub active_theme: Option<String>,
    /// Perfil global (por defecto: Equilibrado HD; con modo Automático y 3 niveles manuales).
    pub performance_profile: PerformanceProfile,
    pub aspect_ratio: AspectRatio,
    pub video_filter: VideoFilter,
    pub vsync: bool,
    pub ps2_resolution: Ps2Resolution,
    pub ps2_widescreen_patches: bool,
    pub volume: u8,
    pub muted: bool,
    pub language_spanish: bool,
    pub auto_save_on_exit: bool,
    pub show_fps: bool,
    #[serde(skip)]
    path: PathBuf,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active_theme: None,
            performance_profile: PerformanceProfile::Balanced,
            aspect_ratio: AspectRatio::Auto,
            video_filter: VideoFilter::Sharp,
            vsync: true,
            ps2_resolution: Ps2Resolution::FollowProfile,
            ps2_widescreen_patches: true,
            volume: 100,
            muted: false,
            language_spanish: true,
            auto_save_on_exit: true,
            show_fps: true,
            path: PathBuf::new(),
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        let mut settings: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default();
        settings.volume = settings.volume.min(100);
        settings.path = path.to_path_buf();
        settings
    }

    pub fn save(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let result = toml::to_string_pretty(self)
            .map_err(|e| e.to_string())
            .and_then(|text| std::fs::write(&self.path, text).map_err(|e| e.to_string()));
        if let Err(error) = result {
            tracing::warn!(%error, "no se pudieron guardar los ajustes");
        }
    }

    /// Resuelve `Auto` al perfil efectivo según el hardware del dispositivo.
    pub fn resolved_profile(&self, hw: &HardwareProfile) -> PerformanceProfile {
        match self.performance_profile {
            PerformanceProfile::Auto => hw.recommended,
            explicit => explicit,
        }
    }

    /// Lo que se pide a los núcleos 3D según el perfil, los ajustes y el equipo.
    pub fn graphics_prefs(&self, hw: &HardwareProfile) -> GraphicsPrefs {
        let scale = match self.ps2_resolution {
            Ps2Resolution::FollowProfile => match self.resolved_profile(hw) {
                PerformanceProfile::Performance => 1,
                // Medido con el menú de PS2 en una Iris Xe: 60 fps a 1x y unos
                // 40 a 2x. Con integrada, 2x queda como elección manual.
                PerformanceProfile::Balanced | PerformanceProfile::Auto if hw.integrated_gpu => 1,
                PerformanceProfile::Balanced | PerformanceProfile::Auto => 2,
                PerformanceProfile::HighQuality => 3,
            },
            Ps2Resolution::X1 => 1,
            Ps2Resolution::X2 => 2,
            Ps2Resolution::X3 => 3,
            Ps2Resolution::X4 => 4,
        };
        GraphicsPrefs {
            scale,
            widescreen: self.ps2_widescreen_patches && self.aspect_ratio != AspectRatio::Classic4x3,
            spanish: self.language_spanish,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integrated_graphics_keep_the_original_resolution_by_default() {
        let hw = |gpu: &str| HardwareProfile {
            cpu_threads: 16,
            ram_gb: 16,
            gpu_name: gpu.to_owned(),
            integrated_gpu: is_integrated_gpu(gpu),
            recommended: PerformanceProfile::Balanced,
        };
        let iris = hw("Intel(R) Iris(R) Xe Graphics");
        let mut settings = Settings::default();
        assert_eq!(settings.graphics_prefs(&iris).scale, 1);
        assert_eq!(
            settings
                .graphics_prefs(&hw("NVIDIA GeForce RTX 3060"))
                .scale,
            2
        );
        assert_eq!(
            settings
                .graphics_prefs(&hw("Intel(R) Arc(TM) A750 Graphics"))
                .scale,
            2
        );
        assert_eq!(settings.graphics_prefs(&hw("AMD Radeon RX 6600")).scale, 2);
        assert_eq!(
            settings
                .graphics_prefs(&hw("AMD Radeon(TM) Graphics"))
                .scale,
            1
        );

        settings.ps2_resolution = Ps2Resolution::X2;
        assert_eq!(
            settings.graphics_prefs(&iris).scale,
            2,
            "la elección del usuario manda"
        );
        settings.aspect_ratio = AspectRatio::Classic4x3;
        assert!(!settings.graphics_prefs(&iris).widescreen);
    }
}
