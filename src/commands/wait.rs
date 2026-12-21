//! `soundmeister wait`: returns when the sound server reports a change.
//!
//! The server reports a volume, a mute, the default in use, and a device or a
//! stream that comes or goes. It reports neither the choice of a device that
//! is not connected nor a change to the presets.

use std::time::Duration;

use anyhow::Result;

use crate::pulse::Conn;

pub fn run(timeout: Option<u64>) -> Result<()> {
    let changed = Conn::open()?.changed(timeout.map(Duration::from_secs))?;
    say!("{}", if changed { "changed" } else { "timeout" });
    Ok(())
}
