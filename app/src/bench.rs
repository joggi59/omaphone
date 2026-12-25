//! What the tests of the real windows share.
use std::{path::{Path, PathBuf}, time::{Duration, Instant}};

/// The window as it is about to be shown, from the bottom up.
pub fn read((w, h): (i32, i32)) -> Vec<u8> {
    let mut dots = vec![0u8; (w * h * 4) as usize];
    unsafe { crate::gl::glReadPixels(0, 0, w, h, crate::gl::RGBA, crate::gl::BYTE, dots.as_mut_ptr().cast()) }
    dots
}
pub fn save(size: (i32, i32), to: &Path) {
    let (w, h, dots) = (size.0 as usize, size.1 as usize, read(size));
    let mut file = format!("P7\nWIDTH {w}\nHEIGHT {h}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n").into_bytes();
    for y in (0..h).rev() { file.extend(&dots[y * w * 4..][..w * 4]) }
    std::fs::write(to, file).unwrap();
}
/// The folder tests/window.sh gives to each.
pub fn home() -> PathBuf { PathBuf::from(std::env::var("BENCH").expect("run by tests/window.sh")) }
pub fn set(name: &str, value: impl AsRef<std::ffi::OsStr>) { unsafe { std::env::set_var(name, value) } }
pub fn soon(ms: u64) -> Instant { Instant::now() + Duration::from_millis(ms) }
/// The same numbers each time, for tests that try a bit of everything.
pub fn dice(seed: u64) -> impl FnMut() -> usize { let mut x = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1; move || { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 20) as usize } }
