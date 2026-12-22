//! `soundmeister list`: every output, input, app and recorder with its volume.

use anyhow::Result;
use colored::Colorize;

use crate::balance;
use crate::mixer::{App, AppState, Device, Mixer};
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
        .chain(
            mixer
                .apps
                .iter()
                .chain(&mixer.recorders)
                .map(|app| app.shown().chars().count()),
        )
        .max()
        .unwrap_or(0);

    say!("{}", "Outputs".bold());
    devices(&mixer.outputs, width);
    say!("\n{}", "Inputs".bold());
    devices(&mixer.inputs, width);
    say!("\n{}", "Apps".bold());
    apps(&mixer.apps, width);
    say!("\n{}", "Recorders".bold());
    apps(&mixer.recorders, width);
    Ok(())
}

fn apps(apps: &[App], width: usize) {
    if apps.is_empty() {
        say!("  {}", "none".dimmed());
    }
    let states = apps.iter().map(|app| app.state.word().len()).max();
    for app in apps {
        say!("{}", app_line(app, width, states.unwrap_or(0)).trim_end());
    }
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
                balance_of(device)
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

/// `levelled`, or the balance of a device where it shows one channel under the loudest.
fn balance_of(device: &Device) -> colored::ColoredString {
    if device.levelled {
        return "levelled".yellow();
    }
    if device.channels.iter().all(|channel| channel.balance == 100) {
        return "".normal();
    }
    let names = device.channels.iter().map(|channel| channel.name.as_str());
    balance::line(names, &device.now, &device.now).dimmed()
}

fn app_line(app: &App, width: usize, states: usize) -> String {
    let state = format!("{:states$}", app.state.word());
    let state = match app.state {
        AppState::Playing | AppState::Recording => state.green(),
        AppState::Paused | AppState::Silent => state.dimmed(),
    };
    format!(
        "  {:width$}  {}  {}  {state}  {}",
        app.shown(),
        level(app.volume),
        muted(app.muted),
        app.device.as_deref().unwrap_or("")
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
