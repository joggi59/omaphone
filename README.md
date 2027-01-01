<div align="center">

# Omaphone

**iPhone mirroring on Linux, at home on [Omarchy](https://omarchy.org).**

See, hear and control your iPhone from your desktop, and answer its messages there. Straight over your Wi-Fi,
with nothing to install on the iPhone, no account to create, and no server in between.

[**Try it**](#try-it-step-by-step) · [**Let your agent install it**](#or-let-your-coding-agent-do-it) · [What it does](#everything-it-does) · [Gestures and keys](#use) · [Questions](#questions) · [Contribute](#contribute)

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
<b>Send it a picture, or any file</b><br>
Drop files on the window: pictures go to the iPhone's photos, thanks to <a href="#a-picture-for-its-photos">a small shortcut</a> you make once, and the rest to its files. For a picture, a right click in Omarchy's files does it too.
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
- **Home, open apps, search, control center, back, size**: everything has a key or a gesture.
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
| Internet access, for the iPhone's first opening | And again after an update of iOS, or a restart |
| About 1.5 GB of free space | To build it. Most of it can be given back afterwards |

It is young: so far it was only used with one iPhone and one ARM computer. I would love to [hear how it goes](https://github.com/joggi59/omaphone/issues) for you, good or bad.

If you like where this is going, a star helps others find it.

### The developer image

iOS only lets a computer see its screen once a developer image is loaded on the iPhone. That image is part of Xcode, and it doesn't belong to this project: it isn't included here, and this page doesn't tell how to get it.

**Xcode's licence only allows it to be used on a Mac that runs macOS, for development and testing, and doesn't let it be shared.** Read that licence before anything else. Whether you may use such an image is for you to find out, and what you do with it is your own responsibility. Without one, Omaphone can't show your iPhone. Its notifications don't need it.

If you have one that you may use here, this is what Omaphone expects: its files directly in `~/.local/share/omaphone/ddi`, with `BuildManifest.plist` among them. Nothing else has to be set.

## Try it, step by step

Four steps, and you only do them once.

**1. Build it.** In a terminal:

```bash
omarchy-pkg-add git base-devel rust ffmpeg pipewire pango libxkbcommon wayland mesa avahi libsecret usbmuxd
git clone https://github.com/joggi59/omaphone
cd omaphone
bin/build      # a few minutes
bin/install    # in ~/.local, without your password
```

It worked if `omaphone --version` answers. Keep the `omaphone` folder: the extras and the updates start from it.

**2. Check the developer image.** Read [what it is and what its licence says](#the-developer-image). If you have one that you are allowed to use here, this has to find it:

```bash
ls ~/.local/share/omaphone/ddi/BuildManifest.plist
```

If not, stop here: the mirror won't open without it. [The notifications](#notifications) work all the same.

**3. Open it, and plug the iPhone in.** Both on the same Wi-Fi, run `omaphone`, or choose it in the app launcher. As it knows no iPhone yet, its window says what to do, one thing at a time, and goes on by itself:

- Plug the iPhone in with its cable, unlock it and tap "Trust".
- If Developer Mode is off, turn it on in Settings › Privacy & Security › Developer Mode, at the very bottom. If that line isn't there, leave the iPhone plugged in: Omaphone asks it to show it. The iPhone restarts, then asks you to confirm.

It worked if the window says "Done. You can unplug it." There is no code to type and nothing to open in the firewall, and the cable isn't needed any more: from then on everything goes over Wi-Fi.

This way of pairing is new. With a real iPhone, the pairing itself and the connection over Wi-Fi after it were tried, with Developer Mode on already; the rest was only tried with a simulated one. If it stops somewhere, [tell me](https://github.com/joggi59/omaphone/issues) what the window says, and [pair them with a code](#without-a-cable) meanwhile.

**4. See it here.** The iPhone's screen opens by itself after that. The first opening takes longer than the next ones: unlock the iPhone and leave its screen on until you see it here. It asks for the iPhone's passcode once, to open the iPhone by itself from then on.

That's all. The rest is up to you: [the shortcut](#the-shortcut-and-the-gestures), [the widget in the bar](#the-widget-in-the-bar), [the notifications](#notifications), [the clipboard](#the-clipboard-without-the-mirror), [the pictures](#a-picture-for-its-photos).

### If something doesn't work

Close Omaphone and run `omaphone` in a terminal: it writes there what went wrong.

| If… | then… |
| --- | --- |
| `omaphone` isn't found | open a new terminal, and look whether `~/.local/bin/omaphone` is there. If not, `bin/install` didn't finish |
| the window still asks for the cable | try another cable: some only charge. `systemctl status usbmuxd` tells whether the iPhone is seen |
| the iPhone never asks whether to trust the computer | unlock it, unplug it and plug it in again |
| your iPhone can't be found | check the Wi-Fi again. A guest network keeps devices apart, and so may a VPN |
| you have another iPhone, or paired it badly | choose "Pair another iPhone" in the window's settings (F1). The one there was is kept until the new one is paired |
| you have no cable | [pair them with a code](#without-a-cable) |
| the developer image is missing | [read what it is](#the-developer-image). Nothing else is asked of you before it is there |
| the mirror could not start | the terminal tells why. If it can't read a file, [the developer image](#the-developer-image) is incomplete |
| iOS was updated, or the iPhone restarted | the next opening takes longer, and needs Internet access. Unlock the iPhone and leave its screen on until you see it here |
| the picture isn't smooth | come closer to the Wi-Fi, or make the window smaller |

Still stuck? [Tell me](https://github.com/joggi59/omaphone/issues) what the terminal says, with your iOS version and your kind of computer. Leave out names, addresses and codes: everybody can read it.

### Without a cable

The iPhone can also be paired over Wi-Fi, with a code. Turn Developer Mode on first, then run this on the computer:

```bash
sudo ufw allow 49717/tcp
omaphone --pair --wireless
```

On the iPhone, open Settings › Developer, choose "Omarchy" among the Macs to pair with, and type the code that the terminal shows. Once the terminal says "Paired", close the door again:

```bash
sudo ufw delete allow 49717/tcp
```

### Or let your coding agent do it

Copy this into the agent you use on Omarchy:

```text
Install Omaphone on this Omarchy computer and set it up with me: https://github.com/joggi59/omaphone

Read its whole README first, then follow "Try it, step by step" in order, one step at a time. Use its commands as they are written, and check each step the way it says before you go on to the next.

Before you start
- Ask me which iOS version my iPhone has (it takes 27 or later), and check that about 1.5 GB is free here.
- Show me what the README says about the developer image, and ask me whether I have one that I am allowed to use here. If I don't, stop and tell me: only the notifications would work.
- The developer image is my own business: don't look for it, download it, copy it or extract it for me. You may only check that the file named in step 2 is there.

While you work
- Do yourself what is done on this computer. Before anything that needs my password, tell me what it changes and wait for my yes.
- What is done on the iPhone is mine to do: tell me exactly what to tap, then wait until I say it is done.
- In step 3, start "omaphone" and let its window guide me: it says what to do on the iPhone, and goes on by itself. Nothing has to be opened in the firewall.
- Never ask me for the iPhone's passcode. I type it myself, in Omaphone's own window.
- If something fails, run "omaphone" in a terminal, show me the exact message and what "If something doesn't work" says about it. Don't switch any protection off to get around it.

Once I see my iPhone in the window
- Ask me which extras I want: the shortcut and gestures, the widget in the bar, the notifications, the clipboard, the pictures. Follow the section of each one.
- Before you change a file in ~/.config, show me the change, and keep what is in there.
- At the end, list what you installed and changed, where the omaphone folder is, how to update it and how to remove it.
```

## Extras

None of them is needed for the mirror, and each can be left out. The commands start from the `omaphone` folder.

### The shortcut and the gestures

Super + Shift + P opens the iPhone, three fingers act on it, and its window gets no border and no blur.

```bash
cp share/hyprland/omaphone.lua ~/.config/hypr/
grep -q 'hypr.omaphone' ~/.config/hypr/hyprland.lua || echo 'require("hypr.omaphone")' >> ~/.config/hypr/hyprland.lua
```

Another shortcut? Change it in `~/.config/hypr/omaphone.lua`.

### The widget in the bar

```bash
mkdir -p ~/.config/omarchy/plugins
cp -rT plugin ~/.config/omarchy/plugins/omaphone.bar
omarchy bar put omaphone.bar --section right
```

### Over Bluetooth

The notifications and the clipboard need the iPhone paired over Bluetooth too, once for both. The mirror doesn't.

First, tell this computer that it isn't a Bluetooth speaker. Otherwise the iPhone sends its sound there. Your own speakers and headphones work as before.

```bash
mkdir -p ~/.config/wireplumber/wireplumber.conf.d
cp share/wireplumber/telephone-pas-enceinte.conf ~/.config/wireplumber/wireplumber.conf.d/
systemctl --user restart wireplumber
```

Then open Settings › Bluetooth on the iPhone and leave it there. On the computer, open Omarchy's Bluetooth panel (Super + Ctrl + B), choose the iPhone, and accept the code on both.

### Notifications

1. [Pair the iPhone over Bluetooth](#over-bluetooth).
2. Switch them on from the widget, or with:

   ```bash
   systemctl --user enable --now omaphone-notify
   ```

3. On the iPhone, allow this computer to get its notifications, when it asks or in Settings › Bluetooth › ⓘ beside the computer's name. To answer messages, allow the message notifications there as well.

The service opens the channel they come through by itself, again after each time it was cut, and says so in the bell while it waits for the iPhone. What came in between is shown once it is back: ten at most, of the last hour.

The same service sends each sound to one place only: what you start from the mirror plays on the computer while the iPhone keeps quiet, and everything else stays on the iPhone. The iPhone gets its own volume back afterwards. Without the service, both play.

`~/.config/omaphone/notifications.json` can leave apps out (`exclude`, a list of app identifiers). It can also keep quiet about an app that already tells you on the computer (`told_here`), so that a message or a call isn't shown twice:

```json
{ "told_here": {
  "com.google.Gmail": { "window": "mail.google.com" },
  "com.example.chat": { "file": "~/.local/state/chat/last-notice" }
} }
```

`window` is part of the class of an open window, `process` the name of a running program, and `file` a file that the program on the computer touches each time it tells you something. With a file, nothing is lost: if the computer said nothing, the iPhone's notification is shown after all, a call after 3 seconds and a message after 20.

### The clipboard without the mirror

First, turn on Handoff on the iPhone, in Settings › General › AirPlay & Continuity, and [pair it over Bluetooth](#over-bluetooth). Then:

```bash
sudo setcap cap_net_admin+ep ~/.local/lib/omaphone/omaphone-clip   # again after each new version of it
systemctl --user enable --now omaphone-clip
```

What is copied on one side can be pasted on the other a second or two later: texts, links and pictures (PNG, JPEG), up to 8 MB. Nothing stays connected: the iPhone says over Bluetooth, to whoever is near, that something was copied (never what), and only then is it called over Wi-Fi, for less than a second. What is copied here goes when the iPhone is open, or as soon as it is, within ten minutes. What a password manager marks as secret never goes. While the mirror is open, the mirror does it. The "clipboard" switch in the mirror's settings counts for both.

The right it is given lets it ask the Bluetooth chip to listen to this one iPhone and to nobody else. It gives that right up as soon as it has started, and the chip gets its own settings back at the end.

### Files dropped on it

Drag files from any window onto the iPhone and let go. A card says where they go, then how far they are, and a cross stops them. Pictures go to Photos, through [the shortcut below](#a-picture-for-its-photos). Everything else, videos included, goes to Files, under *On My iPhone*, in the folder of an app that shares one: Chrome's if it is there.

Files arrive even while the iPhone is locked. Pictures wait for it to be unlocked, for a minute. A name that is taken already gets a number. Pictures of more than 100 MB go to Files, and folders can't be sent.

This is new: with a real iPhone, only a small file was tried so far. If something doesn't arrive, [tell me](https://github.com/joggi59/omaphone/issues).

### A picture for its photos

One click, as with AirDrop: a right click on a picture in Omarchy's files, then *Send to iPhone*. Or `omaphone --photo <file>…` from a script. The mirror may be closed, and an iPhone that is locked is waited for, for a minute.

iOS lets no computer put a picture among its photos, but a shortcut may. Make it once, on the iPhone: in Shortcuts, **+**, the actions *Get Clipboard* and *Save to Photo Album*, and the name **Photo**. The first time, it asks whether it may do that: *Always Allow*. With a third action, *Open App* and Photos, the picture shows right away. What is sent takes the place of what the iPhone had copied.

## Update it

From the `omaphone` folder:

```bash
git pull
bin/build && bin/install
systemctl --user daemon-reload
systemctl --user try-restart omaphone-notify omaphone-clip
```

Close and open the mirror to get the new one. If `bin/install` says that the clipboard needs its right again, run the command it shows, then the last line once more. The shortcut's file and the widget are copies: copy them again as above, unless you changed them.

To get the space back between two updates, delete the `target` folder. The next build then takes as long as the first.

## Remove it

Forget the passcode in Omaphone's settings first, and close it. Then:

```bash
systemctl --user disable --now omaphone-notify omaphone-clip
omarchy plugin remove omaphone.bar --yes                            # if you put the widget
sed -i '/hypr\.omaphone/d' ~/.config/hypr/hyprland.lua             # if you put the shortcut
rm -f ~/.config/hypr/omaphone.lua
rm -f ~/.config/wireplumber/wireplumber.conf.d/telephone-pas-enceinte.conf
systemctl --user restart wireplumber                                # if you had put that file
rm -f ~/.local/bin/omaphone ~/.local/share/applications/omaphone.desktop
rm -f ~/.local/share/systemd/user/omaphone-{notify,clip}.service
rm -f ~/.local/share/icons/hicolor/*/apps/omaphone.* ~/.config/omarchy/icons/*/omaphone.svg.tpl
rm -rf ~/.local/lib/omaphone ~/.local/share/licenses/omaphone ~/.local/share/folio/plugins/omaphone
rm -rf ~/.config/omaphone ~/.local/share/omaphone                   # the pairing, and what is in ddi
```

On the iPhone, forget this computer in Settings › Bluetooth, and turn Developer Mode off if nothing else needs it. The packages of step 1 stay: other programs may use them.

## Questions

**Can I control my iPhone from Linux, or only watch it?** You control it: tap, scroll, swipe, zoom, type, copy and paste. AirPlay receivers for Linux, such as UxPlay, show the screen and leave it at that.

**Can I get my iPhone's notifications on Linux, and answer messages?** Yes, over Bluetooth, also when the mirror is closed. Calls show up too, and you can decline one or answer it, but the talking is done at the iPhone.

**Is it scrcpy for the iPhone?** It is the same idea. An iPhone asks for more preparation, though: Developer Mode, and [a developer image](#the-developer-image).

**Do I need a jailbreak, a cable or an app on the iPhone?** No jailbreak and no app. The cable is needed once, to pair them, and [there is a way without](#without-a-cable).

**Does it work on another Linux than Omarchy?** Nobody has tried. It was made for Omarchy, which is Arch Linux with Hyprland: the bar, the bell, the theme and the window's rules come from there. The mirror itself needs Wayland and PipeWire.

**And with an iPad?** Nobody has tried that either.

## Everything it does

- Native through and through: Rust, Wayland and the graphics chip, with no toolkit in between. It opens in a quarter of a second, and a still iPhone costs about one percent of one core.
- The window *is* the iPhone: exact proportions and corners, a metal body in the iPhone's own colour (or another, or none), side buttons that work, no title bar and no black bars. Its controls come out above it, never over its screen. It lies down with apps that do.
- Trackpad gestures, keyboard, and a clipboard shared both ways, also when the mirror is closed.
- The iPhone is unlocked by itself once its passcode is saved in your encrypted keyring, its screen stays at its lowest light meanwhile, and both its light and its lock are given back at the end.
- In an app that asks for Face ID, nobody is there to be seen. Where iOS then asks for the iPhone's passcode, a button over the picture (or Ctrl+Enter) types the saved one. It is only offered, and only typed, when iOS itself says that all that is in front belongs to its own passcode program, so an app can't get it by imitating that screen. It is typed once each time it is asked. Apps that accept nothing but Face ID, or a passcode of their own, stay as they are.
- Notifications come over Bluetooth, each with its app's logo, also when the mirror is closed. Messages can be answered from the desktop. The bell in the window also leads to the iPhone's own focus modes, such as Sleep or Work, and the button beside it to the iPhone's own list of notifications.
- A call stays in Omarchy's notifications for as long as it rings, with Answer and Decline. The talking is done at the iPhone. A missed call is kept in the bell. Neither opening nor closing the mirror hangs up.
- Files dropped on the window go to the iPhone: pictures among its photos, everything else in its Files app, even while it is locked.
- It follows Omarchy's theme and language (English and French so far).

The window takes the shape of other iPhones too, but none was ever tried, least of all one with a home button.

## Use

| | |
| --- | --- |
| Click, drag | A finger. On a touchpad a tap counts at once, and a drag needs the pad pressed |
| Two fingers | Scroll, further when they go faster, and swipe from the edges |
| Three fingers up / left / right | Home / back / forward |
| Pinch, or Ctrl + wheel | Zoom |
| Just above the iPhone, or right click | Close, lock, home, open apps, turn; the bell, the iPhone's list of notifications, its sound on or off, settings |
| Three fingers down, then up | The settings, and away again |
| Drag what comes out there, or the metal | Move the window. It never stays under Omarchy's bar |
| Ctrl or Super + C, X, V, A | Copy, cut, paste, select all, between the two as well |
| Ctrl + Backspace, Ctrl + ← / → | A whole word, as elsewhere on the desktop |
| Ctrl + 1, 2, 3, 4 | Home, open apps, search, Control Center |
| Ctrl + Space, Ctrl + H | Search, home |
| Files dropped on the iPhone | [Sent to it](#files-dropped-on-it) |
| A corner of the window, Ctrl + `+` / `-` | Size |
| Ctrl + Alt + ← / → | Turn the iPhone |
| F1 | Settings |
| Ctrl + Q | Quit |

The shortcut and the widget bring you to the iPhone wherever it is, and never close it.

How far the iPhone goes along with the fingers is up to you: Speed, in the settings.

`omaphone --toggle`, `--close` and `--open <app identifier>` do the same from a script.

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

## Contribute

A bug, a translation, an iPhone that doesn't look right, a page that lost you: [tell it](https://github.com/joggi59/omaphone/issues), or change it and open a pull request. The tests use a pretend iPhone, so you can work on most of Omaphone without a real one. [How to contribute](CONTRIBUTING.md) has the rest.

## How it is made

`app/` is Omaphone itself: one Rust program, with a little C where FFmpeg, PipeWire and Pango are spoken to. Three threads share the work:

- the iPhone's (`phone.rs`, `session.rs`, `link.rs`): finds it, opens the tunnel, takes its picture and sound, and hands it what is touched, typed (`typist.rs`) and copied (`clip.rs`), or sent to its photos (`photo.rs`) and its files (`files.rs`);
- the decoder's (`decoder.rs`, `hevc.rs`): the iPhone sends sixty pictures a second even when nothing moves, so those that only say "as before" are recognised, and soon don't even wake it (`coded.rs`);
- the window's (`window.rs`, `paint.rs`, `draw.rs`, `ui.rs`): only the parts that changed are drawn again, and each picture stays for as long as it did on the iPhone (`pace.rs`).

Nothing runs while nobody can see the window. `notify/` is the notification service, also in Rust, `clip/` the clipboard's, built on its own so that it stays small, and `plugin/` the widget in the bar. The part that talks to iOS is [idevice](https://github.com/jkcoxson/idevice) by Jackson Coxson (MIT, version 0.1.68), of which a copy with a few changes is in `idevice/`.

`bin/test` runs every test, none of which needs an iPhone: a pretend one plays its part. Those of the window run in an invisible Hyprland and need `labwc`, that of the clipboard runs in a container and needs `podman` and `sway`; `bin/test quick` leaves them out. `app/tests/cost.sh` tells what the mirror costs.

MIT licensed. The pictures aren't: the wallpaper, and the music app and artists in the first one, belong to their owners. The photographs on the made-up screens are in the public domain (CC0), from Wikimedia Commons.

An independent project: iPhone, iOS and Xcode are trademarks of their owner, who has no part in it. What you may do with them is set by their own licences: read them before you use this.
