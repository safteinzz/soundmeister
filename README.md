# soundmeister

<!-- desc:start -->
master of your sound - control everything that played, plays or will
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

![The list after a silent app was set to 30: outputs, inputs, apps and recorders, some of them silent](https://raw.githubusercontent.com/safteinzz/soundmeister/main/readme-assets/list.png)

Legend: ● the default

```bash
soundmeister list            # every output, input, app and recorder, silent ones included
soundmeister set call 30     # an app by any part of its name, playing or silent
soundmeister set out +5      # the default output, five points up
soundmeister mute call       # and `unmute` to undo it
```

A silent app's volume is the one WirePlumber keeps for it, so the app starts at the level you set, and nothing has to play to set it.

## Mute one app's microphone

Muting the microphone mutes it for everyone: this mutes it for the call, and the recording goes on.

![A call muted while a recorder goes on, then the list with both](https://raw.githubusercontent.com/safteinzz/soundmeister/main/readme-assets/recorders.png)

Legend: ● the default

```bash
soundmeister mute rec:call         # the call stops hearing you
soundmeister set rec:recorder 80   # how loud one app hears you
soundmeister mute call             # without `rec:`, you stop hearing the call
```

It also reaches an app that recorded before and is not recording now, so it can be muted before it listens again.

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

![A balance set, both channels moved together, levelled by another program and put back](https://raw.githubusercontent.com/safteinzz/soundmeister/main/readme-assets/balance.png)

```bash
soundmeister set out 90:100   # left at 90% of right, whatever the volume
soundmeister set out 70       # one volume moves both, and the balance holds
soundmeister rebalance        # put back a balance another program levelled
```

The sound server only has the level of each channel, so a program that puts them all at one level, or a volume that passes through zero, wipes the balance. soundmeister keeps it for each device and puts it back.

## Commands

```bash
soundmeister default headset    # make a device the default output or input
soundmeister preset rm movies   # forget a preset
soundmeister move radio tv      # send an app that is running to another output
soundmeister move rec:call usb  # record it from another input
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
~/.local/state/soundmeister/*.lock         held while a balance, a preset or a silent app is changed
```

`presets.toml` is the one worth keeping in dotfiles: a link to it stays a link, and comments in it do not last, since `preset save` writes the file anew.

## When it fails

```
no sound server to talk to             pipewire-pulse is not running for this user
WirePlumber did not store the change   wireplumber is not running, so a silent app's volume is kept nowhere
```

## Notes

- A name is any part of what `list` prints that fits one thing. `out` and `in` are the defaults, and `out:`, `in:` or `app:` before a name says which kind. An app as it records is only reached with `rec:`.
- An app built on the cpal audio library has a new name at every start, unless it runs in a sandbox. What is set on it while silent lasts until it restarts.
- A balance has a number for each channel, and only how they compare counts: the loudest shows as 100, so `45:50` is `90:100`. A device with more than two channels takes one for each, and `list` names them. `54,60` sets the volume of each channel instead.
- A volume goes up to 150, where 100 is the sound as its app sends it.
- Volumes, mutes and defaults are changed on the sound server, and WirePlumber writes them to its own state.
- A bar or a widget can run it: `list --json` is the whole picture, and `wait` says when to draw it again. Start the next `wait` before reading `list`, so no change falls between the two.

## Compatibility

Linux with PipeWire, its PulseAudio server (`pipewire-pulse`) and WirePlumber 0.5 or newer. Not WirePlumber 0.4 or PulseAudio itself: a silent app is read from the state file WirePlumber keeps since 0.5, and they keep theirs another way. Not macOS or Windows, which PipeWire does not run on.

## License

AGPL-3.0-only
