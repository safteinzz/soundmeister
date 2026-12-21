//! `soundmeister mute` and `soundmeister unmute`.

use anyhow::{Result, bail};

use crate::mixer::{Kind, Mixer, Target};
use crate::pulse::Conn;
use crate::silent::{self, Edit};

pub fn run(targets: &[String], mute: bool, dry_run: bool) -> Result<()> {
    let mut conn = Conn::open()?;
    let mixer = Mixer::read(&mut conn)?;
    // Every name is looked up before anything changes, so a wrong one changes nothing.
    let found = targets
        .iter()
        .map(|target| mixer.find(target))
        .collect::<Result<Vec<_>>>()?;
    for target in &found {
        if let Target::Device(device) = target
            && !device.connected
        {
            bail!(
                "`{}` is not connected, so it cannot be muted or unmuted",
                device.label
            );
        }
    }

    let word = if mute { "muted" } else { "unmuted" };
    for target in found {
        match target {
            Target::Device(device) => {
                if !dry_run {
                    match device.kind {
                        Kind::Output => conn.set_sink_mute(device.index, mute)?,
                        Kind::Input => conn.set_source_mute(device.index, mute)?,
                    }
                }
                say!("{}  {word}", device.label);
            }
            Target::App(app) => match &app.identity {
                Some(identity) if app.streams.is_empty() => {
                    if !dry_run && app.muted != mute {
                        let edit = Edit {
                            volume: None,
                            mute: Some(mute),
                        };
                        silent::change(
                            identity,
                            app.stored_channels,
                            app.stored_balance.as_ref(),
                            edit,
                        )?;
                    }
                    say!(
                        "{}  {word}  silent, so it starts that way when it plays",
                        app.name
                    );
                }
                _ => {
                    if !dry_run {
                        for stream in &app.streams {
                            conn.set_sink_input_mute(stream.index, mute)?;
                        }
                    }
                    say!("{}  {word}", app.name);
                }
            },
        }
    }
    Ok(())
}
