#!/bin/bash
# The real window with a fake iPhone, in an invisible desktop. Each test has a home, a bus and a process of its own,
# and they run together. usage: tests/window.sh [app::controls…]   (SHOTS=<folder> keeps the pictures)
cd "$(dirname "$0")/../.." || exit 1; . app/tests/desktop.sh
T=$(nice cargo test --profile quick --no-run -p omaphone --bin omaphone 2>&1 | sed -n 's/.*Executable.*(\(.*\))/\1/p'); T=$(realpath "$T"); [[ -x $T ]] || { echo "the tests don't build"; exit 1; }
trap desktop_ends EXIT; desktop
export FAKE_STREAM=$D/film.h265 FAKE_FINE=$D/fine.h265 FAKE_SMALL=$D/small.h265 FAKE_PICTURE_half=$D/half.h265 FAKE_PICTURE_whole=$D/whole.h265
film $FAKE_STREAM & film $FAKE_FINE yuvj444p 1320x2872 & film $FAKE_SMALL yuvj420p 688x1504 & colours $FAKE_PICTURE_half yuvj420p & colours $FAKE_PICTURE_whole yuvj444p &
for p in 'plain 0x305080 white' 'bubble 0x305080 white 1' 'busy 0x305080 yellow 1' 'later 0x305080 yellow' 'other 0x80a050 white 1'; do n=${p%% *}; export FAKE_PICTURE_$n=$D/$n.h265; shows $D/$n.h265 ${p#* } & done; wait $(jobs -p | tail -n +2)
export FAKE_BOTH=$D/both.h265; cat $FAKE_FINE $FAKE_STREAM > $FAKE_BOTH
(( $# )) || set -- $("$T" --ignored --list 2>/dev/null | sed -n 's/^\(app\|reply\)::tests::\(.*\): test$/\1::\2/p')
one(){ local B=$D/${1/::/-}
  # They share one clipboard, so those that use it take turns.
  case $1 in app::typing | reply::writing) exec 9> "$D/clipboard"; flock 9 ;; esac
  apart "${1/::/-}" timeout 60 "$T" --ignored --nocapture --exact "${1/::/::tests::}" > "$D/${1/::/-}.log" 2>&1 && echo "ok     $1" || { echo "FAILED $1"; grep -vE '^(running|test |$|failures|----|note)' "$D/${1/::/-}.log" | tail -12; touch "$D/failed"; }
  for f in "$B"/*.pam; do [[ -n ${SHOTS:-} && -e $f ]] && ffmpeg -v error -y -i "$f" "$SHOTS/$(basename "${f%.pam}").png"; done; }
# Each takes its share of the graphics chip's memory, which more of them at once may run out of.
# How evenly pictures follow each other is only worth something when nothing else runs, and what covers one window covers all.
P=() alone=()
for t; do [[ $t == app::@(evenly|covered) ]] && { alone+=("$t"); continue; }; while (( $(jobs -rp | wc -l) > 8 )); do sleep 0.2; done; one "$t" & P+=($!); done; (( ${#P[@]} )) && wait "${P[@]}"
for t in "${alone[@]}"; do one "$t"; done; [[ ! -e $D/failed ]]
