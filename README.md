<div align="center">

# Omaphone

**iPhone mirroring on Linux, at home on [Omarchy](https://omarchy.org).**

See, hear and control your iPhone from your desktop, and answer its messages there. Straight over your Wi-Fi,
with nothing to install on the iPhone, no account to create, and no server in between.

[**Try it**](#try-it-step-by-step) · [**Let your agent install it**](#or-let-your-coding-agent-do-it) · [What it does](#everything-it-does) · [Gestures and keys](#use) · [Questions](#questions)

<img src="share/pictures/hero.webp" width="100%" alt="An iPhone playing music in its own window, in the middle of an Omarchy desktop">

### See it move

<img src="share/pictures/demo.webp" width="100%" alt="The iPhone opens in a window on an Omarchy desktop and a list is scrolled. A message arrives as a notification and is answered from the keyboard, a call rings, an address is copied on the iPhone and pasted in a text, a picture is sent with a right click, and a film turns the window on its side">

<sub>The window, the notifications, the answer, the pasted text and the sent picture are the real program at work. The screens of the iPhone, the people and the messages are made up, except in the first picture. The wallpaper, the theme and the look of the notifications are one person's desktop: yours stays as it is.</sub>

</div>

## Leave the phone where it is

It charges in the next room. You are at your desk. A message comes in, a code is asked for, an app only exists on the phone: one shortcut, and it is right there in front of you.

<table>
<tr>
<td width="50%" valign="top">
<img src="share/pictures/reply.webp" alt="A message shown as an Omarchy notification, and the small window it is answered in"><br>
<b>Answer without reaching for it</b><br>
Messages show up as Omarchy's own notifications, with their app's logo. Hit Reply, type, Enter. It works with the window closed too.
</td>
<td width="50%" valign="top">
<img src="share/pictures/call.webp" alt="An incoming call shown as an Omarchy notification, with Answer and Decline"><br>
<b>See who is calling</b><br>
Calls ring on your desktop, with Answer and Decline. You talk on the iPhone, and missed ones wait in the bell.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="share/pictures/clipboard.webp" alt="An address copied in the iPhone's notes and pasted in a text editor on the desktop"><br>
<b>Copy here, paste there</b><br>
One clipboard for both, text, links and pictures, even when the window is closed. What your password manager marks as secret never leaves by itself.
</td>
<td width="50%" valign="top">
<img src="share/pictures/photo.webp" alt="The right-click menu of a picture in Omarchy's files, with Send to iPhone"><br>
<b>Send it a picture</b><br>
A right click in Omarchy's files, and it is in the iPhone's photos, thanks to <a href="#a-picture-for-its-photos">a small shortcut</a> you make once.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="share/pictures/film.webp" alt="A film that fills the iPhone turned on its side, on the desktop"><br>
<b>Turn it for films and games</b><br>
The window turns when the iPhone's picture does. The sound of what you start from here plays on your computer.
</td>
<td width="50%" valign="top">
<img src="share/pictures/controls.webp" alt="The row of controls that comes out above the iPhone"><br>
<b>No title bar, no borders</b><br>
Just the iPhone. The controls slide out above it when you need them, and never cover the picture.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="share/pictures/panel.webp" alt="Omaphone's panel, under its icon in Omarchy's bar"><br>
<b>One click away, in your bar</b><br>
Battery, sound, light, size, notifications: a small panel under its own icon.
</td>
<td width="50%" valign="top">
<b>Fingers, not clicks</b><br>
Two fingers scroll, three go home, back and forward, a pinch zooms. It follows your hand at the pace you set.<br><br>
<b>Hardly there</b><br>
Rust, Wayland and the graphics chip, with no toolkit and no browser inside. A still iPhone costs about one percent of one core. Out of sight, it rests.
</td>
</tr>
</table>

### And there is more

- **Its sound comes along.** What you start from the window plays on your computer, while the iPhone keeps quiet.
- **It unlocks by itself**, once its passcode is in your encrypted keyring.
- **Its own screen stays dim** while you use it from here, and gets its light back afterwards.
- **Focus modes and the notification center** are one click away.
- **Search, home, back, size**: everything has a key or a gesture.
- In English and in French, after your desktop.

### It wears your theme

Change Omarchy's theme and Omaphone changes with it, at once. Even its metal can take the theme's colour.

<img src="share/pictures/themes.webp" width="100%" alt="Omaphone's settings in four of Omarchy's themes: Tokyo Night, Everforest, Catppuccin Latte and Ristretto">

## Is it for you?

| You need | |
| --- | --- |
| An iPhone with **iOS 27 or later** | Older versions don't share their screen this way |
| **Developer Mode** turned on, on the iPhone | A switch in its settings, and a restart. It has to stay on |
| A computer with **Omarchy** | Both on the same Wi-Fi |
| **A developer image for iOS** | Not included, and not free to use everywhere: [read this first](#the-developer-image) |

It is young: so far it was only used with one iPhone and one ARM computer. I would love to [hear how it goes](https://github.com/joggi59/omaphone/issues) for you, good or bad.

If you like where this is going, a star helps others find it.

### The developer image

iOS only lets a computer see its screen once a developer image is loaded on the iPhone. That image is part of Xcode, and it doesn't belong to this project: it isn't included here, and this page doesn't tell how to get it.

**Xcode's licence only allows it to be used on a Mac that runs macOS, for development and testing, and doesn't let it be shared.** Read that licence before anything else. Whether you may use such an image is for you to find out, and what you do with it is your own responsibility. Without one, Omaphone can't show your iPhone. Its notifications don't need it.

## Try it, step by step

Five steps, and you only do them once.

**1. Build it.** In a terminal:

```bash
omarchy-pkg-add git base-devel rust ffmpeg pipewire pango libxkbcommon wayland mesa avahi libsecret
git clone https://github.com/joggi59/omaphone
cd omaphone
bin/build      # a few minutes
bin/install
```

**2. Read about [the developer image](#the-developer-image).** If you have one that you are allowed to use here, Omaphone looks for it in `~/.local/share/omaphone/ddi`. If not, stop here: the mirror won't open without it.

**3. Get the iPhone ready.** Turn on Settings › Privacy & Security › Developer Mode. The iPhone restarts. If that line isn't there, it shows up once the iPhone was plugged into a Mac with Xcode open.

**4. Pair them.** On the computer:

```bash
sudo ufw allow 49717/tcp
omaphone --pair
```

On the iPhone, open Settings › Developer, choose "Omarchy", and type the code that the terminal shows. Once it says "Paired", close the door again:

```bash
sudo ufw delete allow 49717/tcp
```

**5. Open it.** Run `omaphone`, or choose it in the app launcher. It asks for the iPhone's passcode once, to open the iPhone by itself from then on.

That's all. What comes next is up to you: [the shortcut and the widget](#install), [notifications](#notifications), [the clipboard without the mirror](#the-clipboard-without-the-mirror).

| If… | then… |
| --- | --- |
| no iPhone is found | check that both are on the same Wi-Fi, and that it isn't a guest network: those keep devices apart |
| it says that no iPhone is paired | do step 4 again |
| it says that the mirror could not start | close it and run `omaphone` in a terminal, which tells why. Most often [the developer image](#the-developer-image) is missing |
| the iPhone was restarted | the next opening takes longer, and needs Internet access |
| the picture isn't smooth | come closer to the Wi-Fi, or make the window smaller |

To remove it, forget the passcode in its settings first, then:

```bash
systemctl --user disable --now omaphone-notify omaphone-clip
rm -r ~/.local/bin/omaphone ~/.local/lib/omaphone ~/.local/share/omaphone ~/.config/omaphone
rm ~/.local/share/applications/omaphone.desktop ~/.local/share/systemd/user/omaphone-*.service
```

### Or let your coding agent do it

Copy this into the agent you use on Omarchy:

```text
Install Omaphone on this Omarchy computer and set it up with me: https://github.com/joggi59/omaphone

Read its README first, then follow "Try it, step by step" in order, one step at a time.

- Before you start, ask me which iOS version my iPhone has (it takes 27 or later), show me what the README says about the developer image, and ask me whether I have one that I am allowed to use here. If one of them is missing, stop there and tell me.
- Do yourself what is done on this computer. Before anything that needs my password, tell me what it changes and wait for my yes.
- What is done on the iPhone is mine to do: tell me exactly what to tap, then wait until I say it is done.
- The developer image is my own business: don't look for it, download it, copy it or extract it for me.
- "omaphone --pair" waits for the iPhone and prints a code: pass it on to me at once. Open TCP port 49717 for that only, and close it again afterwards, also when pairing failed.
- Never ask me for the iPhone's passcode. I type it myself, in Omaphone's own window.
- Then ask me which extras I want: the shortcut, the widget in the bar, the notifications, the clipboard. Before you change a file in ~/.config, show me the change, and keep what is in there.
- If something fails, show me the exact message and what the README says about it. Don't switch any protection off to get around it.
- At the end, open Omaphone, ask me whether I see my iPhone, and list what you installed and how to remove it.
```

## Questions

**Can I control my iPhone from Linux, or only watch it?** You control it: tap, scroll, swipe, zoom, type, copy and paste. AirPlay receivers for Linux, such as UxPlay, show the screen and leave it at that.

**Can I get my iPhone's notifications on Linux, and answer messages?** Yes, over Bluetooth, also when the mirror is closed. Calls show up too, and you can decline one or answer it, but the talking is done at the iPhone.

**Is it scrcpy for the iPhone?** It is the same idea. An iPhone asks for more preparation, though: Developer Mode, and [a developer image](#the-developer-image).

**Do I need a jailbreak, a cable or an app on the iPhone?** None of them. The cable may only be needed once, for Developer Mode to show up in the settings.

**Does it work on another Linux than Omarchy?** Nobody has tried. It was made for Omarchy, which is Arch Linux with Hyprland: the bar, the bell, the theme and the window's rules come from there. The mirror itself needs Wayland and PipeWire.

**And with an iPad?** Nobody has tried that either.

## Install

The same in short, with what goes on the desktop beside it.

```bash
omarchy-pkg-add base-devel rust ffmpeg pipewire pango libxkbcommon wayland mesa avahi libsecret
bin/build && bin/test quick
bin/install          # in ~/.local

# The window's rules, its shortcut (Super+Shift+P) and three-finger gestures
cp share/hyprland/omaphone.lua ~/.config/hypr/   # then add require("hypr.omaphone") to hyprland.lua

# The widget in the bar
cp -r plugin ~/.config/omarchy/plugins/omaphone.bar
omarchy bar put omaphone.bar --section right
```

### Pair the iPhone

1. Turn on Developer Mode on the iPhone: Settings › Privacy & Security.
2. Read about [the developer image](#the-developer-image), which isn't included here.
3. Let TCP port 49717 in through the firewall for a moment, run `omaphone --pair`, and pair from Settings › Developer on the iPhone with the code shown. Then close the port.

The iPhone forgets the developer image each time it restarts. Omaphone puts it back, which needs Internet access.

### Notifications

Pair the iPhone over Bluetooth, allow it to share its notifications, then switch them on from the widget, or with `systemctl --user enable --now omaphone-notify`. The service opens the channel they come through by itself, again after each time it was cut, and says so in the bell while it waits for the iPhone. What came in between is shown once it is back: ten at most, of the last hour. To answer messages, also allow message notifications for this computer in Settings › Bluetooth › ⓘ on the iPhone. Copy `share/wireplumber/telephone-pas-enceinte.conf` into `~/.config/wireplumber/wireplumber.conf.d/` and run `systemctl --user restart wireplumber`: otherwise the iPhone takes this computer for a Bluetooth speaker and sends its sound there. Speakers and headphones of this computer work as before.

The same service sends each sound to one place only: what you start from the mirror plays on the computer while the iPhone keeps quiet, and everything else stays on the iPhone. The iPhone gets its own volume back afterwards. Without the service, both play.

`~/.config/omaphone/notifications.json` can leave apps out (`exclude`, a list of app identifiers).

## Everything it does

- Native through and through: Rust, Wayland and the graphics chip, with no toolkit in between. It opens in a quarter of a second, and a still iPhone costs about one percent of one core.
- The window *is* the iPhone: exact proportions and corners, a metal body in the iPhone's own colour (or another, or none), side buttons that work, no title bar and no black bars. Its controls come out above it, never over its screen. It lies down with apps that do.
- Trackpad gestures, keyboard, and a clipboard shared both ways, also when the mirror is closed.
- The iPhone is unlocked by itself once its passcode is saved in your encrypted keyring, its screen stays at its lowest light meanwhile, and both its light and its lock are given back at the end.
- In an app that asks for Face ID, nobody is there to be seen. Where iOS then asks for the iPhone's passcode, a button over the picture (or Ctrl+Enter) types the saved one. It is only offered, and only typed, when iOS itself says that all that is in front belongs to its own passcode program, so an app can't get it by imitating that screen. It is typed once each time it is asked. Apps that accept nothing but Face ID, or a passcode of their own, stay as they are.
- Notifications come over Bluetooth, each with its app's logo, also when the mirror is closed. Messages can be answered from the desktop. The bell in the window also leads to the iPhone's own focus modes, such as Sleep or Work, and the button beside it to the iPhone's own list of notifications.
- A call stays in Omarchy's notifications for as long as it rings, with Answer and Decline. The talking is done at the iPhone. A missed call is kept in the bell. Neither opening nor closing the mirror hangs up.
- It follows Omarchy's theme and language (English and French so far).

The window takes the shape of other iPhones too, but none was ever tried, least of all one with a home button.

## Use

| | |
| --- | --- |
| Click, drag | A finger. On a touchpad a tap counts at once, and a drag needs the pad pressed |
| Two fingers | Scroll, further when they go faster, and swipe from the edges |
| Three fingers up / left / right | Home / back / forward |
| Pinch, or Ctrl + wheel | Zoom |
| Just above the iPhone, or right click | Close, lock, home, turn; the bell, the iPhone's list of notifications, its sound on or off, settings |
| Three fingers down, then up | The settings, and away again |
| Drag what comes out there, or the metal | Move the window. It never stays under Omarchy's bar |
| Ctrl or Super + C, X, V, A | Copy, cut, paste, select all, between the two as well |
| Ctrl + Backspace, Ctrl + ← / → | A whole word, as elsewhere on the desktop |
| Ctrl + Space, Ctrl + H | Search, home |
| A corner of the window, Ctrl + `+` / `-` | Size |
| Ctrl + Alt + ← / → | Turn the iPhone |
| F1 | Settings |
| Ctrl + Q | Quit |

The shortcut and the widget bring you to the iPhone wherever it is, and never close it.

How far the iPhone goes along with the fingers is up to you: Speed, in the settings.

`omaphone --toggle`, `--close` and `--open <app identifier>` do the same from a script.

### A picture for its photos

One click, as with AirDrop: a right click on a picture in Omarchy's files, then *Send to iPhone*. Or `omaphone --photo <file>…` from a script. The mirror may be closed, and an iPhone that is locked is waited for, for a minute.

iOS lets no computer put a picture among its photos, but a shortcut may. Make it once, on the iPhone: in Shortcuts, **+**, the actions *Get Clipboard* and *Save to Photo Album*, and the name **Photo**. The first time, it asks whether it may do that: *Always Allow*. With a third action, *Open App* and Photos, the picture shows right away. What is sent takes the place of what the iPhone had copied.

### The clipboard without the mirror

```bash
sudo setcap cap_net_admin+ep ~/.local/lib/omaphone/omaphone-clip   # again after each new version of it
systemctl --user enable --now omaphone-clip
```

What is copied on one side can be pasted on the other a second or two later: texts, links and pictures (PNG, JPEG), up to 8 MB. Handoff has to be on, on the iPhone, and the iPhone paired over Bluetooth with this computer. Nothing stays connected: the iPhone says over Bluetooth, to whoever is near, that something was copied (never what), and only then is it called over Wi-Fi, for less than a second. What is copied here goes when the iPhone is open, or as soon as it is, within ten minutes. What a password manager marks as secret never goes. While the mirror is open, the mirror does it. The "clipboard" switch in the mirror's settings counts for both.

The right it is given lets it ask the Bluetooth chip to listen to this one iPhone and to nobody else. It gives that right up as soon as it has started, and the chip gets its own settings back at the end.

## Limits

- Both have to be on the same network. When the connection is lost, it is looked for again for three minutes.
- The iPhone sends 60 pictures a second at the most. Protected films may stay black.
- It is asked for its picture as a remote desktop asks for one: with all of its colours, and as much as it needs when things move. After a minute or so of moving pictures, the Wi-Fi may get too slow for that. Omaphone sees it within a second, and asks for the usual 6 Mbit/s at the next short pause: still smooth, but less sharp in motion. The finest picture comes back by itself, once nothing moves and the network is fast again. An iPhone that refuses the first way gets the second at once, and is asked again a week later. It is asked for in the size of the window: as sharp as all of its pixels made smaller here, for half the work. A second after the window's size changed, it is asked for again, and stands still for a moment.
- iOS shows a "Device Hub" notice when its screen is seen from elsewhere. It is what tells you when somebody is looking, so Omaphone leaves it alone.
- When the picture stands still, clicks don't go through until it is back, and what is typed waits for it. After eight seconds that is forgotten, and Omaphone says so: nothing more is written until you stop for a second, and the first Enter only asks you to read it again. No message leaves with a part missing.
- While the mirror is open, a text copied on one side is on the other as well. What a password manager marks as secret only goes over when it is pasted.
- Some of iOS's own questions, such as a sign-in to its account, aren't in the picture. They have to be answered on the iPhone. Omaphone says so when several clicks change nothing.
- A call that goes on behind another app of the iPhone can't be seen from here, and locking the iPhone would hang up. Settings › Accessibility › Touch › Prevent Lock to End Call, on the iPhone, rules that out.
- The iPhone tells no computer about its focus modes. Omaphone opens its control centre and looks there for the Focus button by its name, without pressing anything on the way. Without that button, the control centre is all you get.
- Whoever uses your open session can open your iPhone, and the apps that take its passcode in Face ID's place, once that passcode is saved. It can be forgotten from the settings.

## How it is made

`app/` is Omaphone itself: one Rust program, with a little C where FFmpeg, PipeWire and Pango are spoken to. Three threads share the work:

- the iPhone's (`phone.rs`, `session.rs`, `link.rs`): finds it, opens the tunnel, takes its picture and sound, and hands it what is touched, typed (`typist.rs`) and copied (`clip.rs`), or sent to its photos (`photo.rs`);
- the decoder's (`decoder.rs`, `hevc.rs`): the iPhone sends sixty pictures a second even when nothing moves, so those that only say "as before" are recognised, and soon don't even wake it (`coded.rs`);
- the window's (`window.rs`, `paint.rs`, `draw.rs`, `ui.rs`): only the parts that changed are drawn again, and each picture stays for as long as it did on the iPhone (`pace.rs`).

Nothing runs while nobody can see the window. `notify/` is the notification service, also in Rust, `clip/` the clipboard's, built on its own so that it stays small, and `plugin/` the widget in the bar. The part that talks to iOS is [idevice](https://github.com/jkcoxson/idevice) by Jackson Coxson (MIT, version 0.1.68), of which a copy with a few changes is in `idevice/`.

`bin/test` runs every test, none of which needs an iPhone: a pretend one plays its part. Those of the window run in an invisible Hyprland and need `labwc`, that of the clipboard runs in a container and needs `podman` and `sway`; `bin/test quick` leaves them out. `app/tests/cost.sh` tells what the mirror costs.

MIT licensed. The pictures aren't: the wallpaper, and the music app and artists in the first one, belong to their owners. The photographs on the made-up screens are in the public domain (CC0), from Wikimedia Commons.

An independent project: iPhone, iOS and Xcode are trademarks of their owner, who has no part in it. What you may do with them is set by their own licences: read them before you use this.
