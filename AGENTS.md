<!-- For AI agents, not people: README is for people. Every invariant and gotcha needed to change this repo, each with its one reason, telegraphic. Never how a fact was found or what changed. One point per line, never hard-wrapped. -->
# AGENTS.md

## Hard rules
- Tool acts on machine's live sound server whatever `HOME` says: test changing command with `--dry-run`, or on stream you opened yourself, and put back every volume, mute, default and preset you touched.
- Own files follow `XDG_CONFIG_HOME` (presets) and `XDG_STATE_HOME` (label cache, kept balances): point both at temp dir when testing, else test writes user's real presets and balances. `XDG_STATE_HOME` also moves where WirePlumber's state is read, so copy its `stream-properties` and `default-nodes` there or silent apps and remembered devices vanish.
- Never start, stop or restart PipeWire or WirePlumber to test: user's sound goes with them.

## Invariants and gotchas
- `stored::Identity::of` must match WirePlumber's `formKey` in `/usr/share/wireplumber/scripts/node/state-stream.lua`: `media.role` only when `Notification`, else first of `application.id`, `application.name`, `media.name`, `node.name`. Any other rule shows silent app and its live stream as two apps and stores silent change under key nothing reads.
- Sound server lists role under PulseAudio's name (`event`), WirePlumber files stream under PipeWire's (`Notification`): `mixer` translates that one role, the only one that keys a stream.
- Stored `channelVolumes` are linear gain, percent is its cube root: 50% is 0.125.
- Silent change (`silent.rs`) is done only when WirePlumber's state file shows new value, never when set call returns: WirePlumber hands stream its stored values moment after it appears and overwrites earlier change (hence `SETTLE`), and writes file second or two after change (hence poll and retry).
- Silent stream carries identity property and nothing ranked above it. Client's `application.name` reaches every stream, so `media.name` and `node.name` identities cannot be opened (`OPENABLE`) and are not listed as silent apps.
- Silent stream is corked with no volume given: uncorked wakes output device, and volume given at creation beats restored one.
- WirePlumber stores level only when its gain differs from stored one in first four decimals, and every level under 5% is zero there: silent change between two such levels goes through 5% first (`ASIDE`), else nothing is stored and change waits out its retries.
- One silent change at a time, across processes (`silent.lock`): of two that overlap WirePlumber stores only later value, and earlier call waits out its retries for one that never shows.
- Server has only level of each channel: program that puts them at one level, or volume through zero, leaves no balance to read. `balance` keeps it in `balance.toml`, per node name and port in use, as WirePlumber keeps volume per port: speakers and headphones of one card share node name.
- Volume of whole thing moves channels by their shares of loudest (`Device::at`, `balance::moved`, stored balance in `silent`), never one level on all: that wipes balance.
- Kept balance changes two ways only (`balance::read`): `set` with volume per channel, where same level on all drops it, and levels that are not level, show 1% or more (`TELLING`) and are off kept one, which is balance another mixer set. Level channels are never taken for new balance: they are what flattening leaves, so device is `levelled` and `rebalance` puts kept one back. Under `TELLING` with nothing kept, levels count as level: ratio of two tiny levels is rounding.
- `balance::note` reads levels itself with `balance.lock` held, and `set` writes server first, file second: reading older than balance just kept would write old one back. Only `list` and `set` without `--dry-run` write file.
- `balance.toml` that cannot be read is error for whoever writes it (`Kept::load`), never empty start: writing from empty one wipes every kept balance. `list` shows without it, `set` per channel and `rebalance` refuse.
- Own files are written through links (`files::write_whole`): `presets.toml` linked into dotfiles must stay link, and rename over it replaces link with plain file.
- `rebalance` reads nodes and sets at once, with no `Mixer::read` between: level another program moves meanwhile goes back to one read.
- Channel whose new percent is one it shows keeps its level (`+0`, or same number): percent only rounds level, and writing rounded one shifts balance.
- Volume per channel is one argument, `54,60`: several values after `<TARGET>` would need `allow_hyphen_values`, and then take `--dry-run` for volume.
- `pulse::Conn` is blocking, one command at a time. Server sends events between answers, dropped by sequence number. `arrives` waits through `fill_buf`, because timeout inside `read_exact` loses bytes and leaves stream out of step.
- Server takes cookie of exactly 256 bytes and reads nothing into it: missing or odd cookie file is replaced by 256 zeros, since user who never ran PulseAudio program has no file.
- Only local socket is reachable: `PULSE_SERVER` naming anything else is error, never silent fall back to local server.
- Sound server refuses default device that is not connected, so that choice is written with `pw-metadata` (`default.configured.audio.sink`, `.source`). `chosen` reads same metadata, since server only reports device in use.
- PipeWire describes device only while connected: `seen` caches labels, and Bluetooth name comes from `bluetoothctl` once, then cache. No answer is cached too and asked again after an hour, because without Bluetooth service `bluetoothctl` never answers and each question costs its full wait. Only `list` writes cache, so `--dry-run` command writes nothing.
- Names come from other programs: every label and app name is made printable where built (`mixer::printable`), since control character in one would drive terminal.
- Lookup (`Mixer::one`): node name and app `id` are taken whole only, label and app name also in part. Exact name given whole must never land on another thing containing it, which is what script or front end passing `out:<name>` relies on. Same case beats other case, so two names differing only in case stay reachable. Empty name, bare `app:` included, is refused: it is part of every name, so it would act on whatever single thing is there.
- `preset save` keeps chosen device, which may be waiting to connect, over device in use: preset records choice.
- Front ends run this as their interface, so each of these is promise and changing one breaks them: JSON field and state names (`list --json`, `preset --json`), handles `out:<name>`, `in:<name>`, `app:<id>`, `set <handle> <N>` and `<N>,+0` with `+0` for channel left alone, `rebalance`, exit 0 from `wait` for both `changed` and `timeout`, and `error: ` opening every complaint on stderr.
- Output goes through `say!`, never `println!`: reader that has gone must end program quietly (exit 141), where `println!` panics with raw OS error. Errors are printed by `main`, because error returned from `main` prints stack trace whenever `RUST_BACKTRACE` is set.
- Preset name: letters, digits, `-`, `_`, never leading `-`, which command line reads as option.
- Every changing command takes `--dry-run` and prints same lines as real run.
- `runs` in `Cargo.toml` lists every program started by name (`pw-metadata`, `bluetoothctl`): update with `Command::new`. `cargo`, which `self` runs, stays out: install does not need it.
- `self` answers with exit code of its own, so `main` returns what `selfcmd::run` gives and it prints its own complaints: `self check` is 0 newest, 1 newer out, 2 no answer, and script gates on code. Crate crates.io does not list answers 2.
- `self update` asks before installing and fails with no terminal to ask on, never quiet no: script passes `-y`.

