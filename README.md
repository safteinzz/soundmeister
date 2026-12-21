# soundmeister

<!-- desc:start -->
master of your sound - a volume slider for everything that played, plays or will
<!-- desc:end -->

## Install

```bash
cargo install soundmeister
soundmeister self check   # is a newer release out?
soundmeister self update  # install the latest
```

No cargo yet? Rust installs the same way on every distro: [rustup.rs](https://rustup.rs).

## Turn an app down before it plays

A mixer lists an app only while it plays, so the one about to ring cannot be turned down there: this one lists the silent ones too.

![The list after a silent app was set to 30: outputs, inputs and apps, two of them silent](https://raw.githubusercontent.com/safteinzz/soundmeister/main/readme-assets/list.png)

Legend: ● the default

```bash
soundmeister list            # every output, input and app, silent apps included
soundmeister set call 30     # an app by any part of its name, playing or silent
soundmeister set out +5      # the default output, five points up
soundmeister mute call       # and `unmute` to undo it
```

A silent app's volume is the one WirePlumber keeps for it, so the app starts at the level you set, and nothing has to play to set it.

## Switch the output and the input together

![A preset saved, one applied whose headset is not connected, and the list of them](https://raw.githubusercontent.com/safteinzz/soundmeister/main/readme-assets/presets.png)

Legend: ● the preset in effect

```bash
soundmeister preset save movies -o tv    # keep an output and an input under a name
soundmeister preset apply calls          # make both the defaults
soundmeister preset                      # list them
```

A device that is not connected can be in a preset, or be made the default by itself: it is `waiting`, and takes over when it connects.

## Keep left and right where you set them

![A volume set for each channel, both moved together, levelled by another program and put back](https://raw.githubusercontent.com/safteinzz/soundmeister/main/readme-assets/balance.png)

```bash
soundmeister set out 54,60   # a volume for each channel
soundmeister set out 70      # one volume moves both, and the gap between them holds
soundmeister rebalance       # put back a balance another program levelled
```

The sound server only has the level of each channel, so a program that puts them all at one level, or a volume that passes through zero, wipes the balance. soundmeister keeps it for each device and puts it back.

## Commands

```bash
soundmeister default headset    # make a device the default output or input
soundmeister preset rm movies   # forget a preset
soundmeister move radio tv      # move an app that has a stream open to another output
soundmeister unmute call        # undo a mute
soundmeister wait -t 60         # return when anything changes, or after a minute
```

Every command that changes something takes `--dry-run`, and `soundmeister <command> --help` has the details.

Nothing prompts but `self update`, which `-y` answers. `list --json` and `preset --json` print for a script, with fixed field and state names, and a failure exits non-zero with `error:` on stderr.

## Where it keeps things

```
~/.config/soundmeister/presets.toml        the presets
~/.local/state/soundmeister/balance.toml   the balance kept for each device
~/.local/state/soundmeister/devices.toml   the name each device had when last seen
~/.local/state/soundmeister/*.lock         held while a balance or a silent app is changed
```

`presets.toml` is the one worth keeping in dotfiles: a link to it stays a link, and comments in it do not last, since `preset save` writes the file anew.

## When it fails

```
no sound server to talk to             pipewire-pulse is not running for this user
WirePlumber did not store the change   wireplumber is not running, so a silent app's volume is kept nowhere
```

## Notes

- A name is any part of what `list` prints that fits one thing. `out` and `in` are the defaults, and `out:`, `in:` or `app:` before a name says which kind.
- A volume goes up to 150, where 100 is the sound as its app sends it.
- Volumes, mutes and defaults are changed on the sound server, and WirePlumber writes them to its own state.
- A bar or a widget can run it: `list --json` is the whole picture, and `wait` says when to draw it again. Start the next `wait` before reading `list`, so no change falls between the two.

## Compatibility

Linux with PipeWire, its PulseAudio server (`pipewire-pulse`) and WirePlumber 0.5 or newer. Not WirePlumber 0.4 or PulseAudio itself: a silent app is read from the state file WirePlumber keeps since 0.5, and they keep theirs another way. Not macOS or Windows, which PipeWire does not run on.

## License

AGPL-3.0-only
