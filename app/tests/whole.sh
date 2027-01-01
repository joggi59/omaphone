#!/bin/bash
# The whole program, driven by a pointer and a keyboard the compositor takes for real ones. Each test has an invisible
# desktop of its own: there is only one keyboard in each. usage: tests/whole.sh [test…]   (SHOTS=<folder> keeps pictures)
cd "$(dirname "$0")/../.." || exit 1
if [[ -z ${WHOLE:-} ]]; then
  WHOLE=$(nice cargo test --profile quick --no-run -p omaphone --test whole 2>&1 | sed -n 's/.*Executable.*(\(.*\))/\1/p'); export WHOLE=$(realpath "$WHOLE"); [[ -x $WHOLE ]] || { echo "the test doesn't build"; exit 1; }
  (( $# )) || set -- the_whole_program a_message_is_answered closed_and_opened_at_once sliders_by_hand held_by_what_is_above with_its_service copied_as_on_a_mac pictures_for_its_photos dropped_from_elsewhere
  for t; do "$0" "$t" & P+=($!); done; bad=0; for p in "${P[@]}"; do wait "$p" || bad=1; done; exit $bad
fi
. app/tests/desktop.sh; trap desktop_ends EXIT; desktop; export FAKE_STREAM=$D/film.h265; film "$FAKE_STREAM"
apart whole timeout 90 "$WHOLE" --ignored --nocapture --exact "$1" > "$D/log" 2>&1; end=$?
(( end )) && { echo "FAILED $1"; grep -vE '^(running|test |$|failures|----|note)' "$D/log" | tail -12; } || { echo "ok     $1"; [[ -n ${SAYS:-} ]] && grep -vE "^(running|test |$)" "$D/log"; grep -E '^[a-z].* ms' "$D/log" | sed 's/^/       /'; }
[[ -n ${SHOTS:-} ]] && cp "$D/whole/controls.png" "$SHOTS/$1.png" 2>/dev/null; exit $end
