#!/usr/bin/env bash
# A staged home for the README pictures, with a sound server of its own.
# Nothing here touches your real home, your real sound server or your real
# devices: every path is redirected into ./home, XDG variables included, and
# the outputs, the input and the apps in the pictures are invented.
#
#   ./stage.sh up        build the staged home and start its sound server
#   ./stage.sh up call   the same, with the call recording
#   ./stage.sh shell     a shell where `soundmeister` is this build (what a tape records)
#   ./stage.sh down      stop the sound server, then delete the stage
#
# `up` only runs in the render container (./render.sh). A second sound server on
# a machine that already has one is not something a picture is worth.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

STAGE="$HERE/home"
BIN="$STAGE/.bin"
# The sound server's sockets and the process numbers of the stage's programs,
# kept off the mounted repo: a container that dies mid-take then leaves neither
# behind, and a number from one container is another program in the next.
RUN_DIR="/tmp/soundmeister-demo-stage"
SM="$HERE/../target/release/soundmeister"

# Written by `up`, required by `down`. See the guard further down.
MARKER=".soundmeister-demo-stage"

# The complete environment anything staged runs in. Used with `env -i`, so this
# is not "the real environment plus overrides": it is everything there is.
env_for_stage() {
  echo "HOME=$STAGE" \
       "XDG_CONFIG_HOME=$STAGE/.config" \
       "XDG_DATA_HOME=$STAGE/.local/share" \
       "XDG_STATE_HOME=$STAGE/.local/state" \
       "XDG_CACHE_HOME=$STAGE/.cache" \
       "XDG_RUNTIME_DIR=$RUN_DIR" \
       "PATH=$BIN:/usr/local/bin:/usr/bin:/bin" \
       "TERM=${TERM:-xterm-256color}" \
       "COLORTERM=truecolor" \
       "LANG=C.UTF-8"
}

# Runs a program in the staged environment and nothing else.
staged() { (cd "$STAGE" && env -i $(env_for_stage) "$@"); }

# Starts a program of the stage that keeps running, and notes it for `down`.
keep_running() {
  local name="$1"
  shift
  (cd "$STAGE" && exec env -i $(env_for_stage) "$@" > "$STAGE/.log/$name.log" 2>&1) &
  echo $! >> "$RUN_DIR/pids"
}

# Waits until a command succeeds, for at most ten seconds.
until_it_works() {
  local tries=0
  until staged "$@" > /dev/null 2>&1; do
    tries=$((tries + 1))
    [ "$tries" -lt 100 ] || { echo "stage.sh: \`$*\` never worked: see $STAGE/.log" >&2; exit 1; }
    sleep 0.1
  done
}

in_a_container() { [ -f /run/.containerenv ] || [ -f /.dockerenv ]; }

# What WirePlumber kept from earlier: the volume of each app, playing or not,
# and of each one that records.
# A gain is the cube of the level a mixer shows: 0.064 is 40%.
write_kept_volumes() {
  mkdir -p "$STAGE/.local/state/wireplumber"
  cat > "$STAGE/.local/state/wireplumber/stream-properties" <<'EOF'
[stream-properties]
Output/Audio:application.name:radio={"volume":1.000000, "mute":false, "channelVolumes":[0.064000, 0.064000], "channelMap":["FL", "FR"]}
Output/Audio:application.name:browser={"volume":1.000000, "mute":false, "channelVolumes":[0.343000, 0.343000], "channelMap":["FL", "FR"]}
Output/Audio:application.name:call={"volume":1.000000, "mute":false, "channelVolumes":[1.000000, 1.000000], "channelMap":["FL", "FR"]}
Output/Audio:application.name:game={"volume":1.000000, "mute":false, "channelVolumes":[0.166375, 0.166375], "channelMap":["FL", "FR"]}
Input/Audio:application.name:call={"volume":1.000000, "mute":false, "channelVolumes":[1.000000, 1.000000], "channelMap":["FL", "FR"]}
Input/Audio:application.name:recorder={"volume":1.000000, "mute":false, "channelVolumes":[0.729000, 0.729000], "channelMap":["FL", "FR"]}
EOF
}

# WirePlumber looks for no hardware: the stage's devices are the ones made below.
write_wireplumber_config() {
  mkdir -p "$STAGE/.config/wireplumber/wireplumber.conf.d"
  cat > "$STAGE/.config/wireplumber/wireplumber.conf.d/10-stage.conf" <<'EOF'
wireplumber.profiles = {
  main = {
    hardware.audio = disabled
    hardware.bluetooth = disabled
    hardware.video-capture = disabled
  }
}
EOF
}

