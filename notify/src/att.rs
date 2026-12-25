//! The channel the iPhone's notifications come through, opened from here.
//!
//! An iPhone that is being paired opens it by itself, and BlueZ then shows what
//! is on the other end. One that comes back later, say after this computer
//! started again, doesn't, and BlueZ only ever waits for it. This asks for the
//! three things ANCS is made of, for two of AMS, and nothing else, and has
//! nothing to offer when the iPhone asks in its turn.
use std::{cell::{Cell, RefCell}, collections::VecDeque, io, mem::size_of, os::{fd::{AsRawFd, FromRawFd, OwnedFd}, unix::ffi::OsStrExt}, time::Duration};

use tokio::{io::{Interest, unix::AsyncFd}, time::timeout};

use crate::{ancs, loud};

/// Where Bluetooth devices tell each other what they have.
const DOOR: u16 = 31;

pub struct Link {
    fd: AsyncFd<OwnedFd>,
    /// What came while an answer was waited for.
    early: RefCell<VecDeque<(u16, Vec<u8>)>>,
    /// An answer that didn't come in time may still do: only one thing can be
    /// asked at once.
    owed: Cell<bool>,
    /// What it offers isn't what it was: it has to be looked at again.
    changed: Cell<bool>,
    source: u16, control: u16, data: u16,
    /// How loud it plays: where it tells so, and where its buttons are. Not every iPhone
    /// may have them.
    update: u16, command: u16,
}

#[derive(Debug, PartialEq)]
/// The last is empty when it doesn't tell any more.
pub enum Heard { Announced(Vec<u8>), Answered(Vec<u8>), Plays(Vec<u8>) }

/// The iPhone is there, but offers no notifications to this computer: they are
/// turned off for it in its own settings.
pub const NOT_SHARED: &str = "it doesn't share them with this computer";

fn word(b: &[u8], at: usize) -> u16 { b.get(at..at + 2).map_or(0, |w| u16::from_le_bytes([w[0], w[1]])) }
fn refused(code: u8) -> io::Error { io::Error::other(format!("refused by the iPhone (0x{code:02x})")) }
/// As it goes over the air: from its end.
fn id(uuid: &str) -> Vec<u8> {
    let digits: Vec<u8> = uuid.bytes().filter(|c| *c != b'-').map(|c| (c as char).to_digit(16).unwrap_or(0) as u8).collect();
    digits.chunks(2).rev().map(|p| p[0] << 4 | p[1]).collect()
}
fn done(r: libc::c_int) -> io::Result<libc::c_int> { if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) } }

#[repr(C)]
struct Address { family: u16, door: u16, device: [u8; 6], channel: u16, kind: u8 }

/// A socket on its way to the iPhone, or to the tests' own.
fn reach(address: &str) -> io::Result<OwnedFd> {
    const HOW: libc::c_int = libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
    let open = |family, protocol| done(unsafe { libc::socket(family, HOW, protocol) }).map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
    let connect = |fd: &OwnedFd, to: *const libc::sockaddr, size: usize| match done(unsafe { libc::connect(fd.as_raw_fd(), to, size as libc::socklen_t) }) {
        Err(e) if e.raw_os_error() != Some(libc::EINPROGRESS) => Err(e),
        _ => Ok(()),
    };
    if let Some(path) = std::env::var_os("OMAPHONE_TEST_ATT") {
        let fd = open(libc::AF_UNIX, 0)?;
        let mut to: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        to.sun_family = libc::AF_UNIX as u16;
        for (to, from) in to.sun_path.iter_mut().zip(path.as_bytes()) { *to = *from as _ }
        connect(&fd, (&raw const to).cast(), size_of::<libc::sockaddr_un>())?;
        return Ok(fd);
    }
    let mut device = [0; 6];
    for (to, from) in device.iter_mut().rev().zip(address.split(':')) { *to = u8::from_str_radix(from, 16).map_err(io::Error::other)? }
    let fd = open(libc::AF_BLUETOOTH, 0)?;
    // Encrypted, with the keys of the pairing. SOL_BLUETOOTH, BT_SECURITY, medium.
    let level = [2u8, 0];
    done(unsafe { libc::setsockopt(fd.as_raw_fd(), 274, 4, level.as_ptr().cast(), 2) })?;
    let to = Address { family: libc::AF_BLUETOOTH as u16, door: DOOR.to_le(), device, channel: 0, kind: 0 };
    connect(&fd, (&raw const to).cast(), size_of::<Address>())?;
    Ok(fd)
}

