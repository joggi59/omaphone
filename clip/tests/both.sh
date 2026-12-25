#!/bin/bash
# The bench of both.py, in a container of its own: nothing it does reaches the desktop in use.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --quiet --locked --manifest-path clip/Cargo.toml --profile service --features trial --config 'profile.service.lto="off"' --config 'profile.service.codegen-units=16' --target-dir target/clip/essai
part() { timeout 90 podman run --rm --network none --user 1234:1234 --security-opt label=disable -v /usr:/usr:ro -v "$PWD:/w:ro" --tmpfs /tmp:rw,mode=1777 -w /tmp registry.fedoraproject.org/fedora:45 python3 -I /w/clip/tests/both.py /w/target/clip/essai/service/omaphone-clip "$1" 2>&1 | sed "s/^/$1: /"; }
all=(); for p in ${1:-copies order trouble rest memory}; do part "$p" & all+=($!); done
bad=0; for p in "${all[@]}"; do wait "$p" || bad=1; done; exit $bad
