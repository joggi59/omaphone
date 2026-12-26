#!/usr/bin/env python3
"""The whole service against a fake iPhone, on a private bus: nothing here can reach a real one, nor the real desktop.
Usage: dbus-run-session -- python3 tests/fake_iphone.py target/release/omaphone-notify [own]
With `own`, it is an iPhone that comes back: BlueZ shows nothing of it, and its channel has to be opened from here."""
import json, os, socket, struct, subprocess, sys, tempfile, time, uuid, dbus, dbus.service, dbus.mainloop.glib
from gi.repository import GLib
assert os.environ["DBUS_SESSION_BUS_ADDRESS"] != f"unix:path=/run/user/{os.getuid()}/bus", "this is the real bus"
dbus.mainloop.glib.DBusGMainLoop(set_as_default=True); BUS = dbus.SessionBus(); ctx = GLib.MainContext.default()
names = [dbus.service.BusName(n, BUS) for n in ("org.bluez", "org.bluez.obex", "org.freedesktop.Notifications", "org.freedesktop.login1")]
home = tempfile.mkdtemp(); os.makedirs(home + "/.config/omaphone"); os.makedirs(home + "/bin")
open(home + "/bin/omaphone", "w").write(f'#!/bin/sh\n[ "$1" = --icons ] || {{ echo "$@" >> {home}/opened; exit; }}\necho "$@" >> {home}/asked\n[ "$2" = com.example.bank ] && : > {home}/.local/share/icons/hicolor/256x256/apps/omaphone.$2.png\n')
open(home + "/bin/uwsm-app", "w").write(f'#!/bin/sh\nshift; echo "$@" >> {home}/apart; exec "$@"\n')
open(home + "/bin/omarchy-shell", "w").write(f'#!/bin/sh\n[ "$*" = "notifications isDnd" ] && {{ [ -e {home}/hush ] && echo on || echo off; }}\n')
for n in ("omaphone", "uwsm-app", "omarchy-shell"): os.chmod(home + "/bin/" + n, 0o755)
OWN = sys.argv[2:] == ["own"]
LOGOS = home + "/.local/share/icons/hicolor/256x256/apps"; os.makedirs(LOGOS)
D = "/org/bluez/hci0/dev_X"; G = "org.bluez.GattCharacteristic1"; P = "org.freedesktop.DBus.Properties"
UU = {"s": "9fbf120d-6301-42d9-8c58-25e699a21dbd", "c": "69d1d8f3-45e1-49a8-9821-9bbdfdaad9d9", "d": "22eac6e9-24d6-4bb5-be44-b36ace7c7bfb"}
NAMES = {"net.whatsapp.WhatsApp": "WhatsApp", "com.apple.MobileSMS": "Messages", "com.example.bank": "Banque", "com.google.Gmail": "Gmail", "com.apple.mobilephone": "Téléphone"}
state = {"connected": True, "crowd": 0}; notes = {}; cleared = []; acted = []; cards = []; closed = []; pushed = []; inbox = []; allowed = [True]

class Root(dbus.service.Object):
    @dbus.service.method("org.freedesktop.DBus.ObjectManager", out_signature="a{oa{sa{sv}}}")
    def GetManagedObjects(self):
        o = {D: {"org.bluez.Device1": {"Paired": True, "Icon": "phone", "Connected": state["connected"], "Address": "00:00:00:00:00:01"}}}
        if state["connected"] and not OWN: o |= {f"{D}/{k}": {G: {"UUID": u}} for k, u in UU.items()}
        return dbus.Dictionary({dbus.ObjectPath(p): dbus.Dictionary({i: dbus.Dictionary(v, signature="sv") for i, v in x.items()}, signature="sa{sv}") for p, x in o.items()}, signature="oa{sa{sv}}")
class Thing(dbus.service.Object):
    @dbus.service.signal(P, signature="sa{sv}as")
    def PropertiesChanged(self, i, c, x): pass
class Device(Thing):
    @dbus.service.method("org.bluez.Device1")
    def Connect(self): state["whole"] = True