## Demo rig
- README pictures are stills, one per feature section, no hero: `list.tape` renders `readme-assets/list.png` (silent app set, then `list`), `presets.tape` renders `presets.png` (save, apply to devices not connected, list), `balance.tape` renders `balance.png` (volume per channel, both moved, `pactl` levelling them, `rebalance`).
- `demo/render.sh` renders in container (image `demo/Dockerfile`, adds PipeWire, `pipewire-pulse`, WirePlumber, `pactl`, `paplay`): `./render.sh` builds release binary, then gives each tape own container that stages, records, tears down.
- `demo/stage.sh up` starts sound server of its own in stage (`$XDG_RUNTIME_DIR` at `/tmp/soundmeister-demo-stage`), so it runs only in container and refuses elsewhere: second sound server beside user's is how their sound breaks. WirePlumber there has hardware off, and no D-Bus, which it and PipeWire only complain about in `demo/home/.log`.
- Stage's devices are `support.null-audio-sink` nodes from `pw-cli`: outputs `Desk Speakers` (default) and `Living Room TV`, input `Desk Microphone`. Such node takes no level until sound went through it once (`woken`), which no real device needs.
- Apps `radio` and `browser` are `paplay` playing silence. `call` and `game` exist only in seeded `stream-properties`, which also gives the two playing their volumes: WirePlumber hands them over, as on real machine.
- `Headset` is in no sound server: only preset `calls` names it, by invented Bluetooth node names, so it lists `away` and applying preset leaves it `waiting`.
- Stage's process numbers are kept beside its sockets in `/tmp/soundmeister-demo-stage`, never in `demo/home`: that folder is on mounted repo, and number left by container that died is another program in next one.

## Build / lint / test
- `cargo build --release`, binary at `target/release/soundmeister`. Installed copy in `~/.cargo/bin` is one user's desktop runs: never test with it.
- Gate's fourth step is `cargo +1.89 msrv`. Floor is 1.89 for `File::lock`, which `balance` holds its file with.
- Tests are unit tests of pure logic, in file they cover (`volume`, `balance`, `mixer` lookup, `stored`, `selfcmd`), plus `tests/readme.rs`: README's description block against `Cargo.toml`. None opens sound server, reads `XDG_*` folder or starts program: suite must pass on machine with no sound, and `set_var` is `unsafe` in this edition.
- Untested: all that goes through sound server or WirePlumber's files (`pulse`, `silent`, `chosen`, every command's `run`), `balance.toml` and `presets.toml` on disk, `self` against crates.io. Those are checked by hand, within Hard rules.

## Overview
`soundmeister`: Rust CLI, volume mixer for PipeWire that also reaches apps silent right now. Front ends are other projects that run it. Not published.
Layout is `//!` atop `src/main.rs`.

## Self-repair
If anything here contradicts code, code wins; fix AGENTS.md in same session you notice drift.