impl Link {
    /// Opens the channel and listens to what is announced.
    pub async fn open(address: &str) -> io::Result<Self> {
        // Safe: the socket is this one's alone, for as long as it lives.
        let fd = unsafe { AsyncFd::register(reach(address)?)? };
        timeout(Duration::from_secs(12), fd.writable()).await.map_err(|_| io::ErrorKind::TimedOut)??.retain_ready();
        let (mut fault, mut size) = (0 as libc::c_int, size_of::<libc::c_int>() as libc::socklen_t);
        done(unsafe { libc::getsockopt(fd.as_raw_fd(), libc::SOL_SOCKET, libc::SO_ERROR, (&raw mut fault).cast(), &mut size) })?;
        if fault != 0 { return Err(io::Error::from_raw_os_error(fault)) }
        let mut l = Self { fd, early: RefCell::default(), owed: Cell::new(false), changed: Cell::new(false), source: 0, control: 0, data: 0, update: 0, command: 0 };
        l.find().await?;
        // It says so every time, about the time before.
        l.changed.set(false);
        Ok(l)
    }

    /// What a service is made of, and where it ends, by its name.
    async fn service(&self, name: &str) -> io::Result<Result<(Vec<(Vec<u8>, u16)>, u16), u8>> {
        let mut b = vec![0x06, 1, 0, 0xFF, 0xFF, 0x00, 0x28];
        b.extend(id(name));
        let r = match self.ask(&b).await? { Ok(r) => r, Err(code) => return Ok(Err(code)) };
        let (mut at, end) = (word(&r, 1), word(&r, 3));
        let mut found = Vec::new();
        while at != 0 && at <= end {
            let mut b = vec![0x08];
            for w in [at, end, 0x2803] { b.extend(w.to_le_bytes()) }
            let Ok(r) = self.ask(&b).await? else { break };
            let size = r.get(1).map_or(0, |n| *n as usize);
            if size < 7 || r.len() < 2 + size { break }
            for c in r[2..].chunks_exact(size) { found.push((c[5..].to_vec(), word(c, 3))); at = word(c, 0).saturating_add(1) }
        }
        Ok(Ok((found, end)))
    }
    /// Has it announce this from now on.
    async fn listen(&self, what: u16, end: u16) -> io::Result<()> {
        let mut b = vec![0x04];
        for w in [what.saturating_add(1), what.saturating_add(3).min(end)] { b.extend(w.to_le_bytes()) }
        let r = self.ask(&b).await?.map_err(refused)?;
        let switch = if r.get(1) == Some(&1) { r[2..].chunks_exact(4).find(|p| word(p, 2) == 0x2902).map(|p| word(p, 0)) } else { None };
        self.set(switch.ok_or_else(|| io::Error::other("it can't be switched on"))?, &[1, 0]).await?.map_err(refused)
    }