def told(v):
    """What it is asked, whichever way it comes."""
    # As when many devices are around while it is asked something.
    crowd, state["crowd"] = state["crowd"], 0
    for k in range(crowd): device.PropertiesChanged("org.bluez.Device1", {"RSSI": dbus.Int16(-k % 90)}, [])
    put = lambda k, s: bytes([k]) + struct.pack("<H", len(s.encode())) + s.encode()
    if v[0] == 0:
        if state.get("mute"): state["mute"] -= 1; return
        assert v[5:] == bytes([0, 1, 128, 0, 2, 128, 0, 3, 0, 4, 5]), v
        u = struct.unpack("<I", v[1:5])[0]; a, t, s, b, *when = notes[u]; out = v[:5] + put(0, a) + put(1, t) + put(2, s) + put(3, b) + put(5, time.strftime("%Y%m%dT%H%M%S", time.localtime(when[0] if when else None)))
    elif v[0] == 1: i = v[1:v.index(b"\0", 1)].decode(); out = v[:len(i) + 2] + put(0, NAMES.get(i, ""))
    else:
        u = struct.unpack("<I", v[1:5])[0]; acted.append((u, v[5]))
        if notes[u][0] == "com.apple.mobilephone": return
        cleared.append(u)
        # The iPhone may not listen at first.
        if state.get("deaf"): state["deaf"] -= 1
        else: say(2, u)
        return
    for k in range(0, len(out), 20): channel.tell(DATA, out[k:k+20]) if OWN else data.PropertiesChanged(G, {"Value": dbus.ByteArray(out[k:k+20])}, [])
class Mirror(dbus.service.Object):
    pass
class Char(Thing):
    @dbus.service.method(G)
    def StartNotify(self):
        if self is source: [say(0, u, 0b100) for u in list(notes)]
    @dbus.service.method(G, in_signature="aya{sv}")
    def WriteValue(self, v, o): assert o["type"] == "request"; told(bytes(v))
CONTROL, SOURCE, DATA = 0x12, 0x15, 0x18
# How loud it plays and rings, in steps, and which of the two its buttons change.
COMMAND, UPDATE = 0x22, 0x25; MEDIA = {"command": "9b3c81d8-57b1-4a8a-b8df-0e56f7ca51c2", "update": "2f7cabce-808d-411f-9a0c-bb92ba96c102"}
player = {"there": True, "plays": True, "loud": 9, "rings": 8, "ringer": False, "most": 9}
def tells(): channel.tell(UPDATE, b"\0\2\0" + ("%g" % (player["loud"] / 16)).encode())
def pressed(button):
    what = "loud" if player["plays"] or not player["ringer"] else "rings"
    player[what] = max(0, min(16, player[what] + {5: 1, 6: -1}[button])); player["most"] = max(player["most"], player["loud"])
    if what == "loud": tells()
