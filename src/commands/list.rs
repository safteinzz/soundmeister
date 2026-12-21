//! `soundmeister list`: every output, input and app with its volume.

use anyhow::Result;
use colored::Colorize;

use crate::balance;
use crate::mixer::{self, App, AppState, Device, Mixer};
use crate::pulse::Conn;
use crate::seen::Seen;

pub fn run(json: bool) -> Result<()> {
    let mut conn = Conn::open()?;
    balance::note(&mut conn);
    let mixer = Mixer::read(&mut conn)?;
    Seen::note(&mixer);
    if json {
        say!("{}", serde_json::to_string_pretty(&mixer)?);
        return Ok(());
    }
    let width = mixer
        .outputs
        .iter()
        .chain(&mixer.inputs)
        .map(|device| device.label.chars().count())
        .chain(mixer.apps.iter().map(|app| app.name.chars().count()))
        .max()
        .unwrap_or(0);

    say!("{}", "Outputs".bold());
    devices(&mixer.outputs, width);
    say!("\n{}", "Inputs".bold());
    devices(&mixer.inputs, width);
    say!("\n{}", "Apps".bold());
    if mixer.apps.is_empty() {
        say!("  {}", "none".dimmed());
    }
    for app in &mixer.apps {
        say!("{}", app_line(app, width).trim_end());
    }
    Ok(())
}

fn devices(devices: &[Device], width: usize) {
    if devices.is_empty() {
        say!("  {}", "none".dimmed());
    }
    for device in devices {
        let mark = if device.default {
            "●".green()
        } else {
            " ".normal()
        };
        let line = match device.volume {
            Some(percent) => format!(
                "{mark} {:width$}  {}  {}  {}",
                device.label,
                level(Some(percent)),
                muted(device.muted),
                channels(device, percent)
            ),
            None => format!(
                "{mark} {}  {}",
                format!("{:width$}", device.label).dimmed(),
                if device.chosen {
                    "waiting".yellow()
                } else {
                    "away".dimmed()
                }
            ),
        };
        say!("{}", line.trim_end());
    }
}

/// `levelled`, or each channel of a device with its level where one is not
/// at `percent`, the level of the loudest.
fn channels(device: &Device, percent: u32) -> colored::ColoredString {
    if device.levelled {
        return "levelled".yellow();
    }
    if device
        .channels
        .iter()
        .all(|channel| channel.volume == percent)
    {
        return "".normal();
    }
    let names = device.channels.iter().map(|channel| channel.name.as_str());
    mixer::channels_line(names, &device.levels, &device.levels).dimmed()
}

fn app_line(app: &App, width: usize) -> String {
    let state = match app.state {
        AppState::Playing => format!("{:7}", app.state.word()).green(),
        AppState::Paused | AppState::Silent => format!("{:7}", app.state.word()).dimmed(),
    };
    format!(
        "  {:width$}  {}  {}  {state}  {}",
        app.name,
        level(app.volume),
        muted(app.muted),
        app.output.as_deref().unwrap_or("")
    )
}

/// A volume in a column four wide, blank when there is none to show.
fn level(percent: Option<u32>) -> String {
    percent.map_or_else(|| " ".repeat(4), |percent| format!("{percent:>3}%"))
}

/// `muted` or the blanks that keep the next column in place.
fn muted(muted: bool) -> colored::ColoredString {
    if muted {
        "muted".yellow()
    } else {
        "     ".normal()
    }
}
