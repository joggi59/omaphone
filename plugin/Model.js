.pragma library

// The first paired iPhone Bluetooth knows, one in reach before the others.
function phone(devices) {
  var found = null
  for (var i = 0; i < (devices ? devices.length : 0); i++) {
    var d = devices[i]
    if (!d || !d.paired || String(d.icon) !== "phone") continue
    if (d.connected) return d
    if (!found) found = d
  }
  return found
}

// One line of the helper. Anything else than what is expected is left out.
function read(line) {
  var o
  try { o = JSON.parse(line) } catch (e) { return null }
  if (!o || typeof o !== "object") return null
  var m = o.mirror && typeof o.mirror === "object" ? o.mirror : null
  return {
    mirror: m ? { open: m.open === true, locked: m.locked === true, error: typeof m.error === "string" ? m.error.slice(0, 200) : "",
                  volume: bounded(m.volume, 0, 1, 1), muted: m.muted === true, light: Math.round(bounded(m.light, 0, 16, 0)),
                  clipboard: m.clipboard === true } : null,
    notifications: o.notifications === true,
    messages: o.messages === "ready" || o.messages === "refused" ? o.messages : "unknown",
    link: o.link === "waiting" || o.link === "refused" ? o.link : ""
  }
}

// How loud it is now.
function loud(mirror) { return !mirror ? 1 : mirror.muted ? 0 : mirror.volume }

function bounded(v, low, high, otherwise) { return typeof v === "number" && isFinite(v) ? Math.max(low, Math.min(high, v)) : otherwise }

if (typeof module !== "undefined") module.exports = { phone: phone, read: read, loud: loud, bounded: bounded }
