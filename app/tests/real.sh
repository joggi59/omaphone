#!/bin/bash
# With the real iPhone: how long it takes to connect and to answer a tap. Nobody sees nor hears it: it runs in an
# invisible desktop, leaves the sound on the iPhone, and only starts when that one is locked, so in nobody's hand.
# It opens the Calculator, adds digits and takes them away again. Whoever asks for the mirror meanwhile gets it.
# usage: tests/real.sh <report>, or --tidy after a trial that was cut short   (PROGRAM=<another omaphone>, STAY=<ms at the end>, AWAY=<seconds on another workspace>, CUT=<seconds out of
# reach>, RELOCK=yes: locked and opened again, LONGEST=<seconds for all of it>, SHORT=<ms>,<ms>…: how short a tap can be, QUICK=yes,no,yes…: what comes confirmed at once or not, LOG=<file>, TRACE=<file for all that the mirror wrote>, TAPS=no, BETWEEN=<ms between two taps>, HELD=<ms each lasts>, MANY=<up to 8>; with the trial build, FILM=<file>, OMAPHONE_FIND=<names of
# keys, to be held one after the other>, OMAPHONE_ASKS=Calculator: that one plays iOS's passcode screen, and 123456 the passcode, or LEAVE=<ms after which it is closed while it looks for a key that isn't there>)
# TRY=by_hand: step by step, each picture looked at first, with APP=<what is opened>, BY_HAND=<folder> and LONGEST=1500 (see by_hand in whole.rs)
# TRY=back_in_tips: another trial, in Tips, with OMAPHONE_TIP=<what is opened there> and WAYS=back.30.7,…
# TRY=in_motion: its first page goes up and down (PROGRAM=<the trial build>, DUMP=<file for what comes>, STEPS=plates,fling,gently,rest.<ms>,away.<ms>,record,pace.no,room.<kbit/s>,slow.yes: as if the network had got slow,back.<ms>: how soon after that the finest picture is tried again,count.<words>: another way to tell the iPhone how much came, see trial::counted,relock.<slide, once or all>: locked and opened again, as if it had missed that much, OMAPHONE_ENCODER=1:
# what the iPhone's encoder says of itself, OMAPHONE_MODE=<number> and OMAPHONE_TOP=<Mbit/s>: another way to ask for the picture)
cd "$(dirname "$0")/../.." || exit 1; REPORT=$(realpath -m -- "${1:?a file for the report}"); export REPORT; REAL=$HOME RUN=$XDG_RUNTIME_DIR BUS=$DBUS_SESSION_BUS_ADDRESS
ASK=${ASK:-target/trial/quick/omaphone} # built with --features trial --target-dir target/trial
busctl --user status org.omaphone.Mirror >/dev/null 2>&1 && { echo "the mirror is open: nothing was tried"; exit 1; }
[[ ${1:-} == --tidy || $(timeout 25 "$ASK" --ask locked | tail -1) == "Some(true)" ]] || { echo "the iPhone is in use, or out of reach"; exit 1; }
light=$(timeout 25 "$ASK" --ask light | tail -1)
WHOLE=$(nice cargo test --profile quick --no-run -p omaphone --test whole 2>&1 | sed -n 's/.*Executable.*(\(.*\))/\1/p'); WHOLE=$(realpath "$WHOLE")
. app/tests/desktop.sh; trap desktop_ends EXIT; desktop
B=$D/real; mkdir -p "$B/.local/share" "$B/.config/omaphone"; ln -s "$REAL/.local/share/omaphone" "$B/.local/share/omaphone"
printf '[General]\nclipboard=false\nvolume=0\nlight=0\nphoneHeight=%s\n' "${HEIGHT:-820}" > "$B/.config/omaphone/omaphone.conf"
printf '#!/bin/sh\nexec env XDG_RUNTIME_DIR=%s DBUS_SESSION_BUS_ADDRESS=%s secret-tool "$@"\n' "$RUN" "$BUS" > "$D/secret-tool"; chmod +x "$D/secret-tool"
# A trial that was cut short leaves the iPhone open and dim: a mirror locks it and gives its light back.
tidy(){ [[ -e $REAL/.local/share/omaphone/light || $(HOME=$REAL timeout 25 "$ASK" --ask locked | tail -1) == "Some(false)" ]] || return 0
  apart tidy env -u OMAPHONE_ENGINE HOME="$B" WAKE=1500 OMAPHONE_SILENT=1 timeout 20 "$ASK" > "$D/tidy.log" 2>&1; echo "tidied: $(HOME=$REAL timeout 25 "$ASK" --ask locked | tail -1), light $(HOME=$REAL timeout 25 "$ASK" --ask light | tail -1)"; }
[[ ${1:-} == --tidy ]] && { tidy; exit; }
# In the mirror's place on the real bus: the notification service does as with any mirror.
env DBUS_SESSION_BUS_ADDRESS="$BUS" python3 - "$D/wanted" "unix:path=$B/bus" <<'F' &
import dbus, dbus.service, sys
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib
DBusGMainLoop(set_as_default=True); I = "org.omaphone.Mirror"; bus = dbus.SessionBus()
class Mirror(dbus.service.Object):
    def wanted(self): open(sys.argv[1], "w").close()
    @dbus.service.method(I)
    def Show(self): self.wanted()
    @dbus.service.method(I, in_signature="s")
    def Open(self, app): self.wanted()
    @dbus.service.method(I)
    def Close(self): pass
    @dbus.service.method(I, out_signature="a{sv}")
    def State(self): return dbus.Dictionary({}, signature="sv")
name = dbus.service.BusName(I, bus); it = Mirror(bus, "/org/omaphone/Mirror"); GLib.MainLoop().run()
F
place=$!
apart real env -u OMAPHONE_ENGINE OMAPHONE_SILENT=1 OMAPHONE_SECRET_TOOL="$D/secret-tool" timeout "${LONGEST:-110}" "$WHOLE" --ignored --nocapture --exact "${TRY:-with_the_iphone}" > "$D/log" 2>&1 & A=$!
while kill -0 $A 2>/dev/null; do
  # Theirs is started apart from this script's own programs, which end with it.
  [[ -e $D/wanted ]] && { echo "the mirror was asked for: stopped"; tried="${PROGRAM:-target/quick/omaphone}( |\$)"; pkill -TERM -f "$tried"; kill $place
    for _ in {1..80}; do pgrep -f "$tried" >/dev/null || break; sleep .1; done; kill $A 2>/dev/null
    env HOME="$REAL" XDG_RUNTIME_DIR="$RUN" DBUS_SESSION_BUS_ADDRESS="$BUS" setsid -f uwsm-app -- ${MIRROR:-gtk-launch omaphone.desktop} > /dev/null 2>&1; exit 3; }
  sleep .1
done
wait $A; end=$?; [[ -n ${LOG:-} ]] && cp "$D/log" "$LOG"; [[ -n ${TRACE:-} ]] && cat "$B"/log* > "$TRACE"; grep -vE '^(running|test |$|failures|----|note)' "$D/log" | head -${LINES_MOST:-56}; kill $place
echo "light before $light, after $(HOME=$REAL timeout 25 "$ASK" --ask light | tail -1)"
[[ -e $REAL/.local/share/omaphone/light ]] && { echo "ITS LIGHT WASN'T GIVEN BACK"; end=1; }
[[ $(HOME=$REAL timeout 25 "$ASK" --ask locked | tail -1) == "Some(true)" ]] && echo "locked again" || { echo "NOT LOCKED"; tidy; end=1; }; exit $end