def plays(on): player["plays"] = on; channel.tell(UPDATE, b"\0\1\0" + (b"1,1.0,3.2" if on else b"0,0.0,3.2"))
MOVED = lambda at: b"\x1d\x08\0" + struct.pack("<HH", at, 0xffff)
class Channel:
    """The iPhone's side of the channel, as the real one was seen to answer on it."""
    def __init__(self): self.door = self.line = None; self.on = set(); self.shares = True; self.answers = []; self.lines = self.confirmed = self.by = 0
    def listen(self):
        self.door = socket.socket(socket.AF_UNIX, socket.SOCK_SEQPACKET); self.door.bind(home + "/att"); self.door.listen(4); door = self.door; GLib.io_add_watch(door.fileno(), GLib.IO_IN, lambda *_: door is self.door and self.came())
    def deafen(self): self.door.close(); self.door = None; os.unlink(home + "/att")
    def came(self):
        self.line, self.on = self.door.accept()[0], set(); self.lines += 1; line = self.line
        # Called while it was away: it is there again.
        if not state["connected"]: comes()
        GLib.io_add_watch(line.fileno(), GLib.IO_IN | GLib.IO_HUP, lambda *_: self.heard(line))
        # It has questions of its own, and waits for no answer to go on.
        for q in (MOVED(1), b"\x12\x0b\0\x01", b"\x08\x01\0\xff\xff\x2a\x2b"): line.send(q)
        return True
    def cut(self): self.line and self.line.close(); self.line = None; self.on = set()
    def tell(self, place, v): self.line and place in self.on and self.line.send(b"\x1b" + struct.pack("<H", place + self.by) + v)
    def move(self, by): self.by, self.on = by, set(); self.line.send(MOVED(0x10))
    def heard(self, line):
        if line is not self.line: return False
        b = line.recv(1024)
        if not b: self.cut(); return False
        no = lambda code: line.send(bytes([1, b[0], b[1], b[2], code])); le = lambda u: uuid.UUID(u).bytes[::-1]; by = self.by; at = struct.unpack("<H", b[1:3])[0] - by if len(b) > 2 else 0
        if b[0] == 6 and b[7:] == le("89d3502b-0f36-433a-8ef4-c502ad55f8dc") and player["there"]: line.send(b"\x07" + struct.pack("<HH", 0x20 + by, 0x26 + by))
        elif b[0] == 6: line.send(b"\x07" + struct.pack("<HH", 0x10 + by, 0x1a + by)) if self.shares and b[1:7] == b"\x01\0\xff\xff\0\x28" and b[7:] == le("7905f431-b5ce-4e99-a40f-4b1e122d00d0") else no(0x0a)
        elif b[0] == 8:
            # Two at most at a time.
            found = [struct.pack("<HBH", h + by, p, h + 1 + by) + le(k) for h, p, k in ((0x11, 0x88, UU["c"]), (0x14, 0x10, UU["s"]), (0x17, 0x10, UU["d"]), (0x21, 0x18, MEDIA["command"]), (0x24, 0x18, MEDIA["update"])) if at <= h <= struct.unpack("<H", b[3:5])[0] - by][:2]
            line.send(b"\x09" + bytes([21]) + b"".join(found)) if found else no(0x0a)
        elif b[0] == 4: line.send(b"\x05\x01" + b"".join(struct.pack("<HH", h + by, u) for h, u in ((0x13, 0x2900), (0x14, 0x2803), (0x16, 0x2902), (0x17, 0x2803), (0x19, 0x2902), (0x26, 0x2902)) if at <= h <= b[3] - by))
        elif b[0] == 0x12 and at == UPDATE + 1: self.on.add(UPDATE); line.send(b"\x13")
        elif b[0] == 0x12 and at == UPDATE: assert b[3:] == b"\0\1\2", b; line.send(b"\x13"); plays(player["plays"]); tells()
        elif b[0] == 0x12 and at == COMMAND: line.send(b"\x13"); pressed(b[3])
        elif b[0] == 0x12 and at in (SOURCE + 1, DATA + 1):
            assert b[3:] == b"\x01\0"; self.on.add(at - 1); line.send(b"\x13")
            if at == SOURCE + 1: [say(0, u, 0b100) for u in list(notes)]
        elif b[0] == 0x12 and at == CONTROL: line.send(b"\x13"); told(b[3:])
        elif b[0] == 1: self.answers.append(b)
        elif b[0] == 0x1e: self.confirmed += 1
        else: no(6)
        return True
channel = Channel()
class Notes(dbus.service.Object):
    @dbus.service.method("org.freedesktop.Notifications", in_signature="susssasa{sv}i", out_signature="u")
    def Notify(self, app, rep, icon, title, body, actions, hints, t): cards.append(dict(icon=str(icon), app=str(app), title=str(title), body=str(body), actions=[str(a) for a in actions], hints=dict(hints), id=len(cards) + 1)); return len(cards)
    @dbus.service.method("org.freedesktop.Notifications", in_signature="u")
    def CloseNotification(self, i): closed.append(int(i))
    @dbus.service.signal("org.freedesktop.Notifications", signature="us")
    def ActionInvoked(self, i, a): pass
class Obex(dbus.service.Object):
    @dbus.service.method("org.bluez.obex.Client1", in_signature="sa{sv}", out_signature="o")
    def CreateSession(self, a, o):
        if not allowed[0]: raise dbus.DBusException("forbidden", name="org.bluez.obex.Error.Failed")
        assert o["Target"] == "map"; return "/s"
