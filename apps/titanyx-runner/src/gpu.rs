//! Dibujo por GPU para los núcleos que lo piden (PS2, GameCube, Wii…).
//!
//! El núcleo dibuja con OpenGL en un framebuffer propio de Titanyx, dentro de
//! una ventana SDL que nunca se muestra. Al terminar cada frame, la GPU copia
//! la imagen (ya derecha y sin transparencia) a un búfer que se lee en el
//! frame siguiente: así la CPU nunca se queda esperando a la GPU.
//!
//! Los núcleos recuerdan qué dejaron enlazado en el contexto, de modo que todo
//! lo que se toca aquí se guarda y se restaura.

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Context as _, anyhow};
use glow::HasContext;
use sdl3::VideoSubsystem;
use sdl3::video::{GLContext, GLProfile, Window};
use titanyx_ipc::shm::{MAX_FB_HEIGHT, MAX_FB_WIDTH};
use titanyx_libretro::ffi::{
    RETRO_HW_CONTEXT_OPENGL, RETRO_HW_CONTEXT_OPENGL_CORE, retro_hw_render_callback,
    retro_proc_address_t,
};

/// Framebuffer donde debe dibujar el núcleo. Los callbacks de libretro no
/// llevan contexto y hay un solo núcleo por proceso: basta con un global.
static RENDER_FRAMEBUFFER: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn current_framebuffer() -> usize {
    RENDER_FRAMEBUFFER.load(Ordering::Relaxed) as usize
}

unsafe extern "C" fn proc_address(symbol: *const c_char) -> retro_proc_address_t {
    // SAFETY: el núcleo pasa un nombre terminado en nulo y el contexto está activo.
    unsafe { sdl3::sys::video::SDL_GL_GetProcAddress(symbol) }
}

/// Lo que el núcleo usa para dibujar.
struct RenderTarget {
    framebuffer: glow::Framebuffer,
    color: glow::Texture,
    depth: Option<glow::Renderbuffer>,
    size: (u32, u32),
}

/// Copia de la imagen lista para leerse, con dos búferes que se turnan.
struct Output {
    framebuffer: glow::Framebuffer,
    color: glow::Renderbuffer,
    size: (u32, u32),
    buffers: [glow::Buffer; 2],
    next: usize,
    /// Hay una imagen en camino en el búfer contrario a `next`.
    pending: bool,
}

pub struct GpuContext {
    gl: glow::Context,
    render: RenderTarget,
    output: Option<Output>,
    stencil: bool,
    /// OpenGL dibuja de abajo arriba; algunos núcleos ya lo entregan al revés.
    bottom_left_origin: bool,
    // El contexto se destruye antes que su ventana: el orden importa.
    _context: GLContext,
    _window: Window,
}

impl std::fmt::Debug for GpuContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuContext")
            .field("size", &self.render.size)
            .finish_non_exhaustive()
    }
}

