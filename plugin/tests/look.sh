#!/bin/bash
# Draws the open panel, in an invisible desktop of its own.
# usage: tests/look.sh <out.png> '<what the helper says, in JSON>' [language]
OUT=$(realpath -m "$1"); TOLD=${2:-null}; SPEAK=${3:-fr}; PLUGIN=$(cd "$(dirname "$0")/.." && pwd)
. "$PLUGIN/../app/tests/desktop.sh"; trap desktop_ends EXIT; desktop
W=$D/look; H=$D/home; mkdir -p "$W" "$H/.config/omarchy"; echo "$SPEAK" > "$H/.config/omarchy/language"
for i in /usr/share/omarchy/shell/*; do [[ ${i##*/} == shell.qml ]] || ln -s "$i" "$W/"; done
cat > "$W/shell.qml" <<Q
import QtQuick
import Quickshell
import qs.Commons
ShellRoot {
  id: root
  property var widget
  FloatingWindow {
    implicitWidth: 420; implicitHeight: 660; color: Color.background
    Rectangle { id: frame; width: 392; height: loader.height + 32; color: Color.background
      Item { id: host; visible: false; width: 30; height: 30 }
      Loader { id: loader; x: 16; y: 16; width: 360; height: item ? item.implicitHeight : 0 } }
  }
  Timer { interval: 700; running: true; onTriggered: {
    var c = Qt.createComponent("file://$PLUGIN/Panel.qml")
    if (c.status !== Component.Ready) { console.log("LOOK_ERROR " + c.errorString()); return Qt.quit() }
    root.widget = c.createObject(host, { moduleName: "look" }); root.widget.told = $TOLD; loader.sourceComponent = root.widget.panelContent; shot.start() } }
  Timer { id: shot; interval: 900; onTriggered: frame.grabToImage(function(r) { r.saveToFile("$W/shot.png"); console.log("LOOK_SAVED"); Qt.quit() }, Qt.size(frame.width * 2, frame.height * 2)) }
}
Q
apart look env XDG_CONFIG_HOME="$H/.config" XDG_STATE_HOME="$H/.local/state" OMARCHY_PATH=/usr/share/omarchy QT_QPA_PLATFORM=wayland QT_QPA_PLATFORMTHEME= timeout 15 quickshell -p "$W" --no-color > "$D/log" 2>&1
grep -E 'LOOK_|WARN|ERROR' "$D/log" | grep -E 'LOOK_ERROR|omaphone' | sort -u | head; [[ -s $W/shot.png ]] && cp "$W/shot.png" "$OUT" && echo "drawn: $OUT"
