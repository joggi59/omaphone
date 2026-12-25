-- Omaphone: the window has the iPhone's own outline, so Omarchy adds no title
-- bar, border or blur, and keeps its proportions as it is resized.
-- Copy it to ~/.config/hypr/ and add require("hypr.omaphone") to hyprland.lua.
local rule = {
  float = true,
  keep_aspect_ratio = true,
  -- Under its icon in the bar, at the top right. The window goes on a little above
  -- the iPhone: that is where its controls come out, and what it is moved by.
  move = { "(monitor_w-window_w-24)", "36" },
  border_size = 0,
  rounding = 0,
  no_blur = true,
  no_shadow = true,
}
if hl.plugin and hl.plugin.hyprbars then
  rule["hyprbars:no_bar"] = true
end
o.window("^omaphone$", rule)
-- The small window that answers a message.
o.window("^omaphone-reply$", { float = true, center = true })

o.bind("SUPER + SHIFT + P", "iPhone", os.getenv("HOME") .. "/.local/bin/omaphone")

-- Three fingers on the iPhone: up for its home, left for back, right for
-- forward, down for its settings. Beside it, and everywhere else, they stay Omarchy's (default/hypr/gestures.lua).
-- Hyprland passes each swipe on to the window under the pointer, whatever it
-- does of it itself: on the iPhone, it only has to do nothing. Those that were
-- turned off in hyprland.lua have nothing to be changed.
local GESTURES = omarchy_default_gestures == false and {} or {
  { fingers = 3, direction = "up", action = "special", workspace_name = "qconsole" },
  { fingers = 3, direction = "down", action = function() hl.dispatch(hl.dsp.global("omarchy:menu.root")) end },
  { fingers = 3, direction = "left", action = function() hl.dispatch(hl.dsp.focus({ workspace = "r-1" })) end },
  { fingers = 3, direction = "right", action = function() hl.dispatch(hl.dsp.focus({ workspace = "r+1" })) end },
}
-- After a tap, the touchpad's driver keeps the click for a fifth of a second, in
-- case a drag follows. The iPhone gets its taps at once: while Omaphone is in
-- front, a drag needs the pad pressed. Then it is as the config has it again.
local tap_and_drag = nil
local in_front = false
local function on_the_iphone()
  local window, pointer = hl.get_active_window(), hl.get_cursor_pos()
  if not (window and pointer and window.class == "omaphone") then return false end
  local x, y = pointer.x - window.at.x, pointer.y - window.at.y
  return x >= 0 and y >= 0 and x < window.size.x and y < window.size.y
end
local function follow(window)
  local iphone = window ~= nil and window.class == "omaphone"
  if iphone == in_front then return end
  in_front = iphone
  if iphone then
    tap_and_drag = hl.get_config("input.touchpad.tap_and_drag")
    if tap_and_drag then
      hl.config({ input = { touchpad = { tap_and_drag = false } } })
    end
  else
    if tap_and_drag then
      hl.config({ input = { touchpad = { tap_and_drag = true } } })
    end
    tap_and_drag = nil
  end
  for _, gesture in ipairs(GESTURES) do
    -- The console follows the fingers, but can't be told where not to: beside the
    -- iPhone, it comes when they leave the pad, as the others do.
    local theirs = gesture.action
    if theirs == "special" then theirs = function() hl.dispatch(hl.dsp.workspace.toggle_special(gesture.workspace_name)) end end
    local ours = { fingers = gesture.fingers, direction = gesture.direction, action = function() if not on_the_iphone() then theirs() end end }
    hl.gesture({ fingers = gesture.fingers, direction = gesture.direction, action = "unset" })
    hl.gesture(iphone and ours or gesture)
  end
end
hl.on("window.active", follow)
hl.on("config.reloaded", function()
  in_front = false
  tap_and_drag = nil
  follow(hl.get_active_window())
end)
