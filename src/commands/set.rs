//! `soundmeister set`: the volume of one app, recorder, output or input.

use anyhow::{Result, anyhow, bail};
use pulseaudio::protocol::ChannelVolume;

use crate::balance::{self, Balance};
use crate::mixer::{self, App, Device, Kind, Mixer, Target};
use crate::pulse::Conn;
use crate::silent::{self, Edit};
use crate::volume::{self, Change, Changes};

/// What a stream starts at when WirePlumber stored no volume for it, unless
/// its `node.stream.default-playback-volume` setting, or the
/// `node.stream.default-capture-volume` one for a stream that records, says otherwise.
const UNSTORED: u32 = 100;

/// Sets the volume of `target`, or for a device that of each channel or its balance.
pub fn run(target: &str, changes: &Changes, dry_run: bool) -> Result<()> {
    let mut conn = Conn::open()?;
    if !dry_run {
        balance::note(&mut conn);
    }
    let mixer = Mixer::read(&mut conn)?;
    match (mixer.find(target)?, changes) {
        (Target::Device(device), Changes::Balance(shares)) => {
            balanced(&mut conn, device, shares, dry_run)
        }
        (Target::Device(device), Changes::Volume(volumes)) => match volumes.as_slice() {
            [change] => whole(&mut conn, device, *change, dry_run),
            volumes => each(&mut conn, device, volumes, dry_run),
        },
        (Target::App(app), changes) => {
            let what = match changes {
                Changes::Volume(volumes) => match volumes.as_slice() {
                    [change] => return of_app(&mut conn, app, *change, dry_run),
                    _ => "one volume for each channel",
                },
                Changes::Balance(_) => "a balance",
            };
            bail!(
                "`{}` is {}, and {what} is for an output or an input",
                app.shown(),
                Target::App(app).kind()
            )
        }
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
    if let Some(balance) = &device.balance {
        let balance = balance::line(names(device), &device.now, balance);
        say!("{}  {old}% → {new}%  {balance}", device.label);
    } else {
        say!("{}  {old}% → {new}%", device.label);
    }
    Ok(())
}

/// Errs unless `given` numbers are one for each channel of `device`.
fn counted(device: &Device, given: usize, example: &str) -> Result<()> {
    let count = device.levels.channels().len();
    if given == count {
        return Ok(());
    }
    let (channels, give) = match count {
        1 => ("channel", "give it one volume".to_string()),
        _ => (
            "channels",
            format!("give one volume for all of them, or a number for each as `{example}`"),
        ),
    };
    bail!(
        "`{}` has {count} {channels} ({}), and {given} numbers were given: {give}",
        device.label,
        names(device).collect::<Vec<_>>().join(", ")
    )
}

/// Sends `levels` to `device`, and keeps the `balance` they are in.
fn send_and_keep(
    conn: &mut Conn,
    device: &Device,
    levels: ChannelVolume,
    balance: Option<Balance>,
) -> Result<()> {
    send(conn, device, levels)?;
    let kept = balance.filter(|balance| !balance.is_level());
    balance::keep(device.kind, &device.route, kept).map_err(|error| {
        anyhow!(
            "`{}` is set, and its balance could not be kept: {error}",
            device.label
        )
    })
}

/// Sets how loud each channel of `device` is next to the others. The volume,
/// which is that of the loudest, stays.
fn balanced(conn: &mut Conn, device: &Device, shares: &[Change], dry_run: bool) -> Result<()> {
    let percent = level(device)?;
    counted(device, shares.len(), "90:100")?;
    // Before anything is set: a balance that cannot be kept is gone at the next volume.
    balance::keepable()?;
    let Some(new) = device.now.changed(shares) else {
        bail!(
            "that leaves no channel of `{}` to hear: give one a number above 0, or `mute` it",
            device.label
        );
    };
    if !dry_run {
        let levels = new.at(volume::loudest(&device.levels));
        send_and_keep(conn, device, levels, Some(new.clone()))?;
    }
    say!(
        "{}  {percent}%  {}",
        device.label,
        balance::line(names(device), &device.now, &new)
    );
    Ok(())
}

/// Sets each channel of `device` by its own change, and keeps the balance that leaves.
fn each(conn: &mut Conn, device: &Device, changes: &[Change], dry_run: bool) -> Result<()> {
    level(device)?;
    counted(device, changes.len(), "54,60")?;
    let old = device.levels.channels();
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
        send_and_keep(conn, device, levels, Balance::of(&levels))?;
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
                silent::change(app, identity, edit)?;
            }
            say!(
                "{}  {old}% → {new}%  silent, so it starts there when it {}{}",
                app.shown(),
                app.verb(),
                app.lasting()
            );
        }
        _ => {
            if !dry_run {
                for stream in &app.streams {
                    let levels = balance::moved(&stream.levels, new);
                    conn.set_stream_volume(app.kind, stream.index, levels)?;
                }
            }
            say!("{}  {old}% → {new}%", app.shown());
        }
    }
    Ok(())
}
