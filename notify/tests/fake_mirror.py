#!/usr/bin/env python3
"""The bar panel's helper against a fake mirror, on a private bus.
Usage: dbus-run-session -- python3 tests/fake_mirror.py target/release/omaphone-notify"""
import json, os, subprocess, sys, tempfile, time, dbus, dbus.service, dbus.mainloop.glib
from gi.repository import GLib
assert os.environ["DBUS_SESSION_BUS_ADDRESS"] != f"unix:path=/run/user/{os.getuid()}/bus", "this is the real bus"
dbus.mainloop.glib.DBusGMainLoop(set_as_default=True); BUS = dbus.SessionBus(); ctx = GLib.MainContext.default(); M = "org.omaphone.Mirror"
home = tempfile.mkdtemp(); os.makedirs(home + "/bin"); open(home + "/bin/systemctl", "w").write(f'#!/bin/sh\necho "$@" >> {home}/systemctl\n'); os.chmod(home + "/bin/systemctl", 0o755)
asked = []; state = {"status": "ready", "open": True, "volume": 1.0, "light": 0}
class Mirror(dbus.service.Object):
    @dbus.service.method(M, out_signature="a{sv}")
    def State(self): return state
    @dbus.service.method(M, in_signature="d")
    def SetVolume(self, v): asked.append(("volume", float(v))); state["volume"] = float(v); self.StateChanged(state)
    @dbus.service.method(M, in_signature="i")
    def SetLight(self, v): asked.append(("light", int(v)))
    @dbus.service.method(M, in_signature="s")
    def SetSize(self, v): asked.append(("size", str(v)))
    @dbus.service.method(M, in_signature="b")
    def SetClipboard(self, v): asked.append(("clipboard", bool(v)))
    @dbus.service.method(M, in_signature="b")
    def SetMuted(self, v): asked.append(("muted", bool(v)))
    @dbus.service.signal(M, signature="a{sv}")
    def StateChanged(self, s): pass
P = "org.freedesktop.DBus.Properties"
class Service(dbus.service.Object):
    link = "waiting"
    @dbus.service.method(P, in_signature="ss", out_signature="v")
    def Get(self, of, what): return dbus.String(self.link, variant_level=1) if what == "Link" else dbus.String("", variant_level=1)
    @dbus.service.signal(P, signature="sa{sv}as")
    def PropertiesChanged(self, of, now, gone): pass
    @dbus.service.method("org.omaphone.Notifications", out_signature="s")
    def Messages(self): return "refused"
fake, service = Mirror(BUS, "/org/omaphone/Mirror"), Service(BUS, "/org/omaphone/Notifications")
p = subprocess.Popen([sys.argv[1], "watch"], env=dict(os.environ, HOME=home, XDG_CONFIG_HOME=home, PATH=home + "/bin:" + os.environ["PATH"]), stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
os.set_blocking(p.stdout.fileno(), False); lines = []
def wait(until, most=3.0):
    end = time.monotonic() + most
    while time.monotonic() < end:
        ctx.iteration(False) or time.sleep(0.005); l = p.stdout.readline()
        if l: lines.append(json.loads(l))
        if until(): return True
    return False
def order(o): p.stdin.write(o + "\n"); p.stdin.flush()
results = []
def check(what, ok): results.append(bool(ok)); print(("pass  " if ok else "FAIL  ") + what)
check("starts with nothing open", wait(lambda: lines) and lines[0] == {"mirror": None, "notifications": False, "messages": "", "link": ""})
mirror = dbus.service.BusName(M, BUS); check("sees the mirror open", wait(lambda: lines[-1]["mirror"]) and lines[-1]["mirror"] == {"status": "ready", "open": True, "volume": 1.0, "light": 0})
order("volume 0.5"); check("changes its volume and hears back", wait(lambda: lines[-1]["mirror"]["volume"] == 0.5) and asked == [("volume", 0.5)])
for o in ("volume 7", "volume x", "light 99", "light 4", "size large", "nonsense"): order(o)
check("keeps to what makes sense", wait(lambda: len(asked) == 3) and asked[1:] == [("light", 4), ("size", "large")])
order("clipboard off"); check("stops sharing the clipboard", wait(lambda: len(asked) == 4) and asked[3] == ("clipboard", False))
order("mute on"); order("mute off"); check("turns the sound off, and on again", wait(lambda: len(asked) == 6) and asked[4:] == [("muted", True), ("muted", False)])
notif = dbus.service.BusName("org.omaphone.Notifications", BUS); check("sees the service, and that messages are refused", wait(lambda: lines[-1]["messages"] == "refused") and lines[-1]["notifications"] is True)
check("and that it waits for the iPhone", lines[-1]["link"] == "waiting")
service.link = "ready"; service.PropertiesChanged("org.omaphone.Notifications", {"Link": "ready"}, []); check("then that it is there", wait(lambda: lines[-1]["link"] == "ready"))
order("notifications off"); check("switches the service off for good", wait(lambda: os.path.exists(home + "/systemctl")) and open(home + "/systemctl").read() == "--user disable --now omaphone-notify.service\n")
del mirror; BUS.release_name(M); check("sees the mirror close", wait(lambda: lines[-1]["mirror"] is None))
p.stdin.close(); check("ends with the panel", wait(lambda: p.poll() is not None))
print(f"{sum(results)} of {len(results)} passed"); p.poll() is None and p.terminate(); sys.exit(not all(results))
