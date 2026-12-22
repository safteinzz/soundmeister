//! `soundmeister preset`: an output and an input switched together, by name.

use anyhow::{Result, bail};
use colored::Colorize;
use serde::Serialize;

use crate::commands::default::choose;
use crate::mixer::{self, Kind, Mixer};
use crate::presets::{self, Preset, Presets, Saved};
use crate::pulse::Conn;

#[derive(clap::Args)]
pub struct PresetArgs {
    #[command(subcommand)]
    action: Option<Action>,

    /// One object per preset: `name`, `active`, and `output` and `input`, each null or a `name` and a `label`
    #[arg(long)]
    json: bool,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Keep the output and input chosen now under a name  <NAME>
    ///   -o DEVICE    this output, connected or not
    ///   -i DEVICE    this input, connected or not
    ///   --dry-run    print what would change and change nothing
    #[command(verbatim_doc_comment)]
    Save {
        /// What to call it, in letters, digits, `-` and `_`, replacing a preset already called that
        name: String,
        /// The output to keep, by a name `list` prints or part of one (the one chosen, or in use where none was)
        #[arg(short, long, value_name = "DEVICE")]
        output: Option<String>,
        /// The input to keep, by a name `list` prints or part of one (the one chosen, or in use where none was)
        #[arg(short, long, value_name = "DEVICE")]
        input: Option<String>,
        /// Print what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },

    /// Make a preset's output and input the defaults  <NAME>
    ///   --dry-run    print what would change and change nothing
    #[command(verbatim_doc_comment)]
    Apply {
        /// The preset, as `preset` lists it
        name: String,
        /// Print what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },

    /// Forget a preset  <NAME>
    ///   --dry-run    print what would change and change nothing
    #[command(verbatim_doc_comment)]
    Rm {
        /// The preset, as `preset` lists it
        name: String,
        /// Print what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },
}

pub fn run(args: PresetArgs) -> Result<()> {
    if args.json && args.action.is_some() {
        bail!("`--json` goes with a bare `preset`, which lists them");
    }
    match args.action {
        None => list(args.json),
        Some(Action::Save {
            name,
            output,
            input,
            dry_run,
        }) => save(&name, output.as_deref(), input.as_deref(), dry_run),
        Some(Action::Apply { name, dry_run }) => apply(&name, dry_run),
        Some(Action::Rm { name, dry_run }) => rm(&name, dry_run),
    }
}

#[derive(Serialize)]
struct Listed<'a> {
    name: &'a str,
    active: bool,
    output: Option<Shown<'a>>,
    input: Option<Shown<'a>>,
}

/// A device a preset keeps, under the label it goes by now.
#[derive(Serialize)]
struct Shown<'a> {
    name: &'a str,
    label: String,
}

/// The label `mixer` has for a device a preset keeps, which is the one it has
/// now or had when last seen, and failing both the one saved with the preset.
fn shown<'a>(mixer: &'a Mixer, kind: Kind, saved: &'a Saved) -> Shown<'a> {
    let known = mixer
        .devices(kind)
        .iter()
        .find(|device| device.name == saved.name);
    Shown {
        name: &saved.name,
        label: known.map_or_else(
            || mixer::printable(&saved.label),
            |device| device.label.clone(),
        ),
    }
}

fn list(json: bool) -> Result<()> {
    let presets = Presets::load()?;
    let mixer = Mixer::read(&mut Conn::open()?)?;
    let listed: Vec<Listed<'_>> = presets
        .by_name
        .iter()
        .map(|(name, preset)| Listed {
            name,
            active: is_active(preset, &mixer),
            output: preset
                .output
                .as_ref()
                .map(|saved| shown(&mixer, Kind::Output, saved)),
            input: preset
                .input
                .as_ref()
                .map(|saved| shown(&mixer, Kind::Input, saved)),
        })
        .collect();
    if json {
        say!("{}", serde_json::to_string_pretty(&listed)?);
        return Ok(());
    }
    if listed.is_empty() {
        say!(
            "no presets yet: `{} preset save <NAME>` keeps the output and input chosen now",
            env!("CARGO_PKG_NAME")
        );
        return Ok(());
    }
    let name_width = listed
        .iter()
        .map(|p| p.name.chars().count())
        .max()
        .unwrap_or(0);
    let output_width = listed
        .iter()
        .map(|p| cell(&p.output).chars().count())
        .max()
        .unwrap_or(0);
    for preset in &listed {
        let mark = if preset.active {
            "●".green()
        } else {
            " ".normal()
        };
        say!(
            "{mark} {:name_width$}  {}  {:output_width$}  {}  {}",
            preset.name,
            "output".dimmed(),
            cell(&preset.output),
            "input".dimmed(),
            cell(&preset.input)
        );
    }
    Ok(())
}

/// The label of a device in a preset's row, a `-` where the preset keeps none.
fn cell<'a>(shown: &'a Option<Shown<'_>>) -> &'a str {
    shown.as_ref().map_or("-", |shown| shown.label.as_str())
}

/// Whether every device the preset names is the one chosen now, or the one in
/// use where nothing was chosen.
fn is_active(preset: &Preset, mixer: &Mixer) -> bool {
    let fits = |kind: Kind| {
        preset.device(kind).is_none_or(|saved| {
            let in_use = mixer.default(kind).map(|device| device.name.as_str());
            mixer.chosen.of(kind).or(in_use) == Some(saved.name.as_str())
        })
    };
    (preset.output.is_some() || preset.input.is_some()) && fits(Kind::Output) && fits(Kind::Input)
}

fn save(name: &str, output: Option<&str>, input: Option<&str>, dry_run: bool) -> Result<()> {
    presets::check_name(name)?;
    // A file that cannot be read is said on a dry run too.
    Presets::load()?;
    let mixer = Mixer::read(&mut Conn::open()?)?;
    let pick = |kind: Kind, query: Option<&str>| -> Result<Option<Saved>> {
        let device = match query {
            Some(query) => Some(mixer.device(query, Some(kind))?),
            // What was chosen may be waiting to be connected, and is what the preset is for.
            None => mixer
                .devices(kind)
                .iter()
                .find(|device| device.chosen)
                .or_else(|| mixer.default(kind)),
        };
        Ok(device.map(|device| Saved {
            name: device.name.clone(),
            label: device.label.clone(),
        }))
    };
    let preset = Preset {
        output: pick(Kind::Output, output)?,
        input: pick(Kind::Input, input)?,
    };
    if preset.output.is_none() && preset.input.is_none() {
        bail!("there is no output and no input to keep as `{name}`");
    }

    let lines: Vec<String> = [Kind::Output, Kind::Input]
        .into_iter()
        .filter_map(|kind| {
            Some(format!(
                "  {:6}  {}",
                kind.word(),
                preset.device(kind)?.label
            ))
        })
        .collect();
    // Written before it is said, so a failed write prints no preset.
    if !dry_run {
        Presets::change(|presets| {
            presets.by_name.insert(name.to_string(), preset);
            Ok(())
        })?;
    }
    say!("{name}");
    for line in lines {
        say!("{line}");
    }
    Ok(())
}

fn apply(name: &str, dry_run: bool) -> Result<()> {
    let presets = Presets::load()?;
    let preset = presets.get(name)?;
    let mut conn = Conn::open()?;
    let mixer = Mixer::read(&mut conn)?;
    for kind in [Kind::Output, Kind::Input] {
        let Some(saved) = preset.device(kind) else {
            continue;
        };
        let connected = mixer
            .devices(kind)
            .iter()
            .any(|device| device.connected && device.name == saved.name);
        let label = shown(&mixer, kind, saved).label;
        choose(&mut conn, kind, &saved.name, &label, connected, dry_run)?;
    }
    Ok(())
}

fn rm(name: &str, dry_run: bool) -> Result<()> {
    Presets::load()?.get(name)?;
    if !dry_run {
        Presets::change(|presets| {
            presets.get(name)?;
            presets.by_name.remove(name);
            Ok(())
        })?;
    }
    say!("{name}  removed");
    Ok(())
}
