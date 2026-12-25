#!/bin/bash
# What really comes out of the speakers when the network is uneven: a PipeWire of its own, with an output nobody
# hears, records it. A tone is played, so whatever breaks it shows. usage: tests/sound.sh [ms held once a second]…
cd "$(dirname "$0")/../.." || exit 1; P=$(realpath "${PROGRAM:-target/quick/omaphone}"); . app/tests/desktop.sh; trap desktop_ends EXIT; desktop; unset PIPEWIRE_RUNTIME_DIR PIPEWIRE_REMOTE
cat > "$D/pipewire.conf" <<'F'
context.properties = { core.daemon = true, core.name = pipewire-0, support.dbus = false, default.clock.rate = 48000, default.clock.quantum = 1024 }
context.spa-libs = { audio.convert.* = audioconvert/libspa-audioconvert, support.* = support/libspa-support }
context.modules = [ { name = libpipewire-module-protocol-native }, { name = libpipewire-module-metadata }, { name = libpipewire-module-spa-node-factory }
  { name = libpipewire-module-client-node }, { name = libpipewire-module-access }, { name = libpipewire-module-adapter }, { name = libpipewire-module-link-factory } ]
context.objects = [ { factory = adapter, args = { factory.name = support.null-audio-sink, node.name = ear, media.class = Audio/Sink, audio.position = [ FL FR ], object.linger = true, adapter.auto-port-config = { mode = dsp, monitor = true, position = preserve } } } ]
F
pipewire -c "$D/pipewire.conf" > "$D/pipewire.log" 2>&1 & sleep .4
for late in "${@:-0}"; do
  export FAKE_SOUND=$PWD/app/tests/tone.eld FAKE_LATE=$late FAKE_SCENE="state searching,color 9,screen 1320 2868,unlocked,state ready,picture,pause 0.5,sound 80"
  export PIPEWIRE_PROPS="{ adapter.auto-port-config = { mode = dsp, monitor = false, position = preserve } }"
  apart "late$late" "$P" > "$D/log$late" 2>&1 & A=$!
  for _ in {1..60}; do pw-link -o 2>/dev/null | grep -q ^omaphone: && break; sleep .1; done
  pw-record --target 0 --format f32 --rate 48000 --channels 2 -P '{ node.name = recorder, adapter.auto-port-config = { mode = dsp, monitor = false, position = preserve } }' "$D/$late.wav" 2>/dev/null & R=$!
  for _ in {1..20}; do pw-link -i 2>/dev/null | grep -q ^recorder: && break; sleep .05; done
  for c in FL FR; do pw-link ear:monitor_$c recorder:input_$c; pw-link omaphone:output_$c ear:playback_$c; done
  sleep "${LISTEN:-12}"; kill -INT $R; M=$(pgrep -f "^$P" | tail -1); [[ -n $M ]] && kill "$M"; wait $A $R 2>/dev/null
  python3 - "$D/$late.wav" "$late" <<'F'
import array, sys
data = open(sys.argv[1], "rb").read(); v = array.array("f"); at = data.index(b"data") + 8; v.frombytes(data[at:at + (len(data) - at) // 8 * 8]); left = v[::2]
begin = next((i for i, x in enumerate(left) if abs(x) > .01), None)
if begin is None: sys.exit("nothing was heard")
left = left[begin + 480:]
rough = [i for i in range(1, len(left)) if abs(left[i] - left[i - 1]) > .035]  # the tone's own is .02
loud = [max(abs(x) for x in left[i:i + 240]) for i in range(0, len(left) - 240, 240)]
print(f"held {sys.argv[2]:>3} ms: {len(left) / 48000:.1f} s heard, {len(set(i // 480 for i in rough))} clicks, {sum(x < .2 for x in loud) * 5} ms too faint, in seconds {sorted(set(i * 5 // 1000 for i, x in enumerate(loud) if x < .2))}")
F
done
