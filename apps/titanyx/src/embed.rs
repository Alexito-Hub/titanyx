//! Integración nativa Win32 para incrustar motores GPU (PS2, GameCube, Wii, PS3, PS4)
//! dentro del lienzo de Titanyx sin bordes, sin título externo y sin icono extra
//! en la barra de tareas, además de consultar memoria RAM del sistema para el perfil
//! de rendimiento automático.

use eframe::egui;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
#[cfg(windows)]
use windows_sys::core::BOOL;
#[cfg(windows)]
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
#[cfg(windows)]
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GWLP_HWNDPARENT, GetForegroundWindow,
    GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_TOP, IsIconic,
    IsWindow, IsWindowVisible, PostMessageW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_CLOSE, WS_BORDER,
    WS_CAPTION, WS_CLIPSIBLINGS, WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_CLIENTEDGE,
    WS_EX_DLGMODALFRAME, WS_EX_TOOLWINDOW, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
    WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
};

/// Extrae el `HWND` de la ventana principal de Titanyx (0 en sistemas no Windows).
pub fn extract_host_hwnd(cc: &eframe::CreationContext<'_>) -> isize {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = cc.window_handle()
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            return win32.hwnd.get();
        }
    }
    let _ = cc;
    0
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
pub fn system_ram_gb() -> u32 {
    #[cfg(windows)]
    {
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

#[derive(Debug, Clone, Copy, Default)]
pub struct EmbeddedHotkeys {
    pub toggle_fullscreen: bool,
    pub escape: bool,
}

/// Mantiene acoplada sin bordes la ventana de renderizado de un motor externo (`pid`)
/// exactamente dentro del rectángulo de juego de la ventana de Titanyx.
#[derive(Debug)]
pub struct EmbeddedViewport {
    host_hwnd: isize,
    pid: u32,
    child_hwnd: isize,
    last_rect: Option<(i32, i32, i32, i32)>,
    hidden: bool,
    focused_once: bool,
    prev_f_down: bool,
    prev_f11_down: bool,
    prev_esc_down: bool,
}

impl EmbeddedViewport {
    pub fn new(host_hwnd: isize, pid: u32) -> Self {
        Self {
            host_hwnd,
            pid,
            child_hwnd: 0,
            last_rect: None,
            hidden: false,
            focused_once: false,
            prev_f_down: false,
            prev_f11_down: false,
            prev_esc_down: false,
        }
    }

    /// Detecta pulsaciones de `F` / `F11` (pantalla completa) y `Esc` incluso cuando el foco
    /// de teclado está dentro del motor gráfico embebido (p. ej. PS2).
    pub fn poll_hotkeys(&mut self) -> EmbeddedHotkeys {
        #[cfg(not(windows))]
        {
            return EmbeddedHotkeys::default();
        }
        #[cfg(windows)]
        {
            let fg = unsafe { GetForegroundWindow() } as isize;
            let active = fg != 0 && (fg == self.host_hwnd || (self.child_hwnd != 0 && fg == self.child_hwnd));
            if !active {
                self.prev_f_down = false;
                self.prev_f11_down = false;
                self.prev_esc_down = false;
                return EmbeddedHotkeys::default();
            }
            // Ignorar si Ctrl o Alt están pulsados.
            let ctrl = unsafe { GetAsyncKeyState(0x11) } < 0;
            let alt = unsafe { GetAsyncKeyState(0x12) } < 0;
            let f_down = !ctrl && !alt && (unsafe { GetAsyncKeyState(0x46) } < 0); // 'F'
            let f11_down = unsafe { GetAsyncKeyState(0x7A) } < 0; // VK_F11
            let esc_down = unsafe { GetAsyncKeyState(0x1B) } < 0; // VK_ESCAPE

            let out = EmbeddedHotkeys {
                toggle_fullscreen: (f_down && !self.prev_f_down) || (f11_down && !self.prev_f11_down),
                escape: esc_down && !self.prev_esc_down,
            };
            self.prev_f_down = f_down;
            self.prev_f11_down = f11_down;
            self.prev_esc_down = esc_down;
            out
        }
    }

    pub fn is_attached(&self) -> bool {
        self.child_hwnd != 0
    }

    /// Acopla (si aún no apareció) y sincroniza posición/tamaño con el lienzo de Titanyx.
    /// Devuelve `true` si la ventana de renderizado ya está acoplada y viva.
    pub fn sync(&mut self, host_visible: bool, logical_rect: egui::Rect, pixels_per_point: f32) -> bool {
        #[cfg(not(windows))]
        {
            let _ = (host_visible, logical_rect, pixels_per_point);
            return false;
        }
        #[cfg(windows)]
        {
            if self.host_hwnd == 0 || self.pid == 0 {
                return false;
            }
            if self.child_hwnd != 0 && unsafe { IsWindow(self.child_hwnd as HWND) } == 0 {
                self.child_hwnd = 0;
                self.last_rect = None;
            }
            if self.child_hwnd == 0 {
                if let Some(found) = find_main_render_window(self.pid, self.host_hwnd) {
                    attach_borderless(found, self.host_hwnd);
                    self.child_hwnd = found;
                    self.last_rect = None;
                    self.hidden = false;
                    self.focused_once = false;
                } else {
                    return false;
                }
            }

            let hwnd = self.child_hwnd as HWND;
            let host = self.host_hwnd as HWND;
            let host_iconic = unsafe { IsIconic(host) } != 0;
            let host_shown = unsafe { IsWindowVisible(host) } != 0;
            let too_small = logical_rect.width() < 48.0 || logical_rect.height() < 48.0;

            if !host_visible || host_iconic || !host_shown || too_small {
                if !self.hidden {
                    unsafe { ShowWindow(hwnd, SW_HIDE) };
                    self.hidden = true;
                }
                return true;
            }

            let mut origin = POINT { x: 0, y: 0 };
            if unsafe { ClientToScreen(host, &mut origin) } == 0 {
                return true;
            }
            let x = origin.x + (logical_rect.left() * pixels_per_point).round() as i32;
            let y = origin.y + (logical_rect.top() * pixels_per_point).round() as i32;
            let w = (logical_rect.width() * pixels_per_point).round().max(1.0) as i32;
            let h = (logical_rect.height() * pixels_per_point).round().max(1.0) as i32;
            let target = (x, y, w, h);

            if self.hidden || self.last_rect != Some(target) {
                let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_ASYNCWINDOWPOS;
                unsafe {
                    SetWindowPos(hwnd, HWND_TOP, x, y, w, h, flags);
                    if self.hidden {
                        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    }
                }
                self.last_rect = Some(target);
                self.hidden = false;
            }
            if !self.focused_once {
                unsafe { SetForegroundWindow(hwnd) };
                self.focused_once = true;
            }
            true
        }
    }

    pub fn focus_game(&self) {
        #[cfg(windows)]
        if self.child_hwnd != 0 && !self.hidden {
            unsafe { SetForegroundWindow(self.child_hwnd as HWND) };
        }
    }

    /// Oculta temporalmente la ventana acoplada (p. ej. si se abre un modal encima).
    pub fn set_hidden(&mut self, hide: bool) {
        #[cfg(windows)]
        if self.child_hwnd != 0 && self.hidden != hide {
            unsafe { ShowWindow(self.child_hwnd as HWND, if hide { SW_HIDE } else { SW_SHOWNOACTIVATE }) };
            self.hidden = hide;
        }
    }

    /// Solicita un cierre ordenado (`WM_CLOSE`) para que PCSX2/Dolphin guarde la Memory Card antes de salir.
    pub fn request_graceful_close(&self) -> bool {
        #[cfg(windows)]
        if self.child_hwnd != 0 && unsafe { IsWindow(self.child_hwnd as HWND) } != 0 {
            return unsafe { PostMessageW(self.child_hwnd as HWND, WM_CLOSE, 0, 0) } != 0;
        }
        false
    }
}

#[cfg(windows)]
fn attach_borderless(child_raw: isize, host_raw: isize) {
    let hwnd = child_raw as HWND;
    // SAFETY: manipulamos únicamente la ventana recién lanzada perteneciente al proceso hijo de Titanyx.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let strip = WS_CAPTION
            | WS_THICKFRAME
            | WS_MINIMIZEBOX
            | WS_MAXIMIZEBOX
            | WS_SYSMENU
            | WS_BORDER
            | WS_DLGFRAME;
        let new_style = (style & !strip) | WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS;
        SetWindowLongPtrW(hwnd, GWL_STYLE, new_style as isize);

        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let ex_strip = WS_EX_APPWINDOW | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_DLGMODALFRAME;
        let new_ex = (ex & !ex_strip) | WS_EX_TOOLWINDOW;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex as isize);

        // Asignar Titanyx como propietario: sin icono extra en la barra de tareas y sin bloqueos cross-process de SetParent.
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, host_raw);

        SetWindowPos(
            hwnd,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

#[cfg(windows)]
struct SearchCtx {
    pid: u32,
    host_hwnd: isize,
    best_hwnd: isize,
    best_area: i64,
}

#[cfg(windows)]
fn find_main_render_window(pid: u32, host_hwnd: isize) -> Option<isize> {
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam as *mut SearchCtx) };
        if hwnd as isize == ctx.host_hwnd {
            return 1;
        }
        let mut win_pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut win_pid) };
        if win_pid != ctx.pid {
            return 1;
        }
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        if !unsafe { GetWindow(hwnd, GW_OWNER) }.is_null() {
            return 1;
        }
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if unsafe { GetWindowRect(hwnd, &mut r) } == 0 {
            return 1;
        }
        let w = i64::from(r.right - r.left);
        let h = i64::from(r.bottom - r.top);
        if w < 160 || h < 120 {
            return 1;
        }
        let area = w * h;
        if area > ctx.best_area {
            ctx.best_area = area;
            ctx.best_hwnd = hwnd as isize;
        }
        1
    }

    let mut ctx = SearchCtx { pid, host_hwnd, best_hwnd: 0, best_area: 0 };
    unsafe { EnumWindows(Some(enum_proc), (&mut ctx as *mut SearchCtx) as LPARAM) };
    (ctx.best_hwnd != 0).then_some(ctx.best_hwnd)
}
