//! `soundmeister set`: the volume of one app, output or input.

use anyhow::{Result, anyhow, bail};
use pulseaudio::protocol::ChannelVolume;

use crate::balance::{self, Balance};
use crate::mixer::{self, App, Device, Kind, Mixer, Target};
use crate::pulse::Conn;
use crate::silent::{self, Edit};
use crate::volume::{self, Change};

/// What a stream starts at when WirePlumber stored no volume for it, unless
/// its `node.stream.default-playback-volume` setting says otherwise.
const UNSTORED: u32 = 100;

/// Sets `target` by `changes`: one for the whole of it, or one for each channel of a device.
pub fn run(target: &str, changes: &[Change], dry_run: bool) -> Result<()> {
    let mut conn = Conn::open()?;
    if !dry_run {
        balance::note(&mut conn);
    }
    let mixer = Mixer::read(&mut conn)?;
    match (mixer.find(target)?, changes) {
        (Target::Device(device), [change]) => whole(&mut conn, device, *change, dry_run),
        (Target::Device(device), changes) => each(&mut conn, device, changes, dry_run),
        (Target::App(app), [change]) => of_app(&mut conn, app, *change, dry_run),
        (Target::App(app), _) => bail!(
            "`{}` is an app, and one volume for each channel is for an output or an input",
            app.name
        ),
    }
}

/// The level `device` is at, or the error that it is not connected.
fn level(device: &Device) -> Result<u32> {
    match device.volume {
        Some(level) => Ok(level),
        None => bail!(
            "`{}` is not connected, so it has no volume to set",
            device.label
        ),
    }
}

fn names(device: &Device) -> impl Iterator<Item = &str> {
    device.channels.iter().map(|channel| channel.name.as_str())
}

fn send(conn: &mut Conn, device: &Device, levels: ChannelVolume) -> Result<()> {
    match device.kind {
        Kind::Output => conn.set_sink_volume(device.index, levels),
        Kind::Input => conn.set_source_volume(device.index, levels),
    }
}

/// Moves every channel of `device` together, each keeping its share of the loudest.
fn whole(conn: &mut Conn, device: &Device, change: Change, dry_run: bool) -> Result<()> {
    let old = level(device)?;
    let new = change.from(old);
    let levels = device.at(new);
    if !dry_run {
        send(conn, device, levels)?;
    }
    if device.balance.is_some() {
        let channels = mixer::channels_line(names(device), &device.levels, &levels);
        say!("{}  {old}% → {new}%  {channels}", device.label);
    } else {
        say!("{}  {old}% → {new}%", device.label);
    }
    Ok(())
}

/// Sets each channel of `device` by its own change, and keeps the balance that leaves.
fn each(conn: &mut Conn, device: &Device, changes: &[Change], dry_run: bool) -> Result<()> {
    level(device)?;
    let old = device.levels.channels();
    if changes.len() != old.len() {
        let (channels, give) = match old.len() {
            1 => ("channel", "give it one"),
            _ => (
                "channels",
                "give one for all of them, or one for each as `54,60`",
            ),
        };
        bail!(
            "`{}` has {} {channels} ({}), and {} volumes were given: {give}",
            device.label,
            old.len(),
            names(device).collect::<Vec<_>>().join(", "),
            changes.len()
        );
    }
    // Before anything is set: a balance that cannot be kept is gone at the next volume.
    balance::keepable()?;
    let mut levels = ChannelVolume::empty();
    for (old, change) in old.iter().zip(changes) {
        let shown = volume::percent_of_one(*old);
        let new = change.from(shown);
        // A percentage only rounds a level, so a channel left where it shows keeps the level it has.
        levels.push(if new == shown {
            *old
        } else {
            volume::level_of(new)
        });
    }
    if !dry_run {
        send(conn, device, levels)?;
        let kept = Balance::of(&levels).filter(|balance| !balance.is_level());
        balance::keep(device.kind, &device.route, kept).map_err(|error| {
            anyhow!(
                "`{}` is set, and its balance could not be kept: {error}",
                device.label
            )
        })?;
    }
    say!(
        "{}  {}",
        device.label,
        mixer::channels_line(names(device), &device.levels, &levels)
    );
    Ok(())
}

fn of_app(conn: &mut Conn, app: &App, change: Change, dry_run: bool) -> Result<()> {
    let old = app.volume.unwrap_or(UNSTORED);
    let new = change.from(old);
    match &app.identity {
        Some(identity) if app.streams.is_empty() => {
            if !dry_run && app.volume != Some(new) {
                let edit = Edit {
                    volume: Some(new),
                    mute: None,
                };
                silent::change(
                    identity,
                    app.stored_channels,
                    app.stored_balance.as_ref(),
                    edit,
                )?;
            }
            say!(
                "{}  {old}% → {new}%  silent, so it starts there when it plays",
                app.name
            );
        }
        _ => {
            if !dry_run {
                for stream in &app.streams {
                    conn.set_sink_input_volume(stream.index, balance::moved(&stream.levels, new))?;
                }
            }
            say!("{}  {old}% → {new}%", app.name);
        }
    }
    Ok(())
}