# Two presets: the pair in use, and a headset that is not connected.
write_presets() {
  mkdir -p "$STAGE/.config/soundmeister"
  cat > "$STAGE/.config/soundmeister/presets.toml" <<'EOF'
[desk.output]
name = "desk-speakers"
label = "Desk Speakers"

[desk.input]
name = "desk-microphone"
label = "Desk Microphone"

[calls.output]
name = "bluez_output.00_11_22_33_44_55.1"
label = "Headset"

[calls.input]
name = "bluez_input.00:11:22:33:44:55"
label = "Headset"
EOF
}

# A device that plays into nothing or records nothing, under a name of its own.
device() {
  local class="$1" name="$2" label="$3"
  staged pw-cli create-node adapter "{ factory.name=support.null-audio-sink node.name=$name node.description=\"$label\" media.class=$class audio.position=\"FL,FR\" object.linger=true }" > /dev/null
}

# A device made by `device` takes no level until sound has gone through it
# once: this plays into it or records from it for a second, as an app the
# stage already has, so the mixer lists nothing new.
woken() {
  local program="$1" client="$2" name="$3"
  shift 3
  staged timeout 1 "$program" --client-name="$client" --device="$name" --raw "$@" > /dev/null 2>&1 || true
}

# An app that plays silence, which a mixer lists like any other sound.
app() {
  keep_running "$1" paplay --client-name="$1" --device=desk-speakers --raw /dev/zero
}

# An app that records the staged microphone and keeps nothing.
recorder() {
  keep_running "$1-records" parec --client-name="$1" --device=desk-microphone --raw /dev/null
}

up() {
  down_quiet
  in_a_container || {
    echo "stage.sh: \`up\` starts a sound server of its own, so it only runs in the render container: use \`./render.sh\`" >&2
    exit 1
  }
  [ -x "$SM" ] || { echo "stage.sh: no \`$SM\`: run \`cargo build --release\` first" >&2; exit 1; }
  mkdir -p "$STAGE/.log" "$BIN"
  mkdir -p -m 700 "$RUN_DIR"
  # Stamp it before anything else, so a later `down` can prove this tree is ours.
  : > "$STAGE/$MARKER"
  ln -sf "$(cd "$(dirname "$SM")" && pwd)/soundmeister" "$BIN/soundmeister"

  write_kept_volumes
  write_wireplumber_config
  write_presets

  keep_running pipewire pipewire
  until_it_works pw-cli info 0
  keep_running wireplumber wireplumber
  keep_running pipewire-pulse pipewire-pulse
  until_it_works pactl info

  device Audio/Sink desk-speakers "Desk Speakers"
  device Audio/Sink living-room-tv "Living Room TV"
  device Audio/Source/Virtual desk-microphone "Desk Microphone"
  until_it_works soundmeister default out:desk-speakers
  staged soundmeister default in:desk-microphone > /dev/null

  app radio
  app browser
  woken paplay radio living-room-tv /dev/zero
  woken parec recorder desk-microphone
  recorder recorder
  # Only the recorders' picture has a call going on.
  [ "${1:-}" != call ] || recorder call
  # WirePlumber hands each app its kept volume a moment after it appears.
  sleep 1.5
  staged soundmeister set out:desk-speakers 60 > /dev/null
  staged soundmeister set out:living-room-tv 35 > /dev/null
  staged soundmeister set in:desk-microphone 80 > /dev/null

  echo "staged in $STAGE"
  echo
  echo "  ./stage.sh shell  a shell where soundmeister is this build"
  echo "  ./stage.sh down   tear it all down"
}

# Stops what `keep_running` started, the newest first.
stop_programs() {
  [ -f "$RUN_DIR/pids" ] || return 0
  local pid
  for pid in $(tac "$RUN_DIR/pids"); do
    kill "$pid" 2> /dev/null || true
  done
  sleep 0.3
}

# ---------------------------------------------------------------------------
# the teardown guard
# ---------------------------------------------------------------------------
# A rig is a convenience script with a recursive delete in it, run half
# attentively while thinking about something else, against a path some scenario
# may have mounted a remote filesystem onto. Both halves of that have already
# happened in this workflow: a stage path that pointed somewhere real and was
# deleted because the script trusted its own variable, and an sshfs mount inside
# a staged home torn down with `rm -rf`, which walked through the mountpoint and
# deleted the dotfiles on the machine at the far end. So the delete is proved
# rather than trusted.
refuse() { echo "REFUSING to delete $STAGE: $1" >&2; exit 1; }

