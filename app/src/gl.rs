//! The few functions of the graphics libraries that are used, as they are.
#![allow(non_snake_case, clippy::too_many_arguments)]
use std::ffi::{CStr, CString, c_char, c_int, c_void};

pub type P = *mut c_void;

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetPlatformDisplay(platform: u32, native: P, attributes: *const isize) -> P;
    fn eglInitialize(display: P, major: *mut c_int, minor: *mut c_int) -> u32;
    fn eglBindAPI(api: u32) -> u32;
    fn eglChooseConfig(display: P, attributes: *const c_int, configs: *mut P, size: c_int, count: *mut c_int) -> u32;
    fn eglCreateContext(display: P, config: P, share: P, attributes: *const c_int) -> P;
    fn eglCreatePlatformWindowSurface(display: P, config: P, window: P, attributes: *const isize) -> P;
    fn eglMakeCurrent(display: P, draw: P, read: P, context: P) -> u32;
    fn eglSwapInterval(display: P, interval: c_int) -> u32;
    fn eglSwapBuffers(display: P, surface: P) -> u32;
    fn eglQuerySurface(display: P, surface: P, attribute: c_int, value: *mut c_int) -> u32;
    fn eglQueryString(display: P, name: c_int) -> *const c_char;
    fn eglGetProcAddress(name: *const c_char) -> P;
    fn eglGetCurrentDisplay() -> P;
    fn eglDestroySurface(display: P, surface: P) -> u32;
    fn eglDestroyContext(display: P, context: P) -> u32;
    fn eglTerminate(display: P) -> u32;
    fn eglReleaseThread() -> u32;
    fn eglGetError() -> c_int;
}

#[link(name = "wayland-egl")]
unsafe extern "C" {
    fn wl_egl_window_create(surface: P, width: c_int, height: c_int) -> P;
    fn wl_egl_window_resize(window: P, width: c_int, height: c_int, dx: c_int, dy: c_int);
    fn wl_egl_window_destroy(window: P);
}

#[link(name = "GLESv2")]
unsafe extern "C" {
    pub fn glViewport(x: c_int, y: c_int, w: c_int, h: c_int);
    pub fn glScissor(x: c_int, y: c_int, w: c_int, h: c_int);
    pub fn glEnable(cap: u32);
    pub fn glDisable(cap: u32);
    pub fn glClearColor(r: f32, g: f32, b: f32, a: f32);
    pub fn glClear(mask: u32);
    pub fn glBlendFunc(source: u32, target: u32);
    pub fn glGenTextures(n: c_int, names: *mut u32);
    pub fn glDeleteTextures(n: c_int, names: *const u32);
    pub fn glBindTexture(target: u32, name: u32);
    pub fn glActiveTexture(unit: u32);
    pub fn glTexStorage2D(target: u32, levels: c_int, format: u32, w: c_int, h: c_int);
    pub fn glTexSubImage2D(target: u32, level: c_int, x: c_int, y: c_int, w: c_int, h: c_int, format: u32, kind: u32, data: *const c_void);
    pub fn glTexParameteri(target: u32, name: u32, value: c_int);
    pub fn glPixelStorei(name: u32, value: c_int);
    pub fn glGenVertexArrays(n: c_int, names: *mut u32);
    pub fn glBindVertexArray(name: u32);
    pub fn glGenBuffers(n: c_int, names: *mut u32);
    pub fn glBindBuffer(target: u32, name: u32);
    pub fn glBufferData(target: u32, size: isize, data: *const c_void, usage: u32);
    pub fn glEnableVertexAttribArray(index: u32);
    pub fn glVertexAttribPointer(index: u32, size: c_int, kind: u32, normalized: u8, stride: c_int, at: *const c_void);
    pub fn glVertexAttribDivisor(index: u32, divisor: u32);
    pub fn glDrawArrays(mode: u32, first: c_int, count: c_int);
    pub fn glDrawArraysInstanced(mode: u32, first: c_int, count: c_int, instances: c_int);
    pub fn glUseProgram(program: u32);
    pub fn glDeleteProgram(program: u32);
    pub fn glUniform1i(place: c_int, v: c_int);
    pub fn glUniform1f(place: c_int, v: f32);
    pub fn glUniform2f(place: c_int, a: f32, b: f32);
    pub fn glUniform4f(place: c_int, a: f32, b: f32, c: f32, d: f32);
    pub fn glUniform4fv(place: c_int, count: c_int, v: *const f32);
    pub fn glFenceSync(what: u32, flags: u32) -> P;
    pub fn glClientWaitSync(sync: P, flags: u32, most: u64) -> u32;
    pub fn glDeleteSync(sync: P);
    fn glGetError() -> u32;
    #[cfg(test)]
    pub fn glReadPixels(x: c_int, y: c_int, w: c_int, h: c_int, format: u32, kind: u32, to: *mut c_void);
    fn glGetUniformLocation(program: u32, name: *const c_char) -> c_int;
    fn glCreateShader(kind: u32) -> u32;
    fn glShaderSource(shader: u32, count: c_int, text: *const *const c_char, sizes: *const c_int);
    fn glCompileShader(shader: u32);
    fn glGetShaderiv(shader: u32, name: u32, value: *mut c_int);
    fn glGetShaderInfoLog(shader: u32, most: c_int, size: *mut c_int, text: *mut c_char);
    fn glCreateProgram() -> u32;
    fn glAttachShader(program: u32, shader: u32);
    fn glLinkProgram(program: u32);
    fn glGetProgramiv(program: u32, name: u32, value: *mut c_int);
    fn glDeleteShader(shader: u32);
}