    /// Looks for the three things, and listens to two of them.
    async fn find(&mut self) -> io::Result<()> {
        let (found, end) = self.service(ancs::SERVICE).await?.map_err(|code| if code == 0x0A { io::Error::other(NOT_SHARED) } else { refused(code) })?;
        let place = |uuid: &str| { let id = id(uuid); found.iter().find(|f| f.0 == id).map(|f| f.1).ok_or_else(|| io::Error::other(NOT_SHARED)) };
        let here = (place(ancs::SOURCE)?, place(ancs::CONTROL)?, place(ancs::DATA)?);
        if here != (self.source, self.control, self.data) {
            // Announcements last: they begin at once. Known once it is done: it may be
            // given up halfway.
            for what in [here.2, here.0] { self.listen(what, end).await? }
            (self.source, self.control, self.data) = here;
        }
        // Its notifications come all the same without that.
        (self.update, self.command) = (0, 0);
        let Err(e) = self.find_loudness().await else { return Ok(()) };
        if !matches!(e.kind(), io::ErrorKind::Other | io::ErrorKind::TimedOut) { return Err(e) }
        (self.update, self.command) = (0, 0);
        println!("how loud the iPhone plays isn't known: {e}");
        Ok(())
    }
    async fn find_loudness(&mut self) -> io::Result<()> {
        let (found, end) = self.service(loud::SERVICE).await?.map_err(refused)?;
        let place = |uuid: &str| { let id = id(uuid); found.iter().find(|f| f.0 == id).map(|f| f.1) };
        let (Some(update), Some(command)) = (place(loud::UPDATE), place(loud::COMMAND)) else { return Err(io::Error::other("it doesn't tell")) };
        // It may tell at once.
        (self.update, self.command) = (update, command);
        self.listen(update, end).await?;
        self.set(update, &loud::ASKS).await?.map_err(refused)
    }

