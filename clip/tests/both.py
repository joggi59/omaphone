#!/usr/bin/env python3
"""The whole service on an invisible desktop, with a radio and an iPhone that are only played.
usage: both.py <omaphone-clip built with --features trial> copies|order|trouble|rest|memory. Needs sway and wl-clipboard."""
import os, shutil, signal, socket, struct, subprocess as sp, sys, tempfile, threading, time
here, program = os.path.dirname(os.path.realpath(__file__)), os.path.realpath(sys.argv[1])
D = tempfile.mkdtemp(prefix="clip."); os.chmod(D, 0o700); I = D + "/iphone"; os.mkdir(I); os.makedirs(D + "/home/.config/omaphone")
WHO = bytes.fromhex("f5e4d3c2b1a001")
env = {"PATH": "/usr/bin", "HOME": D + "/home", "XDG_RUNTIME_DIR": D, "OMAPHONE_CLIP_RADIO": D + "/radio", "OMAPHONE_CLIP_VISIT": here + "/visit", "OMAPHONE_CLIP_IPHONE": I, "LANG": "C.UTF-8"}

class Kernel:
    """Answers, remembers, and passes on the iPhone's adverts."""
    def __init__(self):
        self.s = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM); self.s.bind(D + "/radio"); self.asked, self.n, self.flag, self.open = [], 1, 0, True
        self.set = {0x13: b"\x60\0", 0x14: b"\x30\0", 0x1D: b"\x2c\1", 0x1E: b"\xf4\1", 0x1F: b"\0"}; self.device = self.watch = False
        threading.Thread(target=self.serve, daemon=True).start()
    def serve(self):
        while True:
            b = self.s.recv(4096); what, d, r = struct.unpack("<H", b[:2])[0], b[6:], b""
            self.asked.append(what)
            if what == 0x4B: r = b"".join(struct.pack("<HB", k, len(v)) + v for k, v in self.set.items())
            if what == 0x4C:
                while d: k, n = struct.unpack("<HB", d[:3]); self.set[k] = d[3:3 + n]; d = d[3 + n:]
            if what == 0x4F: r = d + struct.pack("<II", 15, 0)
            if what == 0x33: self.device = d == WHO + b"\0"
            if what == 0x34: self.device = False
            if what == 0x51: r = bytes(11) + (b"\1\0\7\0" if self.watch else b"\0\0")
            if what == 0x52: self.watch, r = True, b"\7\0"
            if what == 0x53: self.watch = False
            self.say(1, struct.pack("<HB", what, 0) + r)
    def say(self, what, d):
        try: self.s.sendto(struct.pack("<HHH", what, 0, len(d)) + d, D + "/radio.me")
        except OSError: pass
    def advert(self):
        own = b"\xff\x4c\0\x0c\x0e" + bytes([self.flag]) + struct.pack("<H", self.n) + bytes(11) + bytes([0x10, 6, 0x73 if self.open else 0x33, 0x1D, 0, 0, 0, 0])
        ad = b"\2\1\x1a" + bytes([len(own)]) + own
        if self.device and self.watch: self.say(0x12, WHO + struct.pack("<bIH", -50, 0, len(ad)) + ad)
        self.say(0x12, bytes(6) + b"\1" + struct.pack("<bIH", -50, 0, len(ad)) + ad) # a neighbour's

k = Kernel(); stop = threading.Event()
def speaks():
    while not stop.wait(0.3): k.advert()

def put(n, b): open(f"{I}/{n}", "wb").write(b if isinstance(b, bytes) else str(b).encode())
def got(n):
    try: return open(f"{I}/{n}", "rb").read()
    except FileNotFoundError: return b""