pub const TEXTURE_2D: u32 = 0x0DE1;
pub const TEXTURE0: u32 = 0x84C0;
pub const R8: u32 = 0x8229;
pub const RG8: u32 = 0x822B;
pub const RG32F: u32 = 0x8230;
pub const R16F: u32 = 0x822D;
pub const RGBA8: u32 = 0x8058;
pub const RED: u32 = 0x1903;
pub const RG: u32 = 0x8227;
pub const RGBA: u32 = 0x1908;
pub const BYTE: u32 = 0x1401;
pub const FLOAT: u32 = 0x1406;
pub const LINEAR: c_int = 0x2601;
pub const NEAREST: c_int = 0x2600;
pub const CLAMP: c_int = 0x812F;
pub const ROW_LENGTH: u32 = 0x0CF2;
pub const ALIGNMENT: u32 = 0x0CF5;
pub const TRIANGLES: u32 = 4;
pub const STRIP: u32 = 5;
pub const BLEND: u32 = 0x0BE2;
pub const SCISSOR: u32 = 0x0C11;
pub const COLOR: u32 = 0x4000;
pub const ONE: u32 = 1;
pub const LESS_ALPHA: u32 = 0x0303;
pub const ARRAY: u32 = 0x8892;
pub const STREAM: u32 = 0x88E0;

/// A program, and where its uniforms are.
pub struct Program(pub u32);
impl Program {
    pub fn new(vertex: &str, fragment: &str) -> Self {
        unsafe {
            let program = glCreateProgram();
            for (kind, text) in [(0x8B31, vertex), (0x8B30, fragment)] {
                let shader = glCreateShader(kind);
                let text = CString::new(format!("#version 310 es\nprecision highp float;\nprecision highp int;\n{text}")).unwrap();
                glShaderSource(shader, 1, &text.as_ptr(), std::ptr::null());
                glCompileShader(shader);
                let mut fine = 0;
                glGetShaderiv(shader, 0x8B81, &mut fine);
                if fine == 0 {
                    let mut log = [0u8; 2048];
                    glGetShaderInfoLog(shader, 2047, std::ptr::null_mut(), log.as_mut_ptr().cast());
                    panic!("shader: {}", CStr::from_ptr(log.as_ptr().cast()).to_string_lossy());
                }
                glAttachShader(program, shader);
                glDeleteShader(shader);
            }
            glLinkProgram(program);
            let mut fine = 0;
            glGetProgramiv(program, 0x8B82, &mut fine);
            assert!(fine != 0, "the shaders don't fit together");
            Self(program)
        }
    }
    pub fn at(&self, name: &str) -> c_int { let name = CString::new(name).unwrap(); unsafe { glGetUniformLocation(self.0, name.as_ptr()) } }
}

/// One colour all over the window.
pub fn fill(w: i32, h: i32, c: [f32; 3]) { unsafe { glViewport(0, 0, w, h); glClearColor(c[0], c[1], c[2], 1.0); glClear(0x4000) } }

pub fn texture(format: u32, w: i32, h: i32, filter: c_int) -> u32 {
    let mut name = 0;
    unsafe {
        glGenTextures(1, &mut name);
        glBindTexture(TEXTURE_2D, name);
        glTexStorage2D(TEXTURE_2D, 1, format, w, h);
        for (what, how) in [(0x2801, filter), (0x2800, filter), (0x2802, CLAMP), (0x2803, CLAMP)] { glTexParameteri(TEXTURE_2D, what, how) }
    }
    name
}

fn asked<F: Copy>(name: &CStr) -> Option<F> { const { assert!(size_of::<F>() == size_of::<P>()) } let f = unsafe { eglGetProcAddress(name.as_ptr()) }; (!f.is_null()).then(|| unsafe { std::mem::transmute_copy(&f) }) }
/// Memory that some device lends, as a picture without any order of its own: `kind` is what
/// each of its points is made of, `row` how many bytes its lines are apart.
pub fn image(lent: i32, w: i32, h: i32, kind: i32, row: i32) -> Result<P, String> {
    let make: unsafe extern "C" fn(P, P, u32, P, *const c_int) -> P = asked(c"eglCreateImageKHR").ok_or("no lent pictures")?;
    let said = [0x3057, w, 0x3056, h, 0x3271, kind, 0x3272, lent, 0x3273, 0, 0x3274, row, 0x3443, 0, 0x3444, 0, 0x3038];
    let i = unsafe { make(eglGetCurrentDisplay(), std::ptr::null_mut(), 0x3270, std::ptr::null_mut(), said.as_ptr()) };
    if i.is_null() { Err(format!("the chip doesn't take it ({:#x})", unsafe { eglGetError() })) } else { Ok(i) }
}
pub fn drop_image(image: P) { if let Some(f) = asked::<unsafe extern "C" fn(P, P) -> u32>(c"eglDestroyImageKHR") { unsafe { f(eglGetCurrentDisplay(), image); } } }
pub fn texture_of(image: P) -> Option<u32> {
    let bind: unsafe extern "C" fn(u32, P) = asked(c"glEGLImageTargetTexture2DOES")?;
    let mut name = 0;
    unsafe {
        while glGetError() != 0 {}
        glGenTextures(1, &mut name);
        glBindTexture(TEXTURE_2D, name);
        bind(TEXTURE_2D, image);
        if glGetError() != 0 { glDeleteTextures(1, &name); return None }
        for (what, how) in [(0x2801, LINEAR), (0x2800, LINEAR), (0x2802, CLAMP), (0x2803, CLAMP)] { glTexParameteri(TEXTURE_2D, what, how) }
    }
    Some(name)
}