class Map(dbus.service.Object):
    @dbus.service.method("org.bluez.obex.MessageAccess1", in_signature="s")
    def SetFolder(self, f): pass
    @dbus.service.method("org.bluez.obex.MessageAccess1", in_signature="sa{sv}", out_signature="a{oa{sv}}")
    def ListMessages(self, f, o): return dbus.Dictionary({dbus.ObjectPath(f"/s/m{k}"): dbus.Dictionary(dict(Sender=n, SenderAddress=a, Subject=s), signature="sv") for k, (n, a, s) in enumerate(inbox)}, signature="oa{sv}")
    @dbus.service.method("org.bluez.obex.MessageAccess1", in_signature="ssa{sv}", out_signature="oa{sv}")
    def PushMessage(self, path, folder, o):
        pushed.append((open(path, newline="").read(), str(folder), os.stat(path).st_mode & 0o777)); state.get("slow") or GLib.timeout_add(50, lambda: transfer.PropertiesChanged("org.bluez.obex.Transfer1", {"Status": "complete"}, [])); return "/s/t", {"Status": "queued"}

root, device, source, control, data = Root(BUS, "/"), Device(BUS, D), *(Char(BUS, f"{D}/{k}") for k in "scd")
notifications, obex, maps, transfer = Notes(BUS, "/org/freedesktop/Notifications"), Obex(BUS, "/org/bluez/obex"), Map(BUS, "/s"), Thing(BUS, "/s/t")
def say(event, uid, flags=0, kind=4):
    v = struct.pack("<BBBBI", event, flags, kind, 1, uid)
    channel.tell(SOURCE, v) if OWN else source.PropertiesChanged(G, {"Value": dbus.ByteArray(v)}, [])
def goes():
    if channel.door: channel.deafen()
    state["connected"] = False; channel.cut(); device.PropertiesChanged("org.bluez.Device1", {"Connected": False}, [])
def comes():
    if OWN and not channel.door: channel.listen()
    state["connected"] = True; device.PropertiesChanged("org.bluez.Device1", {"Connected": True}, []); device.PropertiesChanged("org.bluez.Device1", {"ServicesResolved": True}, [])
def wait(until=lambda: False, most=3.0):
    end = time.monotonic() + most
    while time.monotonic() < end and not until(): ctx.iteration(False) or time.sleep(0.005)
    return until()
def add(uid, *note, **how): notes[uid] = note; n = len(cards); say(0, uid, **how); wait(lambda: len(cards) > n, 2.5); return cards[-1] if len(cards) > n else None
def wish(**w): json.dump(w, open(home + "/.config/omaphone/notifications.json", "w"))
def call(method, *a, most=6):
    got = []; BUS.get_object("org.omaphone.Notifications", "/org/omaphone/Notifications").get_dbus_method(method, "org.omaphone.Notifications")(*a, reply_handler=lambda *r: got.append(r), error_handler=lambda e: got.append(None)); wait(lambda: got, most); return got[0] if got else None
def told_of(what):
    got = []; BUS.get_object("org.omaphone.Notifications", "/org/omaphone/Notifications").Get("org.omaphone.Notifications", what, dbus_interface=P, reply_handler=lambda v: got.append(str(v)), error_handler=lambda e: got.append(None)); wait(lambda: got); return got[0] if got else None
results = []
def check(what, ok): results.append(ok); print(("pass  " if ok else "FAIL  ") + what)

