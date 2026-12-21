//! `soundmeister default`: which output or input new sound goes to.

use anyhow::Result;

use crate::chosen;
use crate::mixer::{Kind, Mixer};
use crate::pulse::Conn;

pub fn run(device: &str, dry_run: bool) -> Result<()> {
    let mut conn = Conn::open()?;
    let mixer = Mixer::read(&mut conn)?;
    let device = mixer.device(device, None)?;
    choose(
        &mut conn,
        device.kind,
        &device.name,
        &device.label,
        device.connected,
        dry_run,
    )
}

/// Makes the device called `name` the default of its `kind` and prints the
/// line that says so. A device that is not connected is chosen all the same,
/// and takes over when it connects.
pub fn choose(
    conn: &mut Conn,
    kind: Kind,
    name: &str,
    label: &str,
    connected: bool,
    dry_run: bool,
) -> Result<()> {
    if !dry_run {
        match (connected, kind) {
            (true, Kind::Output) => conn.set_default_sink(name)?,
            (true, Kind::Input) => conn.set_default_source(name)?,
            // The sound server only takes a device it has, so the choice is written where WirePlumber keeps it.
            (false, _) => chosen::write(kind, name)?,
        }
    }
    let waiting = if connected {
        ""
    } else {
        "  waiting: not connected, it takes over when it connects"
    };
    say!("{:6}  {label}{waiting}", kind.word());
    Ok(())
}
