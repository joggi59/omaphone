#!/bin/bash
# Ten minutes of a picture that moves, the controls and the settings coming and going, and another size now and then:
# the memory must stay what it was. usage: tests/long.sh [program] [minutes]
cd "$(dirname "$0")/../.." || exit 1; P=$(realpath "${1:-target/release/omaphone}"); . app/tests/desktop.sh; trap desktop_ends EXIT; desktop
export FAKE_STREAM=$D/film.h265 FAKE_SCENE="state searching,color 9,screen 1320 2868,unlocked,state ready,play 100000"; film "$FAKE_STREAM"
apart long "$P" > "$D/log" 2>&1 & sleep 5; M=$(pgrep -f "^$P" | tail -1); L=$((${2:-10} * 60))
for ((s = 0; s <= L; s += 5)); do
  (( s % 60 )) || awk -v m=$((s / 60)) '/^(Pss|Private_Dirty):/{v[$1]=$2/1024} END{printf "%2d min  %4d MB, %4d its own\n", m, v["Pss:"], v["Private_Dirty:"]}' "/proc/$M/smaps_rollup" || { echo "it ended"; tail -5 "$D/log"; exit 1; }
  case $((s / 5 % 6)) in
    0) hyprctl dispatch "hl.dsp.window.resize({ x = $((330 + s % 90)), y = 720, window = \"class:omaphone\" })" >/dev/null ;;
    1) hyprctl dispatch 'hl.dsp.focus({ window = "class:omaphone" })' >/dev/null; wtype -k F1 ;;
    2) wtype -k Escape ;;
    3) hyprctl dispatch 'hl.dsp.focus({ workspace = 2 })' >/dev/null ;;
    4) hyprctl dispatch 'hl.dsp.focus({ workspace = 1 })' >/dev/null ;;
  esac; sleep 5
done
echo "threads $(ls "/proc/$M/task" | wc -l), files $(ls "/proc/$M/fd" | wc -l)"; grep -v "^$" "$D/log" | head -5