def calls(): c = got("calls").decode().split("\n")[:-1]; put("calls", b""); return c
def copied_there(kind, b): put("kind", kind); put("holds", b); put("count", int(got("count") or 300) + 1); k.flag, k.n = 8, k.n + 1
def copy(b, kind="text/plain", more=()):
    sp.run(["wl-copy", "--type", kind, *more], input=b, env=env, check=True, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
def paste(kind="text/plain"): return sp.run(["wl-paste", "--no-newline", "--type", kind], env=env, capture_output=True, timeout=5).stdout
def until(what, most=6.0):
    end = time.time() + most
    while time.time() < end:
        if what(): return True
        time.sleep(0.05)
    return False
bad = 0
def check(what, fine):
    global bad
    bad += not fine; print(("  ok   " if fine else "  BAD  ") + what, flush=True)
def used(p): f = open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split(); return (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")
def field(p, n): return sum(int(l.split()[1]) for l in open(f"/proc/{p}/status") if l.startswith(n))

def pss(p): return next(int(l.split()[1]) for l in open(f"/proc/{p}/smaps_rollup") if l.startswith("Pss:"))
def copies():
    copied_there("text", "là-bas ❤".encode())
    check("copied there, pasted here", until(lambda: paste() == "là-bas ❤".encode())); time.sleep(1.5)
    check("once, and not sent back", calls() == ["pull -"])
    copy("d'ici\nà là".encode())
    check("copied here, brought there", until(lambda: got("holds") == "d'ici\nà là".encode())); time.sleep(1.2)
    check("once", calls() == ["push text"])
    k.n += 1; time.sleep(1.5)
    check("its other words cost a look, and change nothing", calls() == ["pull 302"] and paste() == "d'ici\nà là".encode())
    png, jpeg = b"\x89PNG\r\n" + os.urandom(3 << 20), b"\xff\xd8\xff" + os.urandom(2 << 20)
    copied_there("png", png); check("a picture from there", until(lambda: paste("image/png") == png))
    copied_there("jpeg", jpeg); check("and a photo", until(lambda: paste("image/jpeg") == jpeg)); calls(); time.sleep(1.6)
    copy(png, "image/png"); check("a picture from here", until(lambda: got("holds") == png)); time.sleep(1); calls()
def order():
    for i in range(5): copy(b"%d" % i)
    check("five in a row are one", until(lambda: got("holds") == b"4")); time.sleep(1); check("  and one visit", calls() == ["push text"])
    sp.run(["wl-copy", "--sensitive"], input=b"secret", env=env, stderr=sp.DEVNULL, stdout=sp.DEVNULL); time.sleep(1.2)
    check("a password stays here", got("holds") == b"4" and calls() == [])
    copy(b"x" * (9 << 20)); time.sleep(1.5); check("what is too large as well", calls() == [])
    k.open = False; time.sleep(0.5); copy(b"later"); time.sleep(1.5)
    check("a closed iPhone isn't called", calls() == [])
    k.open = True; check("it goes when it is opened", until(lambda: got("holds") == b"later")); time.sleep(1); calls()
    k.open = False; time.sleep(0.5); copy(b"older"); time.sleep(0.5); copied_there("text", b"newer"); k.open = True
    check("the last one counts", until(lambda: paste() == b"newer")); time.sleep(1.5); check("  and the older one stays", got("holds") == b"newer" and [c[:4] for c in calls()] == ["pull"])
    put("slow", 1.0); copied_there("text", b"slow"); time.sleep(0.5); copy(b"meanwhile"); check("copied here while it is fetched: that one", until(lambda: got("holds") == b"meanwhile", 8) and paste() == b"meanwhile"); put("slow", 0.05); time.sleep(1); calls()
def trouble():
    copied_there("text", b"near"); until(lambda: paste() == b"near"); time.sleep(1.6); calls()
    put("away", b""); copied_there("text", b"far"); time.sleep(5); n = len(calls()); os.remove(I + "/away")
    check("away: asked again, not all the time", 1 <= n <= 2 and until(lambda: paste() == b"far", 12)); calls()
    put("mirror", b""); time.sleep(1.6); copy(b"mirrored"); time.sleep(1.5); check("the mirror does it itself", len(calls()) == 1 and got("holds") == b"far"); os.remove(I + "/mirror")
    conf = D + "/home/.config/omaphone/omaphone.conf"; open(conf, "w").write("[General]\nclipboard=false\n"); copied_there("text", b"off"); copy(b"off here"); time.sleep(1.5)
    check("switched off", calls() == [] and paste() == b"off here"); open(conf, "w").write("clipboard=true\n")
    k.device = k.watch = False; k.say(0x1B, WHO); k.say(0x2C, b"\7\0")
    check("Bluetooth started again: it listens again", until(lambda: k.device and k.watch, 5)); copied_there("text", b"again"); check("  and works", until(lambda: paste() == b"again")); time.sleep(1); calls()
def memory():
    # As on a real desktop: something reads each copy at once, for its list of them.
    watch = sp.Popen(["wl-paste", "--watch", "cat"], env=env, stdout=sp.DEVNULL, stderr=sp.DEVNULL); p = service.pid; most = 0
    for i, size in enumerate((300 << 10, 5 << 20, 2 << 20, 7 << 20, 90 << 10)):
        b = b"\xff\xd8\xff" + os.urandom(size); copied_there("jpeg", b); ok = until(lambda: paste("image/jpeg") == b); [paste("image/jpeg") for _ in range(3)]; time.sleep(1.6)
        print(f"       a photo of {size >> 10} kB: {field(p, 'RssAnon')} kB" + ("" if ok else " NOT THERE")); most = max(most, field(p, "RssAnon") - (size >> 10))
    copy(b"a word"); until(lambda: got("holds") == b"a word"); time.sleep(1); end = field(p, "RssAnon"); print(f"       then a word from here: {end} kB")
    copied_there("text", b"a word from there"); until(lambda: paste() == b"a word from there"); time.sleep(1); end = max(end, field(p, "RssAnon")); print(f"       and from there: {field(p, 'RssAnon')} kB")
    watch.kill(); check("what pictures took is given back", end < 3500 and most < 3500)
def rest():
    big = b"\x89PNG\r\n" + os.urandom(3 << 20); copied_there("png", big); until(lambda: paste("image/png") == big); copy(big[:-1], "image/png"); until(lambda: got("holds") == big[:-1])
    p = service.pid; copy(b"small"); time.sleep(1.5); calls(); c, w, t = used(p), field(p, "voluntary"), time.time(); time.sleep(10); s = time.time() - t
    print(f"       at rest, {1 / 0.15:.1f} words a second: {(used(p) - c) / s * 100:.2f} % of a core, {(field(p, 'voluntary') - w) / s:.1f} wakes/s, {field(p, 'VmRSS')} kB, {field(p, 'RssAnon')} of them its own, {pss(p)} with its share of the rest")
    check("it rests", used(p) - c <= 0.02 and field(p, "RssAnon") < 5000)

open(D + "/sway", "w").write("output HEADLESS-1 mode 640x480\nxwayland disable\n")
# A copy: the one that is installed asks for a right that a container doesn't have.
shutil.copy(shutil.which("sway"), D + "/desktop")
sway = sp.Popen([D + "/desktop", "-c", D + "/sway"], env=env | {"WLR_BACKENDS": "headless", "WLR_RENDERER": "pixman", "WLR_LIBINPUT_NO_DEVICES": "1"}, stdout=sp.DEVNULL, stderr=open(D + "/sway.log", "w"))
service = None
try:
    if not until(lambda: any(n.startswith("wayland-") and not n.endswith("lock") for n in os.listdir(D)), 10): sys.exit("no desktop: " + open(D + "/sway.log").read()[-500:])
    env["WAYLAND_DISPLAY"] = next(n for n in sorted(os.listdir(D)) if n.startswith("wayland-") and not n.endswith("lock"))
    copy(b"before")
    log = open(D + "/log", "w+"); service = sp.Popen([program], env=env, stdout=log, stderr=log)
    check("it listens", until(lambda: k.watch and k.device and k.set[0x1F] == b"\1"))
    threading.Thread(target=speaks, daemon=True).start(); time.sleep(1)
    check("what each held at first is no news", calls() == [] and paste() == b"before")
    {"copies": copies, "order": order, "trouble": trouble, "rest": rest, "memory": memory}[sys.argv[2]](); p = service.pid
    stop.set(); time.sleep(0.5); w = field(p, "voluntary"); time.sleep(4); check("nothing is said: it sleeps", field(p, "voluntary") - w <= 1)
    service.send_signal(signal.SIGTERM); check("it ends when asked", service.wait(5) == 0)
    check("all is left as it was", not k.device and not k.watch and k.set == {0x13: b"\x60\0", 0x14: b"\x30\0", 0x1D: b"\x2c\1", 0x1E: b"\xf4\1", 0x1F: b"\0"})
    log.seek(0); said = log.read(); check("nothing of what went through is logged", not any(w in said for w in ("là-bas", "secret", "later", "newer", "mirrored")))
finally:
    if service and service.poll() is None: print("still there" if not bad else open(D + "/log").read()); service.kill()
    sway.terminate(); sway.wait(); shutil.rmtree(D)
print("all fine" if not bad else f"{bad} bad"); sys.exit(bool(bad))
