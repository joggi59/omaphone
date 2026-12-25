# Contributing to Omaphone

Thank you for thinking of it. A clear report helps as much as a line of code.

## Tell what doesn't work

[Open an issue](https://github.com/joggi59/omaphone/issues) with:

- what you did, what you expected and what happened;
- what `omaphone` writes when it is run in a terminal;
- your iPhone's model and iOS version, your kind of computer, and `omaphone --version`.

Everybody can read it. Leave out names, messages, phone numbers, addresses, codes and serial numbers, and look twice at your screenshots. Never attach what is in `~/.local/share/omaphone`: it holds the pairing with your iPhone.

If you found a way to get into somebody's iPhone or computer, don't write how in an issue. Only say there that you found one, and that you would like to tell it in private.

## Where help is welcome

- **Languages.** Omaphone speaks English and French. Its texts are in `app/src/i18n`, `plugin/i18n` and `share/folio/i18n`. A new language for the window also needs a line in `app/src/theme.rs`.
- **Other iPhones.** Only one was ever used. Tell what looks wrong on yours: the corners, the island, the buttons on the side.
- **Notifications and calls.** They come over Bluetooth, and need no developer image.
- **This documentation**, wherever you got stuck.

For something bigger, open an issue first, so that nobody works for nothing.

## Change the code

You need neither an iPhone nor a developer image for most of it: the tests put a pretend iPhone in its place.

```bash
omarchy-pkg-add nodejs python-dbus python-gobject    # for the tests, on top of the README's list
bin/build
bin/test quick
```

`bin/test` alone runs the longer ones too, in an invisible desktop. They need `labwc`, `sway`, `podman` and `ffmpeg`. [How it is made](README.md#how-it-is-made) tells which file does what.

Then, as anywhere on GitHub: fork, make a branch, and open a pull request.

- One change at a time, with what it is for and how you tried it.
- A test when it can be tested, and `bin/test quick` without a failure.
- Something seen on a real iPhone? Say which one, and which iOS. Not tried on one? Say so too, that's fine.
- Written with an AI? Fine as well, as long as you read it, understand it and tried it.

## What can't be taken

- The developer image, any other file that comes from Xcode or iOS, or a way to get them.
- Anything that gets around a protection of the iPhone, or hides from its owner that its screen is being seen.
- Anything personal: names, messages, identifiers, pairing files.
- Something that keeps running when nobody uses it, without a very good reason.

What you send is published under the [MIT licence](LICENSE), as the rest is.
