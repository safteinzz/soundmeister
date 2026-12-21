//! `soundmeister rebalance`: puts back the balance of each output and input
//! that another program levelled.

use anyhow::Result;

use crate::balance::Kept;
use crate::mixer::{self, Kind};
use crate::pulse::Conn;
use crate::volume;

pub fn run(dry_run: bool) -> Result<()> {
    let mut conn = Conn::open()?;
    let kept = Kept::load()?;
    let mut any = false;
    // Read here and set right away: a level another program moves between the
    // two goes back to the one read.
    for node in mixer::nodes(&mut conn)? {
        let reading = kept.read(&node);
        let (true, false, Some(balance)) = (reading.levelled, node.monitor, reading.balance) else {
            continue;
        };
        let levels = balance.at(volume::loudest(&node.levels));
        if !dry_run {
            match node.kind {
                Kind::Output => conn.set_sink_volume(node.index, levels)?,
                Kind::Input => conn.set_source_volume(node.index, levels)?,
            }
        }
        let names = node.channels.iter().map(String::as_str);
        say!(
            "{}  {}",
            node.label,
            mixer::channels_line(names, &node.levels, &levels)
        );
        any = true;
    }
    if !any {
        say!("no balance to put back");
    }
    Ok(())
}