# The mount points on $1 or under it, deepest first, one per line. /proc/mounts
# writes a space, a tab, a newline and a backslash in a path as octal escapes,
# and each path is compared as plain text, since as a regex any `(` or `.` in
# the stage's path matched something else or nothing at all.
mounts_under() {
  awk -v s="$1" '
    function decode(p,   out, i, c) {
      out = ""
      for (i = 1; i <= length(p); i++) {
        c = substr(p, i, 1)
        if (c == "\\" && substr(p, i + 1, 3) ~ /^[0-7][0-7][0-7]$/) {
          out = out sprintf("%c", substr(p, i + 1, 1) * 64 + substr(p, i + 2, 1) * 8 + substr(p, i + 3, 1))
          i += 3
        } else {
          out = out c
        }
      }
      return out
    }
    { p = decode($2); if (p == s || index(p, s "/") == 1) print length(p) "\t" p }' /proc/mounts |
    sort -rn | cut -f2-
}

assert_safe_to_delete() {
  case "$STAGE" in
    /*) ;;
    *) refuse "the stage path must be absolute" ;;
  esac
  # Resolve symlinks first: a link pointing the stage at something real must not
  # let a delete through on the strength of a harmless-looking path.
  local real
  real="$(cd "$STAGE" && pwd -P)" || refuse "cannot resolve the path"
  case "$real" in
    / | /home | /root | /usr | /etc | /var | /opt | /srv | /boot | /tmp)
      refuse "that is a system directory" ;;
  esac
  [ "$real" = "$HOME" ] && refuse "that is your home directory"
  case "$HOME/" in
    "$real"/*) refuse "your home directory is inside it" ;;
  esac
  # The real gate: only ever delete a tree this script built and stamped.
  [ -f "$real/$MARKER" ] || refuse "no \`$MARKER\` in it, so this script did not build it"
  # Unmount anything on it or under it, longest path first, then check again: a
  # recursive delete walks straight through a mountpoint and removes the far side.
  local mp
  while IFS= read -r mp; do
    [ -n "$mp" ] || continue
    echo "unmounting $mp"
    fusermount -u "$mp" 2> /dev/null || umount "$mp" 2> /dev/null || true
  done < <(mounts_under "$real")
  if [ -n "$(mounts_under "$real")" ]; then
    refuse "something is still mounted on it or under it; unmount it by hand and rerun"
  fi
  # A mount taken off the stage itself uncovers the folder underneath, which
  # has to carry the marker on its own.
  [ -f "$real/$MARKER" ] || refuse "no \`$MARKER\` in it once unmounted, so this script did not build what is left"
}

down_quiet() {
  [ -d "$STAGE" ] || return 0
  assert_safe_to_delete
  stop_programs
  # --one-file-system as a second net, in case the mount check was wrong.
  rm -rf --one-file-system "$STAGE"
  rm -rf "$RUN_DIR"
}

# ---------------------------------------------------------------------------
# the shell in frame
# ---------------------------------------------------------------------------
# The prompt is invented, and deliberately not the renderer's own. Sourcing a
# real ~/.bashrc paints a different picture on every machine that regenerates
# the assets, which defeats the point of keeping the rig in the repo: these
# images are a build output, and a build output that depends on whose machine
# ran it is not reproducible. A username is not a leak, but `user@host` is the
# same for everyone. Every tape sets the same theme and font for the same reason.
write_demorc() {
  cat > "$STAGE/.demorc" <<'EOF'
PS1='\[\e[38;5;114m\]user@host\[\e[0m\]:\[\e[38;5;110m\]\w\[\e[0m\]\$ '
unset PROMPT_COMMAND
HISTFILE=
clear
EOF
}

# A shell that finds this build as `soundmeister`, so the picture shows the
# command you actually type rather than a path into target/release. It starts
# in the staged home, so the `~` in the prompt is the fixture and not your files.
open_shell() {
  [ -f "$STAGE/$MARKER" ] || { echo "stage.sh: no stage: run \`./stage.sh up\` first" >&2; exit 1; }
  write_demorc
  (cd "$STAGE" && env -i $(env_for_stage) \
    bash --noprofile --rcfile "$STAGE/.demorc" -i)
}

case "${1:-up}" in
  up)    up "${2:-}" ;;
  shell) open_shell ;;
  down)  down_quiet; echo "torn down" ;;
  *)     echo "usage: $0 [up [call]|shell|down]" >&2; exit 2 ;;
esac
