//! `soundmeister move`: an app's streams to another output, or a recorder's to another input.

use anyhow::{Result, bail};

use crate::mixer::Mixer;
use crate::pulse::Conn;

pub fn run(app: &str, device: &str, dry_run: bool) -> Result<()> {
    let mut conn = Conn::open()?;
    let mixer = Mixer::read(&mut conn)?;
    let app = mixer.app(app)?;
    let device = mixer.device(device, Some(app.kind))?;
    if app.streams.is_empty() {
        bail!(
            "`{}` is silent, and can be moved only while it has a stream open",
            app.shown()
        );
    }
    if !device.connected {
        bail!(
            "`{}` is not connected, so nothing can move to it",
            device.label
        );
    }
    // The default of a stream that records an output is that output, so `in` would change nothing.
    let movable: Vec<_> = app.streams.iter().filter(|s| !s.of_output).collect();
    if movable.is_empty() {
        bail!(
            "`{}` records what an output plays, so there is no input to move it to",
            app.shown()
        );
    }
    if !dry_run {
        for stream in movable {
            conn.move_stream(app.kind, stream.index, &device.name)?;
        }
    }
    say!("{}  → {}", app.shown(), device.label);
    Ok(())
}
