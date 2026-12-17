use glow::HasContext as _;
use std::ptr;

pub struct PlayerTexture {
    tex: glow::Texture,
    fbo: glow::Framebuffer,
    tex_id: Option<egui::TextureId>,
    pixels: [i32; 2],
    pub(super) rendered: u64,
}

impl PlayerTexture {
    pub fn new(pixels: [i32; 2], painter: &egui_glow::Painter) -> Self {
        let gl = painter.gl().as_ref();
        // SAFETY: This is pretty bog-standard OpenGL
        unsafe {
            let tex = gl.create_texture().expect("failed to create fbo texture");
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            Self::allocate(gl, pixels);
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );

            let fbo = gl.create_framebuffer().expect("failed to create fbo");
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(tex),
                0,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);

            log::debug!("mpv target created {tex:?} {fbo:?} {pixels:?}");
            Self {
                tex,
                fbo,
                tex_id: None,
                rendered: 0,
                pixels,
            }
        }
    }

    fn allocate(gl: &glow::Context, [w, h]: [i32; 2]) {
        // SAFETY: called only from the paint callback with our texture bound.
        unsafe {
            gl.tex_image_2d(
                glow::TEXTURE_2D, 0, glow::RGB as i32, w, h, 0,
                glow::RGB, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None),
            );
        }
    }

    pub fn resize(&mut self, pixels: [i32; 2], painter: &egui_glow::Painter) {
        if self.pixels == pixels {
            return;
        }
        // Replacing the storage keeps both the FBO attachment and egui ID valid.
        let gl = painter.gl();
        // SAFETY: the original GL context is current throughout the callback.
        unsafe { gl.bind_texture(glow::TEXTURE_2D, Some(self.tex)) };
        Self::allocate(gl, pixels);
        self.pixels = pixels;
        log::debug!("mpv target resized {:?} {pixels:?}", self.tex);
    }

    pub fn destroy(self, gl: &glow::Context) {
        // SAFETY: on_exit runs before the glow painter destroys its textures.
        unsafe {
            gl.delete_framebuffer(self.fbo);
            if self.tex_id.is_none() {
                gl.delete_texture(self.tex);
            }
        }
        log::debug!("mpv target detached {:?} {:?}, painter owns {:?}", self.tex, self.fbo, self.tex_id);
    }

    pub unsafe fn mpv_render(&mut self, ctx: *mut libmpv_sys::mpv_render_context) {
        // SAFETY: We're following the documentation for how to call this API in render.h,
        //         as demonstrated by the SDL example program. We also depend on the correctness
        //         of the layouts in libmpv_sys.
        unsafe {
            let mut fbo_param = libmpv_sys::mpv_opengl_fbo {
                fbo: self.fbo.0.get().cast_signed(),
                w: self.pixels[0],
                h: self.pixels[1],
                internal_format: glow::RGB as i32,
            };
            let fbo_param_p: *mut libmpv_sys::mpv_opengl_fbo = &mut fbo_param;
            // Note: we need to flip for OpenGL, but this is done by egui_glow for us.
            let mut flip_y_param = 0i32;
            let flip_y_param_p: *mut i32 = &mut flip_y_param;
            let mut params_pack = [
                // Pass the FBO to draw to, already linked with our texture.
                libmpv_sys::mpv_render_param {
                    type_: libmpv_sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_FBO,
                    data: fbo_param_p.cast(),
                },
                libmpv_sys::mpv_render_param {
                    type_: libmpv_sys::mpv_render_param_type_MPV_RENDER_PARAM_FLIP_Y,
                    data: flip_y_param_p.cast(),
                },
                // Terminator
                libmpv_sys::mpv_render_param {
                    type_: libmpv_sys::mpv_render_param_type_MPV_RENDER_PARAM_INVALID,
                    data: ptr::null_mut(),
                },
            ];
            if libmpv_sys::mpv_render_context_render(ctx, &mut params_pack[0]) >= 0 {
                self.rendered = self.rendered.wrapping_add(1);
            }
        }
    }

    pub fn set_tex_id(&mut self, tex_id: egui::TextureId) {
        debug_assert!(self.tex_id.is_none());
        log::debug!("mpv target registered {:?} {tex_id:?}", self.tex);
        self.tex_id = Some(tex_id);
    }

    pub fn tex_id(&self) -> Option<egui::TextureId> {
        self.tex_id
    }

    pub fn tex(&self) -> glow::Texture {
        self.tex
    }

    pub fn pixels(&self) -> [i32; 2] {
        self.pixels
    }
}