notes[1] = ("net.whatsapp.WhatsApp", "Old", "", "before")
env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=home + "/.config", XDG_RUNTIME_DIR=home, PATH=home + "/bin:" + os.environ["PATH"], XDG_DATA_HOME=home + "/.local/share", XDG_STATE_HOME=home + "/state", OMAPHONE_TEST_BUS=os.environ["DBUS_SESSION_BUS_ADDRESS"], OMAPHONE_TEST_ATT=home + "/att", LANG="fr_FR.UTF-8")
start = lambda *a: subprocess.Popen([sys.argv[1], *a], env=env, stdout=open(home + "/log", "a"), stderr=subprocess.STDOUT)
p = start()
try:
    if OWN:
        check("nobody answers there: it says that it waits", wait(lambda: "no notifications from the iPhone" in open(home + "/log").read()) and told_of("Link") == "waiting")
        channel.shares = False; channel.listen(); check("not shared with this computer: it says so", wait(lambda: told_of("Link") == "refused", 6))
        channel.shares = True; check("shared at last, it goes on by itself", wait(lambda: told_of("Link") == "ready", 12)); check("the iPhone's own questions got an answer", wait(lambda: channel.answers[-2:] == [b"\x01\x12\0\0\x06", b"\x01\x08\0\0\x06"]) and channel.confirmed == channel.lines == 2)
    wait(most=1.5); check("it is known to be there", told_of("Link") == "ready"); check("what was there before stays quiet", not cards)
    c = add(2, "net.whatsapp.WhatsApp", "Zoé", "", "Déjà là ? <b>x</b>"); check("a new one shows, with its app's name", c and (c["app"], c["title"], c["body"]) == ("WhatsApp", "Zoé", "Déjà là ? &lt;b&gt;x&lt;/b&gt;") and "transient" not in c["hints"])
    notifications.ActionInvoked(c["id"], "default"); wait(lambda: os.path.exists(home + "/opened")); check("a click opens its app in the mirror", open(home + "/opened").read() == "--open net.whatsapp.WhatsApp\n"); check("in a place of its own, not in the service's", open(home + "/apart").read() == "omaphone --open net.whatsapp.WhatsApp\n")
    c = add(3, "com.example.bank", "Banque", "", "Votre code est 123456"); check("a sign-in code isn't kept", c and c["hints"].get("transient") == True)
    check("it wears its app's logo, asked to the iPhone", c and c["icon"] == "omaphone.com.example.bank" and cards[0]["icon"] == "omaphone")
    n = add(30, "net.whatsapp.WhatsApp", "Zoé", "", "Encore"); check("a logo it hasn't got is asked for once", n and n["icon"] == "omaphone" and sorted(open(home + "/asked").read().split()[1::2]) == ["com.apple.mobilephone", "com.example.bank", "net.whatsapp.WhatsApp"])
    inbox[:] = [("Alex Test", "+33600000001", "On mange où ?"), ("Ada Test", "+33600000002", "Ok")]
    c = add(4, "com.apple.MobileSMS", "Alex Test", "", "On mange où ?"); check("a message can be answered", c and "reply" in c["actions"] and "Répondre" in c["actions"])
    who = call("Read", dbus.UInt32(c["id"])); check("the window gets who and what", who and tuple(map(str, who)) == ("Alex Test", "On mange où ?"))
    r = call("Reply", dbus.UInt32(c["id"]), "Chez moi\nà 20 h"); check("the answer goes to the one who wrote", r == (True,) and len(pushed) == 1 and "TEL:+33600000001\r\n" in pushed[0][0] and "Chez moi\r\nà 20 h\r\n" in pushed[0][0] and pushed[0][1:] == ("telecom/msg/outbox", 0o600))
    check("nothing is left on disk", not [f for f in os.listdir(home) if "reply" in f])
    g = add(5, "com.apple.MobileSMS", "Famille", "", "On mange où ?"); check("a group can't be answered", g and "reply" not in g["actions"])
    r = call("Reply", dbus.UInt32(g["id"]), "non"); check("and refuses it if asked anyway", r == (False,) and len(pushed) == 1)
    g = add(50, "com.apple.MobileSMS", "Alex Test", "À vous et Ada", "On mange où ?"); check("nor one without a name", g and "reply" not in g["actions"] and "À vous et Ada" in g["body"])
    state["slow"] = True; r = call("Reply", dbus.UInt32(c["id"]), "Plus tard", most=0.3); g = add(53, "net.whatsapp.WhatsApp", "Zoé", "", "Entre-temps"); check("an answer that isn't confirmed holds nothing up", r is None and len(pushed) == 2 and g and g["body"] == "Entre-temps")
    state["crowd"] = 900; n = len(cards); add(51, "net.whatsapp.WhatsApp", "Zoé", "", "Une"); check("a crowd around it doesn't silence it", wait(lambda: len(cards) > n, 8) and cards[-1]["body"] == "Une" and add(52, "net.whatsapp.WhatsApp", "Zoé", "", "Deux")["body"] == "Deux")
    say(2, 2); check("read on the iPhone, gone here", wait(lambda: 1 in closed))
    notes[6] = ("com.apple.RemotePairing.AuditActivityNotifications", "Device Hub", "", "viewed"); say(0, 6); wait(most=0.8); check("Apple's notice that it is watched is left on the iPhone", not cleared and cards[-1]["title"] != "Device Hub")
    wish(told_here={"com.google.Gmail": {"process": "python3"}}); its = Mirror(BUS, "/org/omaphone/Mirror"); mirror = dbus.service.BusName("org.omaphone.Mirror", BUS); say(0, 6); wait(most=0.8); check("and with a mirror open here as well", not cleared)
    check("no double of what this computer tells", add(7, "com.google.Gmail", "Zoé", "Objet", "Texte") is None)
    wish(told_here={"com.google.Gmail": {"process": "no-such-program"}}); c = add(8, "com.google.Gmail", "Zoé", "Objet", "Texte"); check("shown when it doesn't", c and c["body"] == "Objet\nTexte")
    BOTH = 0b11000; ring = lambda uid, who, flags=BOTH: add(uid, "com.apple.mobilephone", who, "", "Appel entrant", flags=flags, kind=1); lines = lambda: open(home + "/opened").read().split("\n")[:-1]
    c = ring(20, "Zoé"); check("a call stays, with its two buttons", c and c["hints"].get("urgency") == 2 and c["app"] == "notify-send" and c["actions"][2:] == ["answer", "Décrocher", "refuse", "Refuser"] and (c["title"], c["body"]) == ("Zoé", "Appel entrant · Téléphone"))
    check("it isn't kept afterwards", c["hints"].get("transient") == True); check("the mirror knows that it rings", told_of("Call") == "ringing")
    n = len(lines()); notifications.ActionInvoked(c["id"], "default"); check("a click beside them only opens the mirror", wait(lambda: len(lines()) > n) and lines()[-1] == "" and (20, 0) not in acted)
    notifications.ActionInvoked(c["id"], "answer"); check("answered from here", wait(lambda: acted[-1:] == [(20, 0)])); say(2, 20, kind=1); check("it rings no more: its card goes", wait(lambda: c["id"] in closed)); check("somebody may be talking", told_of("Call") == "taken")
    call("CallOver"); check("until the mirror has seen that nobody is", told_of("Call") == "")
    c = ring(21, "Zoé"); notifications.ActionInvoked(c["id"], "refuse"); check("declined from here", wait(lambda: acted[-1] == (21, 1))); say(2, 21, kind=1); check("and over", wait(lambda: c["id"] in closed) and told_of("Call") == "")
    c = ring(22, "Zoé"); say(2, 22, kind=1); wait(lambda: c["id"] in closed); m = add(23, "com.apple.mobilephone", "Zoé", "", "Appel manqué", flags=BOTH, kind=2); check("missed, it is told like the rest, and kept", m and m["app"] == "Téléphone" and "answer" not in m["actions"] and "transient" not in m["hints"] and "urgency" not in m["hints"] and told_of("Call") == "")
    c = ring(24, "Zoé", 0b10000); check("only what the iPhone allows is offered", c and "answer" not in c["actions"] and "refuse" in c["actions"]); say(2, 24, kind=1); wait(lambda: c["id"] in closed)
    c = ring(25, "Zoé", BOTH | 1); check("one that is silent there is no more here", c and c["hints"].get("urgency") == 0 and "answer" not in c["actions"] and c["hints"].get("transient") == True); say(2, 25, kind=1)
    notes.clear(); there = home + "/told"; wish(told_here={"com.apple.mobilephone": {"file": there}})
    open(there, "w").write("1"); os.utime(there, (time.time() - 12,) * 2); c = ring(60, "Zoé"); check("a call waits to be told here", c is None and told_of("Call") == "ringing"); check("and is shown if only something older was", wait(lambda: cards and cards[-1]["title"] == "Zoé" and "answer" in cards[-1]["actions"], 3)); say(2, 60, kind=1); wait(most=0.3); call("CallOver"); notes.clear()
    n = len(cards); c = ring(61, "Zoé"); os.utime(there); wait(most=1.6); check("told here, it isn't shown twice", c is None and len(cards) == n and told_of("Call") == "ringing"); say(2, 61, kind=1); wait(most=0.3); call("CallOver"); notes.clear(); wish()
    open(home + "/hush", "w").close(); check("the desktop's quiet goes for calls too", ring(26, "Zoé") is None and told_of("Call") == "ringing"); say(2, 26, kind=1); os.unlink(home + "/hush"); notes.clear()
    c = ring(27, "Zoé"); goes(); check("out of reach while it rings, its card doesn't stay", wait(lambda: c["id"] in closed) and told_of("Link") == "waiting"); notes.clear()
    wait(most=0.6); n = len(cards); say(0, 8); wait(most=0.5); check("gone, it says nothing", len(cards) == n)
    now = time.time(); W = "net.whatsapp.WhatsApp"; notes.update({60: (W, "Avant", "", "x", now - 600), 61: (W, "Hier", "", "x", now - 86400), 62: (W, "Manquée", "", "x", now + 2), 63: (W, "Ailleurs", "", "x", now + 7200)}); n = len(cards); wait(most=1.2)
    allowed[0] = False; comes(); wait(lambda: len(cards) > n, 4); wait(most=0.5); check("back, it tells what came meanwhile and nothing older", [c["title"] for c in cards[n:]] == ["Manquée"])
    goes(); wait(most=0.4); comes(); wait(most=1.6); check("gone and back at once, it doesn't say it twice", [c["title"] for c in cards[n:]] == ["Manquée"] and told_of("Link") == "ready")
    state["mute"] = 1; c = add(64, W, "Zoé", "", "Redite"); check("asked again when no answer came", c is None and wait(lambda: cards[-1]["body"] == "Redite", 8))
    wait(most=2.2); goes(); wait(most=0.4); notes.clear(); notes.update({70 + k: (W, f"n{k}", "", "x", time.time() + 1 + (k * 7) % 13) for k in range(13)}); n = len(cards); wait(most=1.1); comes(); wait(lambda: len(cards) >= n + 10, 5); wait(most=0.5); check("the ten latest, in their order", [c["title"] for c in cards[n:]] == [f"n{k}" for k in sorted(range(13), key=lambda k: (k * 7) % 13)[3:]]); wait(most=2.2); notes.clear()
    # Away for longer: it is called, by its own channel when it opens one, and never as a whole.
    goes(); wait(most=0.2); OWN and channel.listen(); back = wait(lambda: told_of("Link") == "ready", 7); check("far, it is called again" if OWN else "far, it is waited for", back == OWN and not state.get("whole")); back or comes(); wait(lambda: told_of("Link") == "ready", 5); wait(most=1.6)
    if OWN:
        n = channel.lines; channel.move(0x20); wait(lambda: SOURCE in channel.on); c = add(65, W, "Zoé", "", "Ailleurs"); check("what it offers can move meanwhile", c and c["body"] == "Ailleurs" and channel.lines == n)
        channel.shares = False; channel.move(0x20); check("switched off on the iPhone, it says so", wait(lambda: told_of("Link") == "refused", 8)); channel.shares = True; channel.by = 0; check("and on again, it comes back", wait(lambda: told_of("Link") == "ready", 8))
        n = channel.lines; channel.cut(); check("cut by the iPhone alone, it is opened again", wait(lambda: channel.lines == n + 1 and told_of("Link") == "ready", 6))
    if OWN:
        # How loud it plays: quiet while the computer plays its sound, and as it was afterwards.
        loud = lambda: told_of("Loudness"); kept = lambda: [f for _, _, fs in os.walk(home + "/state") for f in fs if f == "loud"]
        call("CallOver"); check("how loud it plays is known", wait(lambda: loud() == "0.5625"))
        call("Quiet", True, True); check("asked to, it keeps quiet", wait(lambda: player["loud"] == 0 and loud() == "0.0")); check("what it is owed is on disk", kept() == ["loud"])
        call("Quiet", False, False); check("and gets back exactly what it had", wait(lambda: player["loud"] == 9 and not kept()) and player["most"] == 9)
        call("Quiet", True, True); wait(lambda: player["loud"] == 0); plays(False); player["ringer"] = True; call("Quiet", False, False); wait(most=1.2); check("with nothing playing, how loud it rings is as before", (player["loud"], player["rings"]) == (0, 8) and kept() == ["loud"])
        plays(True); check("and it gets it back once something plays", wait(lambda: player["loud"] == 9 and not kept()) and player["rings"] == 8); player["ringer"] = False
        call("Quiet", True, True); wait(lambda: player["loud"] == 0); BUS.release_name("org.omaphone.Mirror"); check("the mirror gone, however it went, it gets it back", wait(lambda: player["loud"] == 9 and not kept())); mirror = dbus.service.BusName("org.omaphone.Mirror", BUS)
        call("Quiet", True, True); wait(lambda: player["loud"] == 0); goes(); wait(most=0.4); player["loud"] = 0; comes(); wait(lambda: told_of("Link") == "ready", 7); call("Quiet", False, False); check("out of reach meanwhile, it is still owed", wait(lambda: player["loud"] == 9 and not kept()))
        call("Quiet", True, True); wait(lambda: player["loud"] == 0); check("it says that it plays", told_of("Player") == "playing"); player["loud"] = 3; tells(); check("made louder there, it is wanted there, and it says so", wait(lambda: told_of("Player") == "louder") and not kept()); call("Quiet", False, False); wait(most=0.5); check("nobody touches it then", player["loud"] == 3)
        player["loud"] = 9; tells(); wait(most=0.2); plays(False); call("Quiet", True, False); wait(most=1.0); check("paused, it waits", told_of("Player") == "paused" and player["loud"] == 9); plays(True); check("until it plays", wait(lambda: player["loud"] == 0)); call("Quiet", False, False); wait(lambda: player["loud"] == 9 and not kept())
        call("Quiet", True, True); wait(lambda: player["loud"] == 0); c = ring(28, "Zoé"); call("Quiet", False, False); wait(most=1.0); check("while it rings, its buttons are left alone", player["loud"] == 0 and kept() == ["loud"])
        say(2, 28, kind=1); wait(lambda: told_of("Call") == "taken"); wait(most=0.5); check("nor while somebody may be talking", player["loud"] == 0); call("CallOver"); check("and it gets it back once that is over", wait(lambda: player["loud"] == 9 and not kept())); notes.clear()
        channel.by = 0; player["there"] = False; channel.move(0x10); wait(lambda: SOURCE in channel.on); c = add(66, W, "Zoé", "", "Sans volume"); check("an iPhone that doesn't tell still sends its notifications", c and c["body"] == "Sans volume" and wait(lambda: float(loud()) < 0)); player["there"] = True; channel.by = 0; channel.move(0); wait(lambda: loud() == "0.5625")
    c = add(9, "com.apple.MobileSMS", "Alex Test", "", "On mange où ?"); check("back, it works again, without answers when refused", c and "reply" not in c["actions"])
    log = open(home + "/log").read(); check("the log holds no text nor name", not any(w in log for w in ("Alex", "Zoé", "mange", "+336", "123456"))); check("still running", p.poll() is None)
    print("log:", log.replace("\n", " | "))
    t = os.times; ticks = sum(int(x) for x in open(f"/proc/{p.pid}/stat").read().split()[13:15]); rss = [l for l in open(f"/proc/{p.pid}/status") if l.startswith("VmRSS")][0].split()[1]; print(f"memory {int(rss) / 1024:.1f} MB, processor {ticks * 10} ms in all")
    began = time.monotonic(); p.terminate(); p.wait(5); check("it leaves at once, even in the middle of an answer", time.monotonic() - began < 1); check("and takes it away", not [f for f in os.listdir(home) if "reply" in f])
    if OWN:
        there = lambda: BUS.name_has_owner("org.omaphone.Notifications"); p = start(); wait(there, 5); wait(lambda: told_of("Loudness") == "0.5625", 8); BUS.request_name("org.omaphone.Mirror"); call("Quiet", True, True); wait(lambda: player["loud"] == 0); p.kill(); p.wait(5); BUS.release_name("org.omaphone.Mirror"); channel.cut()
        p = start(); check("killed while it was quiet, the next one gives it back", wait(lambda: player["loud"] == 9 and not kept(), 8)); p.terminate(); p.wait(5); BUS.request_name("org.omaphone.Mirror")
    channel.cut(); wait(most=1.1); notes.clear(); notes.update({80: (W, "Pendant l’arrêt", "", "x"), 81: (W, "Bien avant", "", "x", time.time() - 60)}); n = len(cards); p = start(); wait(lambda: len(cards) > n, 5); wait(most=0.5); check("started again, it tells what came meanwhile", [c["title"] for c in cards[n:]] == ["Pendant l’arrêt"])
    p.terminate(); p.wait(5)
finally: p.poll() is None and p.kill()
print(f"{sum(map(bool, results))} of {len(results)} passed"); sys.exit(not all(results))
