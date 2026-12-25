//! The processor takes a moment to speed up. While a finger is on the glass, or a key
//! was just pressed, it is asked to do so at once: the answer comes sooner. The rest of
//! the time it goes as slowly as it likes.
use std::sync::Mutex;

/// The threads between the touch and the screen.
static THREADS: Mutex<Vec<i32>> = Mutex::new(Vec::new());

/// This thread is one of them.
pub fn join() { THREADS.lock().unwrap().push(unsafe { libc::gettid() }) }
/// So are all those of that name: the ones a thread starts to help it have its own.
pub fn crew(name: &str) {
    let its = |t: std::fs::DirEntry| -> Option<i32> { (std::fs::read_to_string(t.path().join("comm")).ok()?.trim() == name).then(|| t.file_name().to_str()?.parse().ok())? };
    THREADS.lock().unwrap().extend(std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten().filter_map(its));
}
/// The least speed they ask for then: 1024 is all there is. The last third of it takes twice
/// the energy for each picture, and gains a millisecond or two. It is more than the small
/// cores have, so that these threads go to the large ones.
const LEAST: u32 = 640;
pub fn hurry(on: bool) {
    #[repr(C)]
    struct Wish { size: u32, policy: u32, flags: u64, nice: i32, priority: u32, runtime: u64, deadline: u64, period: u64, least: u32, most: u32 }
    // All else stays as it is. A kernel that can't do it says no.
    let wish = Wish { size: size_of::<Wish>() as u32, policy: 0, flags: 0x08 | 0x10 | 0x20, nice: 0, priority: 0, runtime: 0, deadline: 0, period: 0, least: if on { LEAST } else { 0 }, most: 0 };
    THREADS.lock().unwrap().retain(|t| unsafe { libc::syscall(libc::SYS_sched_setattr, *t, &wish, 0) == 0 || *libc::__errno_location() != libc::ESRCH });
}
#[cfg(test)]
mod tests {
    use super::*;
    fn least() -> u32 { let mut w = [0u32; 14]; unsafe { libc::syscall(libc::SYS_sched_getattr, 0, w.as_mut_ptr(), 56, 0) }; w[12] }
    #[test]
    fn only_while_asked() {
        join();
        hurry(true);
        let fast = least();
        hurry(false);
        assert_eq!((fast, least()), (LEAST, 0));
    }
    #[test]
    fn those_that_help_too() {
        std::thread::Builder::new().name("crew-boss".into()).spawn(|| {
            let mut d = crate::decoder::Decoder::new();
            assert!(d.is_some());
            let before = THREADS.lock().unwrap().len();
            crew("crew-boss");
            assert!(THREADS.lock().unwrap().len() >= before + 3);
            d.take();
        }).unwrap().join().unwrap();
    }
}
