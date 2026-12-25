#!/bin/bash
# What the mirror costs in an invisible desktop, itself and the compositor that shows it, while the iPhone's picture
# stands still, moves in part, and moves everywhere. One after the other: they would disturb each other.
# usage: tests/cost.sh [program, target/release/omaphone by default] [film.h265…]   (SECONDS_EACH=6, THREADS=5)
cd "$(dirname "$0")/../.." || exit 1; P=$(realpath "${1:-target/release/omaphone}"); shift; FILMS=(); for f; do FILMS+=("$(realpath "$f")"); done
. app/tests/desktop.sh; trap desktop_ends EXIT; DESKTOP='hl.config({ decoration = { blur = { enabled = true, size = 10, passes = 4 } } })' desktop
if (( ! ${#FILMS[@]} )); then
  # As the iPhone encodes: what stands still takes next to nothing…
  like="-pix_fmt yuvj420p -c:v libx265 -preset fast -x265-params log-level=none:qp=32:bframes=0:ref=2:weightp=0:rc-lookahead=0:scenecut=0:repeat-headers=1:keyint=600:range=full:wpp=1:slices=1:frame-threads=1 -f hevc"
  ffmpeg -v error -f lavfi -i "testsrc2=s=1328x2896:r=60:d=0.017" -vf "tpad=stop_mode=clone:stop=599" $like "$D/still.h265" & film "$D/part.h265" & ffmpeg -v error -f lavfi -i "testsrc2=s=1328x2896:r=60:d=1.5" $like "$D/all.h265" & wait %2 %3 %4 2>/dev/null
  # Then the same to the last byte, but for its number.
  python3 - "$D/still.h265" <<'F'
import re, sys
data = open(sys.argv[1], "rb").read(); cut = [m.start() for m in re.finditer(b"\0\0\1", data)] + [len(data)]
parts = [data[a:b].rstrip(b"\0") for a, b in zip(cut, cut[1:])]; calm = [i for i, p in enumerate(parts) if p[3] >> 1 & 63 < 16][40:]
for i in calm: parts[i] = parts[calm[0]][:5] + parts[i][5:7] + parts[calm[0]][7:]
open(sys.argv[1], "wb").write(b"".join(b"\0" + p for p in parts))
F
  FILMS=("$D"/{still,part,all}.h265)
fi
COMPOSITOR=$(pgrep -f "Hyprland -c $D/desktop.lua" | tail -1)
for f in "${FILMS[@]}"; do film=$(basename "$f" .h265)
  export FAKE_STREAM=$f FAKE_SCENE="state searching,color 9,screen 1320 2868,unlocked,state ready,play 9"
  apart $film "$P" > "$D/$film.log" 2>&1 & A=$!; sleep 3; M=$(pgrep -f "^$P" | tail -1)
  echo "== $film"; app/tests/cost.py "${SECONDS_EACH:-6}" mirror="$M" desktop="$COMPOSITOR"; kill "$M"; wait $A 2>/dev/null
done