impl GpuContext {
    /// Crea el contexto que pide el núcleo y rellena sus dos funciones. Queda
    /// activo en este hilo.
    pub fn create(
        video: &VideoSubsystem,
        request: &mut retro_hw_render_callback,
    ) -> anyhow::Result<Self> {
        let profile = match request.context_type {
            RETRO_HW_CONTEXT_OPENGL_CORE => GLProfile::Core,
            RETRO_HW_CONTEXT_OPENGL => GLProfile::Compatibility,
            other => return Err(anyhow!("contexto gráfico no soportado: {other}")),
        };
        let (window, context) = create_window(
            video,
            profile,
            (request.version_major, request.version_minor),
        )?;
        // SAFETY: el contexto acaba de activarse en este hilo.
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                video
                    .gl_get_proc_address(name)
                    .map_or(std::ptr::null(), |f| f as *const c_void)
            })
        };
        // SAFETY: contexto activo; los objetos se crean y configuran aquí mismo.
        let render = unsafe {
            let version = gl.get_parameter_string(glow::VERSION);
            let renderer = gl.get_parameter_string(glow::RENDERER);
            tracing::info!(%version, %renderer, "contexto OpenGL creado para el núcleo");
            RenderTarget {
                framebuffer: gl.create_framebuffer().map_err(|e| anyhow!(e))?,
                color: gl.create_texture().map_err(|e| anyhow!(e))?,
                depth: if request.depth {
                    Some(gl.create_renderbuffer().map_err(|e| anyhow!(e))?)
                } else {
                    None
                },
                size: (0, 0),
            }
        };
        RENDER_FRAMEBUFFER.store(render.framebuffer.0.get(), Ordering::Relaxed);
        request.get_current_framebuffer = Some(current_framebuffer);
        request.get_proc_address = Some(proc_address);
        Ok(Self {
            gl,
            render,
            output: None,
            stencil: request.stencil,
            bottom_left_origin: request.bottom_left_origin,
            _context: context,
            _window: window,
        })
    }

    /// Asegura que el framebuffer del núcleo mide al menos esto. Conserva el
    /// mismo identificador, así que el núcleo no se entera del cambio.
    pub fn ensure_size(&mut self, width: u32, height: u32) -> anyhow::Result<()> {
        let size = (
            width.max(self.render.size.0).max(1),
            height.max(self.render.size.1).max(1),
        );
        if size == self.render.size {
            return Ok(());
        }
        let (w, h) = (size.0 as i32, size.1 as i32);
        let gl = &self.gl;
        // SAFETY: contexto activo en este hilo; se restaura lo que se enlaza.
        let status = unsafe {
            let saved = SavedState::capture(gl);
            let texture = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
            let renderbuffer = gl.get_parameter_i32(glow::RENDERBUFFER_BINDING);

            gl.bind_texture(glow::TEXTURE_2D, Some(self.render.color));
            // Con un búfer de subida enlazado, OpenGL leería de él en vez de
            // reservar la textura vacía.
            let unpack = gl.get_parameter_i32(glow::PIXEL_UNPACK_BUFFER_BINDING);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            allocate_texture(gl, w, h);
            gl.bind_buffer(
                glow::PIXEL_UNPACK_BUFFER,
                name(unpack).map(glow::NativeBuffer),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.render.framebuffer));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(self.render.color),
                0,
            );
            if let Some(depth) = self.render.depth {
                let (format, attachment) = if self.stencil {
                    (glow::DEPTH24_STENCIL8, glow::DEPTH_STENCIL_ATTACHMENT)
                } else {
                    (glow::DEPTH_COMPONENT24, glow::DEPTH_ATTACHMENT)
                };
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
                gl.renderbuffer_storage(glow::RENDERBUFFER, format, w, h);
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    attachment,
                    glow::RENDERBUFFER,
                    Some(depth),
                );
            }
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);

            gl.bind_texture(glow::TEXTURE_2D, name(texture).map(glow::NativeTexture));
            gl.bind_renderbuffer(
                glow::RENDERBUFFER,
                name(renderbuffer).map(glow::NativeRenderbuffer),
            );
            saved.restore(gl);
            status
        };
        if status != glow::FRAMEBUFFER_COMPLETE {
            return Err(anyhow!("framebuffer de {w}×{h} incompleto (0x{status:X})"));
        }
        self.render.size = size;
        tracing::info!(ancho = w, alto = h, "framebuffer del núcleo listo");
        Ok(())
    }

    /// El núcleo terminó un frame de `width`×`height`: encarga su copia y deja
    /// en `frame` la del anterior (4 bytes por píxel). `None` si aún no hay.
    pub fn capture(
        &mut self,
        width: u32,
        height: u32,
        bgra: bool,
        frame: &mut Vec<u8>,
    ) -> Option<(u32, u32)> {
        let (width, height) = (
            width.min(self.render.size.0),
            height.min(self.render.size.1),
        );
        if width == 0 || height == 0 {
            return None;
        }
        let size = fit_output(width, height);
        // SAFETY: contexto activo en este hilo; `SavedState` deja todo como estaba.
        unsafe {
            let saved = SavedState::capture(&self.gl);
            if self.output.as_ref().is_none_or(|o| o.size != size) {
                self.recreate_output(size);
            }
            let gl = &self.gl;
            let result = self.output.as_mut().and_then(|output| {
                // Copia en la GPU: endereza, reduce si no cabe y quita el alfa.
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.render.framebuffer));
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(output.framebuffer));
                gl.disable(glow::SCISSOR_TEST);
                let (w, h) = (width as i32, height as i32);
                let (ow, oh) = (size.0 as i32, size.1 as i32);
                let (dst_top, dst_bottom) = if self.bottom_left_origin {
                    (oh, 0)
                } else {
                    (0, oh)
                };
                let filter = if (w, h) == (ow, oh) {
                    glow::NEAREST
                } else {
                    glow::LINEAR
                };
                gl.blit_framebuffer(
                    0,
                    0,
                    w,
                    h,
                    0,
                    dst_top,
                    ow,
                    dst_bottom,
                    glow::COLOR_BUFFER_BIT,
                    filter,
                );

                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(output.framebuffer));
                gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(output.buffers[output.next]));
                gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
                gl.pixel_store_i32(glow::PACK_ROW_LENGTH, 0);
                let format = if bgra { glow::BGRA } else { glow::RGBA };
                gl.read_pixels(
                    0,
                    0,
                    ow,
                    oh,
                    format,
                    glow::UNSIGNED_BYTE,
                    glow::PixelPackData::BufferOffset(0),
                );

                output.next ^= 1;
                let had_pending = std::mem::replace(&mut output.pending, true);
                if had_pending {
                    read_buffer(gl, output.buffers[output.next], size, frame)
                } else {
                    None
                }
            });
            saved.restore(&self.gl);
            result
        }
    }

    /// Recoge la última copia encargada. Se usa cuando el núcleo repite imagen
    /// (juegos a 30 fps): así no llega con un frame de retraso.
    pub fn finish_pending(&mut self, frame: &mut Vec<u8>) -> Option<(u32, u32)> {
        let output = self.output.as_mut().filter(|o| o.pending)?;
        output.pending = false;
        // SAFETY: contexto activo en este hilo; `SavedState` deja todo como estaba.
        unsafe {
            let saved = SavedState::capture(&self.gl);
            let result = read_buffer(
                &self.gl,
                output.buffers[output.next ^ 1],
                output.size,
                frame,
            );
            saved.restore(&self.gl);
            result
        }
    }

    /// # Safety
    /// Contexto activo. Deja enlaces cambiados: quien llama los restaura.
    unsafe fn recreate_output(&mut self, size: (u32, u32)) {
        let gl = &self.gl;
        // SAFETY: lo garantiza quien llama.
        unsafe {
            if let Some(old) = self.output.take() {
                gl.delete_framebuffer(old.framebuffer);
                gl.delete_renderbuffer(old.color);
                old.buffers.into_iter().for_each(|b| gl.delete_buffer(b));
            }
            let created = (|| -> Result<Output, String> {
                let framebuffer = gl.create_framebuffer()?;
                let color = gl.create_renderbuffer()?;
                let renderbuffer = gl.get_parameter_i32(glow::RENDERBUFFER_BINDING);
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(color));
                // Sin canal alfa: al leerlo, todos los píxeles salen opacos.
                gl.renderbuffer_storage(
                    glow::RENDERBUFFER,
                    glow::RGB8,
                    size.0 as i32,
                    size.1 as i32,
                );
                gl.bind_renderbuffer(
                    glow::RENDERBUFFER,
                    name(renderbuffer).map(glow::NativeRenderbuffer),
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::RENDERBUFFER,
                    Some(color),
                );
                let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                if status != glow::FRAMEBUFFER_COMPLETE {
                    return Err(format!("búfer de lectura incompleto (0x{status:X})"));
                }
                let buffers = [gl.create_buffer()?, gl.create_buffer()?];
                for buffer in buffers {
                    gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(buffer));
                    gl.buffer_data_size(
                        glow::PIXEL_PACK_BUFFER,
                        byte_len(size) as i32,
                        glow::STREAM_READ,
                    );
                }
                Ok(Output {
                    framebuffer,
                    color,
                    size,
                    buffers,
                    next: 0,
                    pending: false,
                })
            })();
            match created {
                Ok(output) => self.output = Some(output),
                Err(error) => tracing::error!(%error, "no se pudo preparar la lectura de imagen"),
            }
        }
    }
}

