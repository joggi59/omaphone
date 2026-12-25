//! A picture that the graphics chip reads right where the processor writes it.
//!
//! Handed over the usual way, each one is copied, and the chip then puts it in an order
//! of its own, which takes it longer than drawing it: that pays for what is drawn again
//! and again, and the iPhone's pictures are drawn once. Here both have the same memory.
//! Where they can't, it is handed over all the same.
use std::{os::fd::{AsRawFd, FromRawFd, OwnedFd}, ptr::null_mut};

use crate::gl::{self, *};

enum Memory { Shared { at: *mut u8, long: usize, image: P }, Own(Vec<u8>) }

/// `bytes` for each point: one, two or four of its parts.
pub struct Image { pub name: u32, bytes: usize, row: usize, memory: Memory }

impl Image {
    pub fn new(w: i32, h: i32, bytes: usize) -> Self {
        Self::shared(w, h, bytes).unwrap_or_else(|why| {
            eprintln!("omaphone: each picture is copied for the graphics chip: {why}");
            Self { name: texture([R8, RG8, RGBA8][bytes / 2], w, h, LINEAR), bytes, row: w as usize * bytes, memory: Memory::Own(vec![0; w as usize * h as usize * bytes]) }
        })
    }

    fn shared(w: i32, h: i32, bytes: usize) -> Result<Self, String> {
        #[cfg(any(test, feature = "trial"))]
        if std::env::var_os("OMAPHONE_COPIES").is_some() { return Err("asked for".into()) }
        let failed = |what: &str| format!("{what}: {}", std::io::Error::last_os_error());
        unsafe {
            let (page, row) = (libc::sysconf(libc::_SC_PAGESIZE) as usize, (w as usize * bytes).next_multiple_of(256));
            let long = (row * h as usize).next_multiple_of(page);
            let memory = libc::memfd_create(c"omaphone picture".as_ptr(), libc::MFD_ALLOW_SEALING | libc::MFD_CLOEXEC);
            if memory < 0 { return Err(failed("no memory")) }
            let memory = OwnedFd::from_raw_fd(memory);
            if libc::ftruncate(memory.as_raw_fd(), long as _) != 0 || libc::fcntl(memory.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK) != 0 { return Err(failed("no room")) }
            // What Linux needs to lend it to a device: <linux/udmabuf.h>.
            #[repr(C)]
            struct Lend { memory: u32, flags: u32, from: u64, long: u64 }
            let device = std::fs::OpenOptions::new().read(true).write(true).open("/dev/udmabuf").map_err(|e| format!("/dev/udmabuf: {e}"))?;
            let lent = libc::ioctl(device.as_raw_fd(), 0x4018_7542, &Lend { memory: memory.as_raw_fd() as u32, flags: 1, from: 0, long: long as u64 });
            if lent < 0 { return Err(failed("it can't be lent")) }
            let lent = OwnedFd::from_raw_fd(lent);
            let image = image(lent.as_raw_fd(), w, h, [0x2020_3852, 0x3838_5247, 0x3432_4241][bytes / 2], row as i32)?;
            let Some(name) = texture_of(image) else { drop_image(image); return Err("the chip doesn't read it".into()) };
            let at = libc::mmap(null_mut(), long, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, memory.as_raw_fd(), 0);
            if at == libc::MAP_FAILED { let e = failed("it can't be written"); glDeleteTextures(1, &name); drop_image(image); return Err(e) }
            Ok(Self { name, bytes, row, memory: Memory::Shared { at: at.cast(), long, image } })
        }
    }

    /// The points of one line, from `x` on. The chip must have done with it.
    pub fn line(&mut self, x: i32, y: i32, w: i32) -> &mut [u8] {
        let (from, long) = (y as usize * self.row + x as usize * self.bytes, w as usize * self.bytes);
        let all = match &mut self.memory { Memory::Shared { at, long, .. } => unsafe { std::slice::from_raw_parts_mut(*at, *long) }, Memory::Own(v) => &mut v[..] };
        &mut all[from..from + long]
    }
    #[cfg(test)]
    pub fn shared_by_both(&self) -> bool { matches!(self.memory, Memory::Shared { .. }) }
    /// This part of it was written.
    pub fn written(&self, [x, y, w, h]: [i32; 4]) {
        let Memory::Own(v) = &self.memory else { return };
        unsafe {
            glBindTexture(TEXTURE_2D, self.name);
            glPixelStorei(ALIGNMENT, 1);
            glPixelStorei(ROW_LENGTH, (self.row / self.bytes) as i32);
            glTexSubImage2D(TEXTURE_2D, 0, x, y, w, h, [RED, RG, RGBA][self.bytes / 2], gl::BYTE, v[y as usize * self.row + x as usize * self.bytes..].as_ptr().cast());
            glPixelStorei(ROW_LENGTH, 0);
        }
    }
}
impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            glDeleteTextures(1, &self.name);
            if let Memory::Shared { at, long, image } = self.memory { drop_image(image); libc::munmap(at.cast(), long); }
        }
    }
}

/// What the chip was given to do up to here.
pub struct Done(P);
impl Done {
    pub fn new() -> Self { Self(unsafe { glFenceSync(0x9117, 0) }) }
    /// Waits until it has done it: nearly always it has, long ago.
    pub fn wait(self) { unsafe { glClientWaitSync(self.0, 1, 200_000_000) }; }
}
impl Drop for Done { fn drop(&mut self) { unsafe { glDeleteSync(self.0) } } }
