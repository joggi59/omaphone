import QtQuick
import Quickshell
import Quickshell.Bluetooth
import Quickshell.Io
import Quickshell.Wayland
import qs.Ui
import qs.Commons
import qs.Commons as Commons
import "Model.js" as Model

// Omaphone in the bar. A left click opens the mirror or goes to it, a right click
// opens this panel.
//
// The icon costs nothing: Bluetooth and the open windows are already followed
// by the shell. The rest comes from a small helper that lives only as long as
// the panel is open.
Panel {
  id: root
  moduleName: "omaphone.bar"
  ipcTarget: "omaphone.bar"

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  // ------------------------------------------------------------- state

  readonly property var phone: Model.phone(Bluetooth.devices ? Bluetooth.devices.values : [])
  readonly property bool near: !!(phone && phone.connected)
  readonly property int battery: near && phone.batteryAvailable ? Math.round(phone.battery * 100) : -1
  readonly property bool mirrorOpen: {
    var windows = ToplevelManager.toplevels.values
    for (var i = 0; i < windows.length; i++) if (windows[i] && windows[i].appId === "omaphone") return true
    return false
  }

  property var told: null // what the helper said last
  property int lit: -1 // the light that was last asked for, while a hand moves it
  readonly property var mirror: told ? told.mirror : null
  readonly property bool controls: !!mirror
  readonly property bool notifications: !!(told && told.notifications)

  readonly property color foreground: bar ? bar.foreground : Commons.Color.foreground
  readonly property color dim: Qt.darker(foreground, 1.4)
  readonly property string fontFamily: bar ? bar.fontFamily : Style.font.family

  readonly property alias panelContent: panel.content // for tests/look.sh

  readonly property string program: Quickshell.env("HOME") + "/.local/lib/omaphone/omaphone-notify"

  // Already there, it comes to the front, or takes one to its workspace. Its
  // own cross closes it.
  function showMirror() { Quickshell.execDetached(["setsid", "uwsm-app", "--", "omaphone"]) }
  function toggleMirror() { Quickshell.execDetached(["setsid", "uwsm-app", "--", "omaphone", "--toggle"]) }
  // What only the iPhone has, in the mirror: the list of its modes, and the one
  // of its notifications.
  function show(what) { root.close(); Quickshell.execDetached(["setsid", "uwsm-app", "--", "omaphone", "--open", what]) }
  function mute() { order("mute " + (Model.loud(mirror) > 0 ? "on" : "off")) }
  function order(text) { if (helper.running) helper.write(text + "\n") }

  Process {
    id: helper
    command: ["sh", "-c", "exec \"$( [ -x \"$1\" ] && echo \"$1\" || echo /usr/lib/omaphone/omaphone-notify )\" watch", "sh", root.program]
    running: root.opened
    stdinEnabled: true
    stdout: SplitParser { onRead: function(line) { var t = Model.read(line); if (t) root.told = t } }
  }

  // ------------------------------------------------------------- keyboard

  property string cursorKey: ""
  property bool cursorActive: false
  readonly property var targets: ["mirror"].concat(controls ? ["volume", "light", "size", "clipboard"] : [], ["notifications", "modes", "list"])
  onTargetsChanged: if (targets.indexOf(cursorKey) < 0) cursorKey = targets[0]
  onOpenedChanged: if (opened) { cursorActive = false; cursorKey = "mirror" }

  function hasCursorOn(key) { return cursorActive && cursorKey === key }
  function setCursor(key) { cursorActive = true; cursorKey = key }
  function moveCursor(dy) { cursorKey = targets[Math.max(0, Math.min(targets.length - 1, targets.indexOf(cursorKey) + dy))] }
  function activateCursor() {
    if (cursorKey === "mirror") toggleMirror()
    else if (cursorKey === "notifications") order("notifications " + (notifications ? "off" : "on"))
    else if (cursorKey === "modes") show("focus")
    else if (cursorKey === "list") show("notifications")
    else if (cursorKey === "volume") mute()
    else if (cursorKey === "clipboard") order("clipboard " + (mirror.clipboard ? "off" : "on"))
  }
  function adjustCursor(dx) {
    if (!mirror) return
    if (cursorKey === "volume") order("volume " + Model.bounded(Model.loud(mirror) + dx * 0.05, 0, 1, 1).toFixed(2))
    else if (cursorKey === "light") order("light " + Model.bounded(mirror.light + dx, 0, 16, 0))
    else if (cursorKey === "size") order("size " + (dx > 0 ? "large" : "small"))
  }

  // ------------------------------------------------------------- bar icon

  readonly property string meta: {
    var where = !phone ? strings.t("meta.unpaired") : near ? strings.t("meta.near") : strings.t("meta.away")
    return battery < 0 ? where : strings.t("meta.battery").arg(where).arg(Commons.I18n.formatNumber(battery))
  }

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  BarIconButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: "󰄜"
    foreground: root.mirrorOpen ? Commons.Color.accent : root.barForeground
    dimmed: !root.near && !root.mirrorOpen
    tooltipText: strings.t("tooltip").arg(root.meta)
    onPressed: function(b) { b === Qt.RightButton ? root.toggle() : root.showMirror() }
  }

  // ------------------------------------------------------------- panel

  component Words: Text {
    textFormat: Text.PlainText
    color: root.foreground
    font.family: root.fontFamily
    font.pixelSize: Style.font.body
  }

  // A name, what it does, and a switch, or a sign that something else opens.
  component SwitchRow: CursorSurface {
    id: row
    required property string key
    required property string label
    property string help: ""
    property bool checked: false
    property bool opens: false
    signal toggled()
    width: parent.width
    hasCursor: root.hasCursorOn(key)
    foreground: root.foreground
    implicitHeight: words.implicitHeight + Style.spacing.xl

    HoverHandler { onHoveredChanged: if (hovered) root.setCursor(row.key) }
    MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: row.toggled() }
    Column {
      id: words
      anchors { left: parent.left; right: toggle.left; verticalCenter: parent.verticalCenter; leftMargin: Style.space(6); rightMargin: Style.space(12) }
      spacing: Style.space(2)
      Words { width: parent.width; text: row.label; wrapMode: Text.WordWrap }
      Words { width: parent.width; text: row.help; visible: text !== ""; color: root.dim; font.pixelSize: Style.font.caption; wrapMode: Text.WordWrap }
    }
    ToggleSwitch {
      id: toggle
      anchors { right: parent.right; rightMargin: Style.space(6); verticalCenter: parent.verticalCenter }
      interactive: false
      visible: !row.opens
      checked: row.checked
      foreground: root.foreground
    }
    Words {
      anchors { right: parent.right; rightMargin: Style.space(6); verticalCenter: parent.verticalCenter }
      visible: row.opens
      text: Commons.I18n.rightToLeft ? "󰅁" : "󰅂"
      color: root.dim
    }
  }

  // A glyph, a slider and its value.
  component SliderRow: CursorSurface {
    id: line
    required property string key
    required property string glyph
    required property string label
    property string press: "" // what a click on the glyph does, if anything
    property alias slider: slider
    signal pressed()
    width: parent.width
    hasCursor: root.hasCursorOn(key)
    foreground: root.foreground
    implicitHeight: slider.implicitHeight + Style.spacing.xl

    HoverHandler { onHoveredChanged: if (hovered) root.setCursor(line.key) }
    Words {
      id: glyph
      anchors { left: parent.left; leftMargin: Style.space(6); verticalCenter: parent.verticalCenter }
      width: Style.space(24)
      text: line.glyph
      font.pixelSize: Style.font.title
      opacity: sign.containsMouse ? 0.7 : 1

      MouseArea {
        id: sign
        anchors.fill: parent
        enabled: line.press !== ""
        hoverEnabled: enabled
        cursorShape: Qt.PointingHandCursor
        onClicked: line.pressed()
        PanelToolTip { visible: sign.containsMouse; text: line.press; fontFamily: root.fontFamily }
      }
    }
    PanelSlider {
      id: slider
      bar: root.bar
      anchors { left: glyph.right; right: amount.left; verticalCenter: parent.verticalCenter; leftMargin: Style.space(6); rightMargin: Style.space(8) }

      // Pressed with a second finger resting on it, a touchpad says that it is
      // the other button, which the slider leaves out.
      MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.RightButton
        cursorShape: Qt.PointingHandCursor
        function follow(x) {
          var edge = slider.knobSize / 2
          var part = Model.bounded((x - edge) / Math.max(1, width - 2 * edge), 0, 1, 0)
          if (slider.LayoutMirroring.enabled) part = 1 - part
          var v = slider.minimum + part * slider.range
          slider.liveValue = slider.integer ? Math.round(v) : v
          slider.moved(slider.liveValue)
        }
        onPressed: function(mouse) { slider.dragging = true; follow(mouse.x) }
        onPositionChanged: function(mouse) { if (slider.dragging) follow(mouse.x) }
        onReleased: slider.dragging = false
        onCanceled: slider.dragging = false
      }
    }
    Words {
      id: amount
      anchors { right: parent.right; rightMargin: Style.space(6); verticalCenter: parent.verticalCenter }
      width: Style.space(44)
      horizontalAlignment: Text.AlignRight
      color: root.dim
      text: strings.t("percent").arg(Commons.I18n.formatNumber(Math.round(slider.liveValue / slider.maximum * 100)))
    }
  }

  KeyboardPanel {
    id: panel
    anchorItem: button
    owner: root
    bar: root.bar
    open: root.opened
    focusTarget: panel.loadedContent
    contentWidth: panel.fittedContentWidth(Style.space(360))
    contentHeight: panel.fittedContentHeight(panel.loadedContentHeight, Style.space(640))

    content: PanelKeyCatcher {
      implicitHeight: column.implicitHeight
      anchors.fill: parent
      onMoveRequested: function(dx, dy) {
        if (!root.cursorActive) { root.cursorActive = true; return }
        if (dy !== 0) root.moveCursor(dy)
        else root.adjustCursor(dx)
      }
      onActivateRequested: if (root.cursorActive) root.activateCursor()
      onCloseRequested: root.close()
      onTabRequested: function(direction) { root.switchPanel(direction) }

      Column {
        id: column
        width: parent.width
        spacing: Style.space(12)

        Item {
          width: parent.width
          implicitHeight: Math.max(hero.implicitHeight, names.implicitHeight)

          Words {
            id: hero
            anchors { left: parent.left; verticalCenter: parent.verticalCenter }
            text: "󰄜"
            font.pixelSize: Style.font.display
            opacity: root.near || root.mirrorOpen ? 1 : 0.5
          }
          Column {
            id: names
            anchors { left: hero.right; right: mirrorSwitch.left; verticalCenter: parent.verticalCenter; leftMargin: Style.heroTitleInset(hero.width); rightMargin: Style.space(12) }
            spacing: Style.space(2)
            Words { width: parent.width; text: root.phone && root.phone.name ? root.phone.name : "iPhone"; font.pixelSize: Style.font.title; font.bold: true; elide: Text.ElideRight }
            Words { width: parent.width; text: root.meta.toUpperCase(); color: root.dim; font.pixelSize: Style.font.caption; font.bold: true; font.letterSpacing: 1.2; elide: Text.ElideRight }
          }
          ToggleSwitch {
            id: mirrorSwitch
            anchors { right: parent.right; verticalCenter: parent.verticalCenter }
            checked: root.mirrorOpen
            hasCursor: root.hasCursorOn("mirror")
            foreground: root.foreground
            onHovered: function(on) { if (on) root.setCursor("mirror") }
            onToggled: root.toggleMirror()
            PanelToolTip { visible: mirrorSwitch.containsMouse; text: root.mirrorOpen ? strings.t("mirror.close") : strings.t("mirror.open"); fontFamily: root.fontFamily }
          }
        }

        Column {
          width: parent.width
          spacing: Style.space(4)
          visible: root.controls

          PanelSeparator { foreground: root.foreground }
          PanelSectionHeader { text: strings.t("section.mirror"); foreground: root.foreground; fontFamily: root.fontFamily }

          SliderRow {
            key: "volume"
            glyph: slider.liveValue > 0 ? "󰕾" : "\u{F0581}"
            label: strings.t("volume")
            press: Model.loud(root.mirror) > 0 ? strings.t("sound.off") : strings.t("sound.on")
            onPressed: root.mute()
            slider.value: Model.loud(root.mirror)
            slider.onMoved: function(v) { root.order("volume " + v.toFixed(2)) }
          }
          SliderRow {
            key: "light"
            glyph: "󰃠"
            label: strings.t("light")
            slider.maximum: 16
            slider.integer: true
            slider.value: root.mirror ? root.mirror.light : 0
            // It goes along with the hand, each step told once.
            slider.onMoved: function(v) { if (v !== root.lit) { root.lit = v; root.order("light " + v) } }
            slider.onDraggingChanged: root.lit = -1
          }
          Row {
            spacing: Style.space(6)
            Repeater {
              model: ["small", "medium", "large"]
              Button {
                required property string modelData
                text: strings.t("size." + modelData)
                bordered: true
                foreground: root.foreground
                fontFamily: root.fontFamily
                onHovered: function(on) { if (on) root.setCursor("size") }
                onClicked: root.order("size " + modelData)
              }
            }
          }
          SwitchRow {
            key: "clipboard"
            label: strings.t("clipboard")
            help: strings.t("clipboard.help")
            checked: !!(root.mirror && root.mirror.clipboard)
            onToggled: root.order("clipboard " + (checked ? "off" : "on"))
          }
        }

        Column {
          width: parent.width
          spacing: Style.space(4)

          PanelSeparator { foreground: root.foreground }
          PanelSectionHeader { text: strings.t("section.notifications"); foreground: root.foreground; fontFamily: root.fontFamily }

          SwitchRow {
            key: "notifications"
            label: strings.t("notifications")
            help: !root.notifications ? "" : root.told.link === "waiting" ? strings.t("link.waiting") : root.told.link === "refused" ? strings.t("link.refused") : ""
            checked: root.notifications
            onToggled: root.order("notifications " + (root.notifications ? "off" : "on"))
          }
          SwitchRow {
            key: "modes"
            label: strings.t("modes")
            opens: true
            onToggled: root.show("focus")
          }
          SwitchRow {
            key: "list"
            label: strings.t("list")
            opens: true
            onToggled: root.show("notifications")
          }
          Words {
            visible: root.notifications && !!root.told && root.told.messages === "refused"
            width: parent.width
            leftPadding: Style.space(6)
            rightPadding: Style.space(6)
            text: strings.t("messages.refused")
            color: root.dim
            font.pixelSize: Style.font.caption
            wrapMode: Text.WordWrap
          }
        }
      }
    }
  }
}