/// Prueba primero con la versión más alta: es compatible con lo que pide el
/// núcleo y le da acceso a funciones que lo hacen más rápido.
fn create_window(
    video: &VideoSubsystem,
    profile: GLProfile,
    requested: (u32, u32),
) -> anyhow::Result<(Window, GLContext)> {
    let requested = (requested.0.clamp(1, 4) as u8, requested.1.min(6) as u8);
    let newer = [(4, 6), (4, 5), (4, 3)]
        .into_iter()
        .filter(|v| *v > requested);
    let mut last_error = None;
    for (major, minor) in newer.chain([requested]) {
        let attributes = video.gl_attr();
        attributes.set_context_profile(profile);
        attributes.set_context_version(major, minor);
        let window = video
            .window("Titanyx", 64, 64)
            .opengl()
            .hidden()
            .build()
            .context("ventana OpenGL oculta")?;
        match window.gl_create_context() {
            Ok(context) => {
                window
                    .gl_make_current(&context)
                    .context("activar el contexto OpenGL")?;
                return Ok((window, context));
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(anyhow!(
        "la GPU no admite OpenGL {}.{}: {last_error:?}",
        requested.0,
        requested.1
    ))
}

/// Tamaño de salida: el del juego, o menos si no cabe en la memoria compartida.
fn fit_output(width: u32, height: u32) -> (u32, u32) {
    let scale = (f64::from(MAX_FB_WIDTH) / f64::from(width))
        .min(f64::from(MAX_FB_HEIGHT) / f64::from(height))
        .min(1.0);
    let fit = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
    (fit(width), fit(height))
}

fn byte_len((width, height): (u32, u32)) -> usize {
    width as usize * height as usize * 4
}

fn name(value: i32) -> Option<std::num::NonZeroU32> {
    std::num::NonZeroU32::new(value as u32)
}

/// # Safety
/// Contexto activo y `buffer` de al menos `byte_len(size)` bytes.
unsafe fn read_buffer(
    gl: &glow::Context,
    buffer: glow::Buffer,
    size: (u32, u32),
    frame: &mut Vec<u8>,
) -> Option<(u32, u32)> {
    let len = byte_len(size);
    // SAFETY: lo garantiza quien llama; el puntero solo se usa mientras está mapeado.
    unsafe {
        gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(buffer));
        let data = gl.map_buffer_range(glow::PIXEL_PACK_BUFFER, 0, len as i32, glow::MAP_READ_BIT);
        if data.is_null() {
            return None;
        }
        frame.clear();
        frame.extend_from_slice(std::slice::from_raw_parts(data, len));
        gl.unmap_buffer(glow::PIXEL_PACK_BUFFER);
    }
    Some(size)
}

/// Estado de OpenGL que se modifica al copiar la imagen.
struct SavedState {
    draw_framebuffer: i32,
    read_framebuffer: i32,
    pack_buffer: i32,
    pack_alignment: i32,
    pack_row_length: i32,
    scissor: bool,
}

impl SavedState {
    /// # Safety
    /// Contexto activo en este hilo.
    unsafe fn capture(gl: &glow::Context) -> Self {
        // SAFETY: lo garantiza quien llama.
        unsafe {
            Self {
                draw_framebuffer: gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING),
                read_framebuffer: gl.get_parameter_i32(glow::READ_FRAMEBUFFER_BINDING),
                pack_buffer: gl.get_parameter_i32(glow::PIXEL_PACK_BUFFER_BINDING),
                pack_alignment: gl.get_parameter_i32(glow::PACK_ALIGNMENT),
                pack_row_length: gl.get_parameter_i32(glow::PACK_ROW_LENGTH),
                scissor: gl.is_enabled(glow::SCISSOR_TEST),
            }
        }
    }

    /// # Safety
    /// Contexto activo en este hilo.
    unsafe fn restore(self, gl: &glow::Context) {
        // SAFETY: lo garantiza quien llama.
        unsafe {
            gl.bind_framebuffer(
                glow::DRAW_FRAMEBUFFER,
                name(self.draw_framebuffer).map(glow::NativeFramebuffer),
            );
            gl.bind_framebuffer(
                glow::READ_FRAMEBUFFER,
                name(self.read_framebuffer).map(glow::NativeFramebuffer),
            );
            gl.bind_buffer(
                glow::PIXEL_PACK_BUFFER,
                name(self.pack_buffer).map(glow::NativeBuffer),
            );
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, self.pack_alignment);
            gl.pixel_store_i32(glow::PACK_ROW_LENGTH, self.pack_row_length);
            if self.scissor {
                gl.enable(glow::SCISSOR_TEST);
            }
        }
    }
}

/// Reserva la textura enlazada, sin datos iniciales. No es `tex_storage_2d`
/// porque cambia de tamaño si el núcleo sube la resolución.
///
/// # Safety
/// Contexto activo y una textura 2D enlazada.
unsafe fn allocate_texture(gl: &glow::Context, width: i32, height: i32) {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            width,
            height,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        // Sin mipmaps, el filtro por defecto dejaría la textura incompleta.
        for filter in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, filter, glow::LINEAR as i32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fit_output;

    #[test]
    fn output_keeps_the_shape_and_fits_the_shared_memory() {
        assert_eq!(fit_output(640, 448), (640, 448));
        assert_eq!(fit_output(1280, 896), (1280, 896));
        // PS2 a 4x no cabe: se reduce sin deformar.
        assert_eq!(fit_output(2560, 1792), (1920, 1344));
        assert_eq!(fit_output(1920, 1440), (1920, 1440));
    }
}
