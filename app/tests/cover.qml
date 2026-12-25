// What comes over the whole screen, as a screen saver does, or only over its first COVER points; or locks it, with LOCK.
import QtQuick
import Quickshell
import Quickshell.Wayland
ShellRoot {
  LazyLoader {
    active: !Quickshell.env("LOCK")
    PanelWindow {
      WlrLayershell.layer: WlrLayer.Overlay
      exclusionMode: ExclusionMode.Ignore
      anchors { top: true; left: true; right: true; bottom: !Quickshell.env("COVER") }
      implicitHeight: Quickshell.env("COVER") || 0
      color: "black"
      surfaceFormat.opaque: true
    }
  }
  WlSessionLock { id: lock; locked: Quickshell.env("LOCK") ? true : false; WlSessionLockSurface { color: "black" } }
  // Whoever leaves without a word leaves it locked.
  Timer { running: lock.locked; interval: Quickshell.env("LOCK") || 0; onTriggered: { lock.locked = false; Qt.callLater(Qt.quit) } }
}
