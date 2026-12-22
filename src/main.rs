//! soundmeister: a volume mixer for PipeWire on the command line, which also
//! reaches apps that are silent right now, and each app that records.
//!
//! This file is the clap `Cmd` enum and the dispatch match. What can be run is
//! `soundmeister --help`, which renders from the manifest, the doc comments
//! here and `AFTER`, and is the only copy of that list.
//!
//! `pulse` talks to the sound server, `mixer` turns its answers into one
//! picture and finds things in it by name, `stored` and `chosen` read what
//! WirePlumber keeps, `silent` changes it for an app with no stream open,
//! `balance` keeps how loud the channels of each device are next to each
//! other, `seen` keeps the label of each device for when it is not connected,
//! `bluez` asks for the name of a Bluetooth device that is away, and `files`
//! writes the files this program keeps.

/// Prints a line of the command's output, as `out::line` does it.
macro_rules! say {
    ($($arg:tt)*) => {
        $crate::out::line(format_args!($($arg)*))
    };
}

mod balance;
mod bluez;
mod chosen;
mod commands;
mod files;
mod mixer;
mod out;
mod presets;
mod pulse;
mod seen;
mod silent;
mod stored;
mod volume;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use commands::preset::PresetArgs;
use volume::Changes;

/// What no single command owns, then what a script can expect, then where to look next.
const AFTER: &str = concat!(
    "\
A <TARGET>, <DEVICE> or <APP> is a name `list` prints, or any part of one that
fits a single thing: `radio`, `headset`. `out` and `in` are the default output and input,
and `out:`, `in:` or `app:` before a name says which kind when two share it. `rec:` before a
name is a recorder, an app as it records: `mute rec:call` stops it hearing you, where
`mute call` stops you hearing it.

In `list`, ● is the default and `muted` is muted. A device not connected is `waiting` if
you chose it, so it takes over on connecting, else `away`. `balance 90:100` is how loud
each channel of a device is next to the loudest, shown when they differ. `levelled` is a
device whose balance another program undid, which `rebalance` puts back. An app is `playing`
and a recorder `recording`, or either is `paused` (a stream open, stopped) or `silent`:
no stream, yet `set` and `mute` reach it.

Output is written for people, and `list --json` and `preset --json` print it for a
script with fixed field and state names. A device's `name` and an app's `id` from there
are taken whole, never in part, so `out:<name>`, `app:<id>` and `rec:<id>` reach that one
thing only.
Errors go to stderr and the exit code is non-zero. Nothing prompts but `self update`,
which `-y` answers, every command that changes something takes `--dry-run`, and `set`,
`default` and `move` change one thing a call because each call carries one value.
Run `soundmeister <command> --help` for a command's details.",
    "\n\n",
    env!("CARGO_PKG_REPOSITORY"),
    "\ncontributors: ",
    env!("CARGO_PKG_AUTHORS"),
);

/// What `set --help` says about the channels of a device.
const BALANCE: &str = "\
A device's volume is that of its loudest channel, and its balance is how loud each
channel is next to that one, which is always 100: `90:100` has the left at 90% of the
right, at any volume, and `45:50` is the same balance. It is kept, so one volume moves
the channels together, and a volume for each channel sets a new balance too.";

/// `-V` stays a bare version string for scripts, while `--version` adds the
/// license, where it lives and who contributed. Every field comes from the
/// manifest.
const LONG_VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    "\n",
    env!("CARGO_PKG_LICENSE"),
    "  ",
    env!("CARGO_PKG_REPOSITORY"),
    "\ncontributors: ",
    env!("CARGO_PKG_AUTHORS"),
);

