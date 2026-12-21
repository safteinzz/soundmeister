//! `soundmeister move`: an app's streams to another output.

use anyhow::{Result, bail};

use crate::mixer::{Kind, Mixer};
use crate::pulse::Conn;

pub fn run(app: &str, output: &str, dry_run: bool) -> Result<()> {
    let mut conn = Conn::open()?;
    let mixer = Mixer::read(&mut conn)?;
    let app = mixer.app(app)?;
    let output = mixer.device(output, Some(Kind::Output))?;
    if app.streams.is_empty() {
        bail!(
            "`{}` is silent, and an app can be moved only while it has a stream open",
            app.name
        );
    }
    if !output.connected {
        bail!(
            "`{}` is not connected, so nothing can move to it",
            output.label
        );
    }
    if !dry_run {
        for stream in &app.streams {
            conn.move_sink_input(stream.index, &output.name)?;
        }
    }
    say!("{}  → {}", app.name, output.label);
    Ok(())
}