/// The window's own drawing surface.
pub struct Screen { display: P, context: P, surface: P, window: P, damage: Option<unsafe extern "C" fn(P, P, *const c_int, c_int) -> u32>, partial: Option<unsafe extern "C" fn(P, P, *const c_int, c_int) -> u32>, aged: bool, size: (i32, i32) }

impl Screen {
    /// `display` and `surface` are the Wayland objects.
    pub fn new(display: P, surface: P, w: i32, h: i32) -> Result<Self, String> {
        unsafe {
            let d = eglGetPlatformDisplay(0x31D8, display, std::ptr::null());
            let fail = |what: &str| format!("{what} ({:#x})", eglGetError());
            if d.is_null() || eglInitialize(d, std::ptr::null_mut(), std::ptr::null_mut()) == 0 { return Err(fail("no graphics")) }
            eglBindAPI(0x30A0);
            let wish = [0x3033, 4, 0x3040, 0x40, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, 0x3038];
            let (mut config, mut count) = (std::ptr::null_mut(), 0);
            if eglChooseConfig(d, wish.as_ptr(), &mut config, 1, &mut count) == 0 || count == 0 { return Err(fail("no format")) }
            let context = eglCreateContext(d, config, std::ptr::null_mut(), [0x3098, 3, 0x30FB, 1, 0x3038].as_ptr());
            if context.is_null() { return Err(fail("no context")) }
            let window = wl_egl_window_create(surface, w, h);
            let egl = eglCreatePlatformWindowSurface(d, config, window.cast(), std::ptr::null());
            if egl.is_null() || eglMakeCurrent(d, egl, egl, context) == 0 { return Err(fail("no surface")) }
            // The window decides when a picture goes: the swap never waits.
            eglSwapInterval(d, 0);
            let has = CStr::from_ptr(eglQueryString(d, 0x3055)).to_string_lossy().into_owned();
            let get = |ext: &str, name: &CStr| if has.contains(ext) { eglGetProcAddress(name.as_ptr()) } else { std::ptr::null_mut() };
            let damage = get("EGL_KHR_swap_buffers_with_damage", c"eglSwapBuffersWithDamageKHR");
            let partial = get("EGL_KHR_partial_update", c"eglSetDamageRegionKHR");
            Ok(Self { display: d, context, surface: egl, window, damage: std::mem::transmute::<P, Option<_>>(damage), partial: std::mem::transmute::<P, Option<_>>(partial), aged: has.contains("EGL_EXT_buffer_age") || has.contains("EGL_KHR_partial_update"), size: (w, h) })
        }
    }
    pub fn resize(&mut self, w: i32, h: i32) { if self.size != (w, h) { self.size = (w, h); unsafe { wl_egl_window_resize(self.window, w, h, 0, 0) } } }
    /// How many swaps ago what this buffer holds was drawn. 0: nothing to keep.
    pub fn age(&self) -> i32 { let mut age = 0; if self.aged { unsafe { eglQuerySurface(self.display, self.surface, 0x313D, &mut age); } } age }
    /// Tells the chip, before drawing, that nothing else will change.
    pub fn only(&self, rects: &[[i32; 4]]) { if let Some(f) = self.partial && !rects.is_empty() { unsafe { f(self.display, self.surface, rects.as_ptr().cast(), rects.len() as c_int); } } }
    /// Shows what was drawn. `changed` is what differs from the last picture
    /// shown, from the bottom left; none means everything.
    pub fn show(&self, changed: &[[i32; 4]]) {
        unsafe { match self.damage { Some(f) if !changed.is_empty() => f(self.display, self.surface, changed.as_ptr().cast(), changed.len() as c_int), _ => eglSwapBuffers(self.display, self.surface) }; }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        unsafe {
            eglMakeCurrent(self.display, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            eglDestroySurface(self.display, self.surface);
            wl_egl_window_destroy(self.window);
            // With it goes all that was drawn with.
            eglDestroyContext(self.display, self.context);
            eglTerminate(self.display);
            eglReleaseThread();
        }
    }
}