#[derive(Parser)]
#[command(
    name = "soundmeister",
    version,
    long_version = LONG_VERSION,
    about,
    arg_required_else_help = true,
    after_help = AFTER
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show every output, input, app and recorder with its volume, silent ones included
    ///   --json                       print it for a script instead of a person
    #[command(verbatim_doc_comment)]
    List {
        /// An object with `outputs`, `inputs`, `apps` and `recorders`. A device has `name`, `label`, `volume`, `muted`, `default`, `chosen`, `connected`, `levelled` and `channels`, each a `name`, a `volume` and a `balance`, which is how loud it is next to the loudest at 100, and an app has `id`, `name`, `state`, `volume`, `muted`, `output` and `output_name`, the `label` and `name` of the output it plays on, with null for a volume or an output it does not have. A recorder is as an app, with `input` for `output`
        #[arg(long)]
        json: bool,
    },

    /// Set the volume of an app, a recorder, an output or an input  <TARGET> <VOLUME>
    ///   soundmeister set radio 30    an app by its name in `list`, playing or silent
    ///   soundmeister set out 90:100  the default output, left at 90% of right
    #[command(verbatim_doc_comment, after_help = BALANCE)]
    Set {
        /// A name `list` prints or part of one, `out` or `in` for a default, or a name after `out:`, `in:`, `app:` or `rec:`
        target: String,
        /// `30` or `30%` to go there, `+5` or `-5` to step from where it is, within 0 to 150. For an output or input, `90:100` sets its balance and `54,60` the volume of each channel, in the order `list --json` names them, and `+0` leaves a channel as it is
        #[arg(allow_hyphen_values = true)]
        volume: Changes,
        /// Print what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },

    /// Mute apps, recorders, outputs or inputs  <TARGET>...
    ///   --dry-run                    print what would change and change nothing
    #[command(verbatim_doc_comment)]
    Mute {
        /// Names `list` prints or parts of them, `out` or `in` for a default, or a name after `out:`, `in:`, `app:` or `rec:`
        #[arg(required = true, value_name = "TARGET")]
        targets: Vec<String>,
        /// Print what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },

    /// Unmute apps, recorders, outputs or inputs  <TARGET>...
    ///   --dry-run                    print what would change and change nothing
    #[command(verbatim_doc_comment)]
    Unmute {
        /// Names `list` prints or parts of them, `out` or `in` for a default, or a name after `out:`, `in:`, `app:` or `rec:`
        #[arg(required = true, value_name = "TARGET")]
        targets: Vec<String>,
        /// Print what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },

    /// Put back the balance of each output and input that another program levelled
    ///   --dry-run                    print what would change and change nothing
    #[command(
        verbatim_doc_comment,
        after_help = "`list` shows such a device as `levelled`: every channel at one level, while a balance is kept for it."
    )]
    Rebalance {
        /// Print what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },

    /// Make a device the default output or input  <DEVICE>
    ///   --dry-run                    print what would change and change nothing
    #[command(verbatim_doc_comment)]
    Default {
        /// An output or input by a name `list` prints or part of one, or a name after `out:` or `in:`
        device: String,
        /// Print what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },

    /// Move a running app to another output, or a recorder to another input  <APP> <DEVICE>
    ///   soundmeister move radio tv   it plays there from now on
    ///   soundmeister move radio out  it follows the default output again
    #[command(verbatim_doc_comment)]
    Move {
        /// An app or recorder that is not `silent`, by a name `list` prints or part of one
        app: String,
        /// An output for an app, an input for a recorder, by a name `list` prints or part of one, and moved to the default, by `out` or `in` or by name, it follows the default again
        device: String,
        /// Print what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },

    /// Switch the default output and input together, by name  [COMMAND]
    ///   preset                       list them, ● the one in effect, `-` a device it keeps none of (--json)
    ///   preset save <NAME>           keep the output and input chosen now
    ///     -o DEVICE                  this output, connected or not (-i for the input)
    ///   preset apply <NAME>          make its output and input the defaults
    ///   preset rm <NAME>             forget one
    #[command(verbatim_doc_comment)]
    Preset(PresetArgs),

    /// Return when a volume, a mute, the default in use or what is connected or open changes
    ///   -t SECONDS                   stop after that long and print `timeout`, not `changed` (never stops)
    #[command(
        verbatim_doc_comment,
        after_help = "Only a change made while it waits is reported, so start the next `wait` before reading `list`."
    )]
    Wait {
        /// Stop after this many seconds and print `timeout`, where a change prints `changed` (never stops)
        #[arg(short, long, value_name = "SECONDS")]
        timeout: Option<u64>,
    },

    /// Manage soundmeister itself: `self update` reinstalls, `self check` looks for a newer release
    #[command(name = "self", subcommand)]
    Own(commands::selfcmd::Cmd),
}

fn main() -> ExitCode {
    // Keep piped output clean: no ANSI unless stdout is a terminal.
    if !std::io::stdout().is_terminal() {
        colored::control::set_override(false);
    }
    let done = match Cli::parse().cmd {
        Cmd::List { json } => commands::list::run(json),
        Cmd::Set {
            target,
            volume,
            dry_run,
        } => commands::set::run(&target, &volume, dry_run),
        Cmd::Rebalance { dry_run } => commands::rebalance::run(dry_run),
        Cmd::Mute { targets, dry_run } => commands::mute::run(&targets, true, dry_run),
        Cmd::Unmute { targets, dry_run } => commands::mute::run(&targets, false, dry_run),
        Cmd::Default { device, dry_run } => commands::default::run(&device, dry_run),
        Cmd::Move {
            app,
            device,
            dry_run,
        } => commands::move_app::run(&app, &device, dry_run),
        Cmd::Preset(args) => commands::preset::run(args),
        Cmd::Wait { timeout } => commands::wait::run(timeout),
        // It answers with exit codes of its own, and prints its own complaints.
        Cmd::Own(cmd) => return commands::selfcmd::run(cmd),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        // Printed here: an error returned from `main` drags a stack trace
        // along whenever `RUST_BACKTRACE` is set.
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
