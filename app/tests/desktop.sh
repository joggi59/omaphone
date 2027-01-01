# An invisible desktop, apart from the one in use: Hyprland, with Omarchy's helpers and the rules Omaphone comes
# with, inside a labwc that has no screen. Nothing done there reaches the session it is started from.
# LABWC=<its binary>, when it isn't installed. Sourced: `desktop` starts it, `desktop_ends` stops it.
TESTS=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); LABWC=${LABWC:-labwc}
command -v "$LABWC" >/dev/null || { echo "these tests need labwc (LABWC=<its binary>)"; exit 1; }
[[ $LABWC == */usr/bin/labwc ]] && export LD_LIBRARY_PATH=${LABWC%/bin/labwc}/lib # beside its own libraries
desktop(){
  D=$(mktemp -d -p "${TMPDIR:-/tmp}" omi.XXX); mkdir -p "$D/home/.local/state" "$D/labwc"
  cp -rL "$HOME/.local/state/omarchy" "$D/home/.local/state/" 2>/dev/null
  cat > "$D/desktop.lua" <<F
dofile("/usr/share/omarchy/default/hypr/bootstrap.lua"); require("default.hypr.helpers")
-- Nobody has fingers here: swipe("3 left") does what Hyprland does once they have left the pad.
swipes = {}; local gesture = hl.gesture
hl.gesture = function(g) swipes[g.fingers .. " " .. g.direction] = g.action ~= "unset" and g or nil; return gesture(g) end
function swipe(way) local g = swipes[way]; if not g then return elseif g.action == "special" then hl.dispatch(hl.dsp.workspace.toggle_special(g.workspace_name)) else g.action() end end
${GESTURES-require('default.hypr.gestures')}
hl.monitor({ output = "WAYLAND-1", mode = "800x600", position = "9000x0", scale = 1 })
-- With room for a bar.
hl.monitor({ output = "eDP-1", mode = "3024x1964@120", position = "0x0", scale = 2, reserved = { top = 32, right = 0, bottom = 0, left = 0 } })
hl.config({ misc = { disable_hyprland_logo = true, disable_splash_rendering = true }, animations = { enabled = false } })
dofile("$TESTS/../../share/hyprland/omaphone.lua")
${DESKTOP:-}
F
  printf '#!/bin/sh\nexec env HOME=%s HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_SD_TARGET=1 HYPRLAND_NO_CRASHREPORTER=1 Hyprland -c %s/desktop.lua > %s/hyprland.log 2>&1\n' "$D/home" "$D" "$D" > "$D/hyprland"; chmod +x "$D/hyprland"
  export XDG_RUNTIME_DIR=$D; unset WAYLAND_DISPLAY DISPLAY HYPRLAND_INSTANCE_SIGNATURE
  WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=gles2 "$LABWC" -C "$D/labwc" -S "$D/hyprland" > "$D/labwc.log" 2>&1 & DESKTOP_PID=$!
  local s; for _ in {1..60}; do sleep .1; s=$(ls "$D/hypr" 2>/dev/null | head -1); [[ -n $s && -S $D/hypr/$s/.socket.sock ]] && break; done
  export HYPRLAND_INSTANCE_SIGNATURE=$s; for _ in {1..40}; do WAYLAND_DISPLAY=$(hyprctl instances -j 2>/dev/null | jq -r '.[0].wl_socket // empty' 2>/dev/null); [[ -n $WAYLAND_DISPLAY ]] && break; sleep .1; done; export WAYLAND_DISPLAY
  hyprctl output create headless eDP-1 >/dev/null; sleep .3; hyprctl output remove WAYLAND-1 >/dev/null; sleep .3; hyprctl dispatch 'hl.dsp.focus({ workspace = 1 })' >/dev/null
  hyprctl monitors -j | jq -e '.[0].name == "eDP-1"' >/dev/null || { echo "the invisible desktop didn't start: $D"; tail -3 "$D/hyprland.log"; exit 1; }
}
# A film of 1.5 s with a part that moves, of the iPhone's own size. usage: film <file> [yuvj444p: all of its colours] [<width>x<height>]
film(){ ffmpeg -v error -f lavfi -i "color=c=0x305080:s=${3:-1328x2896}:r=60:d=1.5" -f lavfi -i "testsrc2=s=440x360:r=60:d=1.5" -filter_complex "[0]drawgrid=w=97:h=89:t=3:c=white[b];[b][1]overlay=x='300+260*sin(t*4)':y='900+500*cos(t*3)'" -pix_fmt "${2:-yuvj420p}" -c:v libx265 -preset ultrafast -x265-params "log-level=none:bframes=0:repeat-headers=1:keyint=600:range=full" -f hevc "$1"; }
# One picture full of small colours, without any loss but that of half their detail, which sits where the iPhone's does. usage: colours <file> yuvj420p|yuvj444p
colours(){ ffmpeg -v error -f lavfi -i "testsrc2=s=332x724:r=60:d=0.017" -vf "scale=1328:2896:flags=neighbor,drawgrid=w=23:h=19:t=2:c=0xff6020,drawgrid=w=31:h=37:t=3:c=0x20c0ff,gblur=0.6,scale=out_range=full:out_color_matrix=bt709:out_h_chr_pos=0:out_v_chr_pos=256:flags=bicubic+accurate_rnd+full_chroma_int" -pix_fmt "$2" -frames:v 1 -c:v libx265 -preset ultrafast -x265-params "log-level=none:lossless=1:bframes=0:repeat-headers=1:range=full" -f hevc "$1"; }
# One picture of the iPhone's size: a ground, a dot in the lower half, and at its top what iOS shows there by itself, in red. usage: shows <file> <ground> <dot> [bubble]
shows(){ ffmpeg -v error -f lavfi -i "color=c=$2:s=1328x2896:r=60:d=0.017" -vf "drawbox=x=600:y=2000:w=120:h=120:c=$3:t=fill${4:+,drawbox=x=220:y=170:w=880:h=230:c=0xe02020:t=fill}" -pix_fmt yuvj420p -frames:v 1 -c:v libx265 -preset ultrafast -x265-params "log-level=none:bframes=0:repeat-headers=1:range=full" -f hevc "$1"; }
desktop_ends(){ kill $(jobs -p) 2>/dev/null; wait 2>/dev/null; pkill -f "Hyprland -c $D/desktop.lua"; [[ -n ${KEEP:-} ]] && echo "kept in $D" || rm -rf "$D"; }
# A home, a bus and a fake iPhone of its own for each program started. usage: apart <name> <command…>
apart(){ local B=$D/$1; shift; mkdir -p "$B/.local/share"; cp -r "$D/home/.local/state" "$B/.local/"
  dbus-daemon --config-file="$TESTS/bus.conf" --nofork --address="unix:path=$B/bus" >/dev/null 2>&1 & local bus=$!; sleep .15
  env -u XDG_CONFIG_HOME -u XDG_DATA_HOME -u XDG_STATE_HOME HOME="$B" BENCH="$B" DBUS_SESSION_BUS_ADDRESS="unix:path=$B/bus" OMAPHONE_ENGINE="${ENGINE:-$TESTS/fake-engine}" FAKE_PICTURE="$TESTS/picture.h265" FAKE_ORDERS="$B/orders" FAKE_SECRET="$B/secret" OMAPHONE_SECRET_TOOL="$TESTS/fake-secret-tool" OMAPHONE_SYSTEMCTL=true "$@"
  local end=$?; kill $bus; return $end; }