    /// Bluetooth says once why the link broke, then only that it is closed and
    /// that it isn't the time yet. Tokio's own `async_io` tries again at once,
    /// for ever and without letting anything else run: it ends here instead.
    async fn when<T>(&self, how: Interest, mut act: impl FnMut(&OwnedFd) -> io::Result<T>) -> io::Result<T> {
        loop {
            let mut turn = self.fd.ready(how).await?;
            let over = turn.ready().is_read_closed() || turn.ready().is_write_closed();
            match turn.try_io(|fd| act(fd.get_ref())) {
                Ok(r) => return r,
                Err(_) if over => return Err(io::ErrorKind::UnexpectedEof.into()),
                Err(_) => {}
            }
        }
    }
    async fn send(&self, b: &[u8]) -> io::Result<()> { self.when(Interest::WRITABLE, |fd| put(fd, b)).await }
    async fn receive(&self) -> io::Result<Vec<u8>> {
        let mut b = [0u8; 1024];
        let n = self.when(Interest::READABLE, |fd| match unsafe { libc::recv(fd.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), 0) } { n if n < 0 => Err(io::Error::last_os_error()), n => Ok(n as usize) }).await?;
        if n == 0 { Err(io::Error::from(io::ErrorKind::UnexpectedEof)) } else { Ok(b[..n].to_vec()) }
    }

    /// One question, and its answer or why there is none.
    async fn ask(&self, b: &[u8]) -> io::Result<Result<Vec<u8>, u8>> {
        let late = self.owed.get();
        let turn = async {
            while self.owed.get() { let r = self.receive().await?; self.other(r) }
            self.owed.set(true);
            self.send(b).await?;
            loop {
                let r = self.receive().await?;
                let mine = match r[0] { 0x01 if r.len() >= 5 && r[1] == b[0] => Some(Err(r[4])), op if op == b[0] + 1 => Some(Ok(r.clone())), _ => None };
                if let Some(m) = mine { self.owed.set(false); return Ok(m) }
                self.other(r);
            }
        };
        timeout(Duration::from_secs(5), turn).await.unwrap_or_else(|_| {
            // Silent twice over, it won't say anything more on this channel.
            if late { unsafe { libc::shutdown(self.fd.as_raw_fd(), libc::SHUT_RDWR) }; }
            Err(io::ErrorKind::TimedOut.into())
        })
    }
    async fn set(&self, place: u16, value: &[u8]) -> io::Result<Result<(), u8>> {
        let mut b = vec![0x12];
        b.extend(place.to_le_bytes());
        b.extend(value);
        Ok(self.ask(&b).await?.map(|_| ()))
    }

    /// All that isn't the answer waited for.
    fn other(&self, r: Vec<u8>) {
        match r[0] {
            0x1B if r.len() >= 3 => self.early.borrow_mut().push_back((word(&r, 1), r[3..].to_vec())),
            0x1D => { let _ = put(self.fd.get_ref(), &[0x1E]); self.changed.set(true) }
            0x1B | 0x1E | 0x23 => {}
            // It asks what is here.
            op if op & 0x41 == 0 => { let _ = put(self.fd.get_ref(), &[0x01, op, 0, 0, 0x06]); }
            // The answer to a question that was given up.
            op if op & 0x40 == 0 => self.owed.set(false),
            _ => {}
        }
    }

    /// Tells the iPhone something. That it says nothing in return isn't a fault.
    pub async fn write(&self, value: &[u8]) -> Result<(), String> { self.tell(self.control, value).await }
    /// Presses one of its buttons.
    pub async fn press(&self, button: u8) -> Result<(), String> { if self.command == 0 { return Err("it has none".into()) } self.tell(self.command, &[button]).await }
    async fn tell(&self, place: u16, value: &[u8]) -> Result<(), String> {
        match self.set(place, value).await {
            Ok(r) => r.map_err(|code| refused(code).to_string()),
            Err(e) if e.kind() == io::ErrorKind::TimedOut => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// What it says next. An error means that it is gone. Given up halfway, it
    /// goes on where it was.
    pub async fn next(&mut self) -> io::Result<Heard> {
        loop {
            if self.changed.get() { self.find().await?; self.changed.set(false); if self.update == 0 { return Ok(Heard::Plays(Vec::new())) } }
            let first = self.early.borrow_mut().pop_front();
            match first {
                Some((place, value)) if place == self.source => return Ok(Heard::Announced(value)),
                Some((place, value)) if place == self.data => return Ok(Heard::Answered(value)),
                Some((place, value)) if place == self.update => return Ok(Heard::Plays(value)),
                Some(_) => {}
                None => { let r = self.receive().await?; self.other(r) }
            }
        }
    }
}

fn put(fd: &OwnedFd, b: &[u8]) -> io::Result<()> { if unsafe { libc::send(fd.as_raw_fd(), b.as_ptr().cast(), b.len(), libc::MSG_NOSIGNAL) } < 0 { Err(io::Error::last_os_error()) } else { Ok(()) } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn names_go_from_their_end() {
        assert_eq!(id("9fbf120d-6301-42d9-8c58-25e699a21dbd"), [0xbd, 0x1d, 0xa2, 0x99, 0xe6, 0x25, 0x58, 0x8c, 0xd9, 0x42, 0x01, 0x63, 0x0d, 0x12, 0xbf, 0x9f]);
    }
    /// A Bluetooth socket whose link broke says why once, then for good that it
    /// is closed and that there is nothing to read yet. So does this one.
    #[test] fn a_link_that_broke_is_gone_and_not_waited_for() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let s = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
            s.set_nonblocking(true).unwrap();
            s.connect(s.local_addr().unwrap()).unwrap();
            unsafe { libc::shutdown(s.as_raw_fd(), libc::SHUT_RDWR) };
            let mut b = [0u8; 8];
            assert_eq!(s.recv(&mut b).unwrap_err().kind(), io::ErrorKind::WouldBlock, "it isn't the case it stands for");
            let mut l = Link { fd: unsafe { AsyncFd::register(OwnedFd::from(s)).unwrap() }, early: RefCell::default(), owed: Cell::new(true), changed: Cell::new(false), source: 1, control: 2, data: 3, update: 4, command: 5 };
            let _ = tx.send((l.write(&[0]).await.is_err(), l.next().await.map_err(|e| e.kind())));
        }));
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).expect("it goes round and round"), (true, Err(io::ErrorKind::UnexpectedEof)));
    }
    #[test] fn the_address_is_as_the_kernel_wants_it() { assert_eq!((size_of::<Address>(), std::mem::offset_of!(Address, device), std::mem::offset_of!(Address, kind)), (14, 4, 12)) }
}
