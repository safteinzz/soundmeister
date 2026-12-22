//! The balance of an output or input: how loud each of its channels is next
//! to the loudest.
//!
//! The sound server only has the level of each channel. A program that puts
//! them all at one level, or a volume that passes through zero, leaves nothing
//! to tell the balance from, so the balance of each device is kept in
//! `balance.toml` and put back from there. A device keeps one for each of its
//! ports, as WirePlumber keeps a volume for each: the speakers and the
//! headphones of one sound card are one device.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use pulseaudio::protocol::{ChannelVolume, Volume};
use serde::{Deserialize, Serialize};

use crate::files;
use crate::mixer::{self, Kind, Node};
use crate::pulse::Conn;
use crate::volume::{self, Change};

/// The share of a channel that is as loud as the loudest.
const WHOLE: u32 = 1000;

/// How far a level may be from the one a balance gives it and still be in
/// that balance: the server keeps a level as a gain, and can read it back one off.
const SLACK: u32 = 2;

/// The percentage the loudest channel has to show before the levels tell a
/// balance: lower down they are mostly rounding.
const TELLING: u32 = 1;

/// How loud each channel is next to the loudest, in thousandths of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Balance(Vec<u32>);

impl Balance {
    /// The balance `levels` are in, `None` when every channel is silent.
    pub fn of(levels: &ChannelVolume) -> Option<Self> {
        let top = u64::from(volume::loudest(levels).as_u32());
        if top == 0 {
            return None;
        }
        let share = |level: &Volume| (u64::from(level.as_u32()) * u64::from(WHOLE) + top / 2) / top;
        Some(Balance(
            levels
                .channels()
                .iter()
                .map(|level| u32::try_from(share(level)).unwrap_or(WHOLE))
                .collect(),
        ))
    }

    /// The balance channels with these linear `gains` are in, `None` when
    /// every one is silent. A level is the cube root of its gain.
    pub fn of_gains(gains: &[f64]) -> Option<Self> {
        let top = gains.iter().copied().reduce(f64::max)?;
        if !top.is_finite() || top <= 0.0 {
            return None;
        }
        let share = |gain: f64| {
            let share = ((gain.max(0.0) / top).cbrt() * f64::from(WHOLE)).round();
            // A share of the loudest lies between nothing and the whole.
            share.clamp(0.0, f64::from(WHOLE)) as u32
        };
        Some(Balance(gains.iter().map(|gain| share(*gain)).collect()))
    }

    /// The balance of `channels` that are all at one level.
    pub fn level(channels: usize) -> Self {
        Balance(vec![WHOLE; channels])
    }

    /// How loud each channel is next to the loudest, which shows as 100.
    pub fn percents(&self) -> Vec<u32> {
        self.0
            .iter()
            .map(|share| (share * 100 + WHOLE / 2) / WHOLE)
            .collect()
    }

    /// The balance that `changes` to what each channel shows leave. Only how
    /// the channels compare counts, so the loudest is the whole again. `None`
    /// when they leave no channel to hear.
    pub fn changed(&self, changes: &[Change]) -> Option<Self> {
        let wanted: Vec<u32> = self
            .0
            .iter()
            .zip(self.percents())
            .zip(changes)
            .map(|((share, shown), change)| {
                let new = change.from(shown);
                // What shows only rounds a share, so a channel left where it shows keeps the share it has.
                if new == shown {
                    *share
                } else {
                    new * WHOLE / 100
                }
            })
            .collect();
        let top = wanted.iter().copied().max().filter(|top| *top > 0)?;
        Some(Balance(
            wanted
                .iter()
                .map(|share| (share * WHOLE + top / 2) / top)
                .collect(),
        ))
    }

    /// Whether every channel is as loud as the loudest.
    pub fn is_level(&self) -> bool {
        self.0.iter().all(|share| *share == WHOLE)
    }

    /// The level of each channel when the loudest is at `top`.
    pub fn at(&self, top: Volume) -> ChannelVolume {
        let mut levels = ChannelVolume::empty();
        for share in &self.0 {
            let level = (u64::from(top.as_u32()) * u64::from(*share) + u64::from(WHOLE) / 2)
                / u64::from(WHOLE);
            levels.push(Volume::from_u32_clamped(
                u32::try_from(level).unwrap_or(u32::MAX),
            ));
        }
        levels
    }

    /// Whether this is a balance a device with this many `channels` can be
    /// in: a share for each, none above the whole, the loudest at it, and not
    /// all of them. A file changed by hand may hold anything.
    pub fn fits(&self, channels: usize) -> bool {
        self.0.len() == channels
            && self.0.iter().all(|share| *share <= WHOLE)
            && self.0.contains(&WHOLE)
            && !self.is_level()
    }

    /// Whether `levels` are in this balance.
    fn holds(&self, levels: &ChannelVolume) -> bool {
        let given = self.at(volume::loudest(levels));
        given.channels().len() == levels.channels().len()
            && given
                .channels()
                .iter()
                .zip(levels.channels())
                .all(|(given, level)| given.as_u32().abs_diff(level.as_u32()) <= SLACK)
    }
}

/// `levels` moved so that the loudest is at `percent`, each channel keeping
/// its share of it where the levels tell a balance.
pub fn moved(levels: &ChannelVolume, percent: u32) -> ChannelVolume {
    match read(None, levels).balance {
        Some(balance) => balance.at(volume::level_of(percent)),
        None => volume::channels_at(percent, levels.channels().len()),
    }
}

/// The balance a device goes from and to, or the one it stays in: `balance 90:100`
/// for two channels, and each by its name where there are more. The word is there
/// because the numbers stand next to a volume.
pub fn line<'a>(names: impl IntoIterator<Item = &'a str>, old: &Balance, new: &Balance) -> String {
    let (old, new) = (old.percents(), new.percents());
    let step = |old: String, new: String| {
        if old == new {
            new
        } else {
            format!("{old} → {new}")
        }
    };
    if new.len() <= 2 {
        let written = |shares: &[u32]| {
            let shares: Vec<String> = shares.iter().map(u32::to_string).collect();
            shares.join(":")
        };
        return format!("balance {}", step(written(&old), written(&new)));
    }
    let parts: Vec<String> = names
        .into_iter()
        .zip(old.iter().zip(&new))
        .map(|(name, (old, new))| format!("{name} {}", step(old.to_string(), new.to_string())))
        .collect();
    format!("balance {}", parts.join(" · "))
}

/// What the levels of a device say, next to the balance kept for it.
pub struct Reading {
    /// The balance to move the device in: the one its levels are in, or the
    /// one kept where they tell none. `None` is every channel at one level.
    pub balance: Option<Balance>,
    /// Whether every channel is at one level while a balance is kept, which
    /// is then the one to put back.
    pub levelled: bool,
    /// Whether `balance` is one the levels tell and not the one kept.
    pub new: bool,
}

impl Reading {
    /// The balance the `channels` are in now, which while `levelled` is not the one kept.
    pub fn now(&self, channels: usize) -> Balance {
        match &self.balance {
            Some(balance) if !self.levelled => balance.clone(),
            _ => Balance::level(channels),
        }
    }
}

/// Reads `levels` next to the balance `kept` for the device they are the levels of.
pub fn read(kept: Option<&Balance>, levels: &ChannelVolume) -> Reading {
    let told = Balance::of(levels).filter(|balance| !balance.is_level());
    let quiet = volume::percent_of(levels) < TELLING;
    match (kept, told) {
        // Silent levels are in every balance, and quiet ones tell no other.
        (Some(kept), told) if kept.holds(levels) || (quiet && told.is_some()) => Reading {
            balance: Some(kept.clone()),
            levelled: false,
            new: false,
        },
        (Some(kept), None) => Reading {
            balance: Some(kept.clone()),
            levelled: true,
            new: false,
        },
        // With nothing kept either, levels that quiet are taken for level.
        (None, Some(_)) if quiet => Reading {
            balance: None,
            levelled: false,
            new: false,
        },
        (_, Some(told)) => Reading {
            balance: Some(told),
            levelled: false,
            new: true,
        },
        (None, None) => Reading {
            balance: None,
            levelled: false,
            new: false,
        },
    }
}

/// What a device's balance is kept under: its node name, and the port in use
/// when it has ports.
pub fn key(name: &str, port: Option<&str>) -> String {
    match port {
        Some(port) => format!("{name}:{port}"),
        None => name.to_string(),
    }
}

/// The balances kept, each under the key of its device.
#[derive(Default, Serialize, Deserialize)]
pub struct Kept {
    #[serde(default)]
    outputs: BTreeMap<String, Balance>,
    #[serde(default)]
    inputs: BTreeMap<String, Balance>,
}

impl Kept {
    /// What is kept so far, nothing when there is no file yet. A file that is
    /// there and cannot be read is an error, never taken for an empty one:
    /// what is written back from that has lost every balance the file held.
    pub fn load() -> Result<Self> {
        let path =
            path().ok_or_else(|| anyhow!("no home folder to keep a balance in: set `HOME`"))?;
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|e| {
                let said: Vec<String> = e.to_string().lines().take(5).map(String::from).collect();
                anyhow!(
                    "`{}` is not a balance file this can read, fix or delete it:\n{}",
                    path.display(),
                    said.join("\n")
                )
            }),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Kept::default()),
            Err(_) => bail!("`{}` cannot be read: check its permissions", path.display()),
        }
    }

    /// What the levels of `node` say, next to the balance kept for it.
    pub fn read(&self, node: &Node) -> Reading {
        let kept = self
            .devices(node.kind)
            .get(&node.route)
            .filter(|balance| balance.fits(node.levels.channels().len()));
        read(kept, &node.levels)
    }

    fn devices(&self, kind: Kind) -> &BTreeMap<String, Balance> {
        match kind {
            Kind::Output => &self.outputs,
            Kind::Input => &self.inputs,
        }
    }

    fn devices_mut(&mut self, kind: Kind) -> &mut BTreeMap<String, Balance> {
        match kind {
            Kind::Output => &mut self.outputs,
            Kind::Input => &mut self.inputs,
        }
    }
}

/// Keeps the balance of every device whose levels tell one that is not the
/// one kept. The levels are read here, while the file is held: a reading made
/// earlier can be older than a balance a `set` has kept since. On this path
/// keeping is a convenience, so failing at it is no error.
pub fn note(conn: &mut Conn) {
    let _ = rewrite(|kept| {
        for node in mixer::nodes(conn).unwrap_or_default() {
            let reading = kept.read(&node);
            if let (true, false, Some(balance)) = (reading.new, node.monitor, reading.balance) {
                kept.devices_mut(node.kind).insert(node.route, balance);
            }
        }
    });
}

/// Errs when no balance could be kept, because `balance.toml` cannot be read.
pub fn keepable() -> Result<()> {
    Kept::load().map(|_| ())
}

/// Keeps `balance` for the device kept under `route`, or nothing for it when
/// there is none to keep.
pub fn keep(kind: Kind, route: &str, balance: Option<Balance>) -> Result<()> {
    rewrite(|kept| {
        let devices = kept.devices_mut(kind);
        match balance {
            Some(balance) => {
                devices.insert(route.to_string(), balance);
            }
            None => {
                devices.remove(route);
            }
        }
    })
}

/// Changes the balances kept, and writes them back when `change` changed any.
/// One program does this at a time: two would each write back what the other
/// had just changed.
fn rewrite(change: impl FnOnce(&mut Kept)) -> Result<()> {
    let path = path().ok_or_else(|| anyhow!("no home folder to keep a balance in: set `HOME`"))?;
    let unwritable = || {
        anyhow!(
            "`{}` cannot be written: check the folder's permissions",
            path.display()
        )
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|_| unwritable())?;
    }
    // Held until `held` goes, which is when this returns.
    let held = File::create(path.with_extension("lock")).map_err(|_| unwritable())?;
    held.lock().map_err(|_| unwritable())?;

    let mut kept = Kept::load()?;
    let before = toml::to_string(&kept).map_err(|_| unwritable())?;
    change(&mut kept);
    let after = toml::to_string(&kept).map_err(|_| unwritable())?;
    if after != before {
        files::write_whole(&path, &after).map_err(|_| unwritable())?;
    }
    Ok(())
}

fn path() -> Option<PathBuf> {
    Some(
        dirs::state_dir()?
            .join(env!("CARGO_PKG_NAME"))
            .join("balance.toml"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::volume::Changes;

    /// Channels at these percentages.
    fn levels(percents: &[u32]) -> ChannelVolume {
        let mut levels = ChannelVolume::empty();
        for percent in percents {
            levels.push(volume::level_of(*percent));
        }
        levels
    }

    /// The percentage each channel shows.
    fn shown(levels: &ChannelVolume) -> Vec<u32> {
        levels
            .channels()
            .iter()
            .map(|level| volume::percent_of_one(*level))
            .collect()
    }

    /// The balance of a left channel at 54% beside a right one at 60%.
    fn kept() -> Balance {
        Balance::of(&levels(&[54, 60])).expect("uneven channels are in a balance")
    }

    #[test]
    fn one_volume_moves_each_channel_by_its_share_of_the_loudest() {
        assert_eq!(shown(&moved(&levels(&[30, 60]), 80)), [40, 80]);
        assert_eq!(shown(&moved(&levels(&[90, 45, 90]), 30)), [30, 15, 30]);
        assert_eq!(shown(&moved(&levels(&[50, 50]), 20)), [20, 20]);
    }

    #[test]
    fn a_balance_is_how_the_channels_compare_with_the_loudest_at_100() {
        // What a device whose channels are level shows once it is set to `text`.
        let set = |text: &str| {
            let changes = match text.parse() {
                Ok(Changes::Balance(changes)) => changes,
                other => panic!("`{text}` is read as {other:?}"),
            };
            let new = Balance::level(changes.len()).changed(&changes);
            new.map(|balance| balance.percents())
        };
        assert_eq!(set("90:100"), Some(vec![90, 100]));
        assert_eq!(set("45:50"), Some(vec![90, 100]));
        assert_eq!(set("90:45"), Some(vec![100, 50]));
        assert_eq!(
            set("50:50:50:50:25:10"),
            Some(vec![100, 100, 100, 100, 50, 20])
        );
        assert_eq!(
            set("0:0"),
            None,
            "a balance with no channel to hear was taken"
        );
    }

    #[test]
    fn channels_that_are_all_silent_come_up_at_one_level() {
        assert_eq!(shown(&moved(&levels(&[0, 0]), 50)), [50, 50]);
    }

    #[test]
    fn levels_in_the_kept_balance_keep_it_at_every_volume() {
        let kept = kept();
        for percent in 1..=volume::MAX_PERCENT {
            let reading = read(Some(&kept), &kept.at(volume::level_of(percent)));
            assert_eq!(reading.balance.as_ref(), Some(&kept), "at {percent}%");
            assert!(!reading.levelled, "taken for levelled at {percent}%");
            assert!(!reading.new, "taken for a new balance at {percent}%");
        }
    }

    #[test]
    fn a_level_the_server_reads_back_one_off_never_shifts_the_kept_balance() {
        let kept = kept();
        // Low down, where one step of a level is thousandths of the balance.
        let exact = kept.at(volume::level_of(1));
        let [quieter, loudest] = exact.channels() else {
            panic!("a balance of two channels gave {exact:?}");
        };
        for read_back in [quieter.as_u32() - 1, quieter.as_u32() + 1] {
            let mut off = ChannelVolume::empty();
            off.push(Volume::from_u32_clamped(read_back));
            off.push(*loudest);
            let reading = read(Some(&kept), &off);
            assert_eq!(
                reading.balance.as_ref(),
                Some(&kept),
                "the quieter channel read back as {read_back}"
            );
            assert!(
                !reading.new,
                "{read_back} for {} was taken for a new balance",
                quieter.as_u32()
            );
        }
    }

    #[test]
    fn one_level_on_every_channel_is_levelled_and_never_a_new_balance() {
        let kept = kept();
        let reading = read(Some(&kept), &levels(&[70, 70]));
        assert!(reading.levelled);
        assert!(!reading.new, "level channels replaced the kept balance");
        assert_eq!(
            reading.balance,
            Some(kept),
            "the kept balance is the one to put back"
        );
    }

    #[test]
    fn a_volume_through_zero_comes_back_in_the_kept_balance() {
        let kept = kept();
        let reading = read(Some(&kept), &levels(&[0, 0]));
        assert!(
            !reading.levelled,
            "silence was taken for another program's levelling"
        );
        assert!(!reading.new, "silence replaced the kept balance");
        let back = reading
            .balance
            .expect("the kept balance holds through silence")
            .at(volume::level_of(60));
        assert_eq!(shown(&back), [54, 60]);
    }

    #[test]
    fn another_balance_on_the_channels_is_the_new_one_to_keep() {
        let kept = kept();
        let set_elsewhere = levels(&[80, 40]);
        let reading = read(Some(&kept), &set_elsewhere);
        assert!(reading.new);
        assert!(!reading.levelled);
        assert_eq!(reading.balance, Balance::of(&set_elsewhere));
    }

    #[test]
    fn uneven_channels_with_nothing_kept_are_a_balance_to_keep() {
        let uneven = levels(&[30, 60]);
        let reading = read(None, &uneven);
        assert!(reading.new);
        assert!(!reading.levelled);
        assert_eq!(reading.balance, Balance::of(&uneven));
    }

    #[test]
    fn level_channels_with_nothing_kept_have_no_balance() {
        let reading = read(None, &levels(&[50, 50]));
        assert_eq!(reading.balance, None);
        assert!(
            !reading.levelled,
            "nothing is kept, so nothing was levelled"
        );
        assert!(!reading.new);
    }

    #[test]
    fn channels_too_quiet_to_tell_a_balance_are_never_one_to_keep() {
        // Both show 0%, and the left one is twice the right.
        let mut quiet = ChannelVolume::empty();
        quiet.push(Volume::from_u32_clamped(300));
        quiet.push(Volume::from_u32_clamped(150));

        let kept = kept();
        let beside_kept = read(Some(&kept), &quiet);
        assert!(!beside_kept.new);
        assert!(!beside_kept.levelled);
        assert_eq!(beside_kept.balance, Some(kept));

        assert!(
            !read(None, &quiet).new,
            "rounding was taken for a balance to keep"
        );
    }

    #[test]
    fn only_a_balance_a_device_can_be_in_fits_it() {
        let fits = |shares: &[u32], channels: usize| Balance(shares.to_vec()).fits(channels);
        assert!(fits(&[900, WHOLE], 2));
        assert!(fits(&[WHOLE, 250, WHOLE, 0], 4));
        assert!(!fits(&[900, WHOLE], 6), "two shares for six channels");
        assert!(!fits(&[900, WHOLE, WHOLE], 2), "one share too many");
        assert!(!fits(&[WHOLE, WHOLE + 500], 2), "a share above the whole");
        assert!(!fits(&[900, 950], 2), "no channel is the loudest");
        assert!(!fits(&[WHOLE, WHOLE], 2), "level channels are no balance");
        assert!(!fits(&[], 0));
    }

    #[test]
    fn stored_gains_are_in_the_balance_of_their_cube_roots() {
        // Gains of 40% and 80%.
        let balance = Balance::of_gains(&[0.064, 0.512]).expect("uneven gains are in a balance");
        assert_eq!(shown(&balance.at(volume::level_of(80))), [40, 80]);
        assert_eq!(Balance::of_gains(&[0.0, 0.0]), None);
        assert_eq!(Balance::of_gains(&[]), None);
    }

    #[test]
    fn levels_too_quiet_to_tell_a_balance_move_as_level_when_none_is_kept() {
        // Both show 0%, and the left one is twice the right.
        let mut quiet = ChannelVolume::empty();
        quiet.push(Volume::from_u32_clamped(300));
        quiet.push(Volume::from_u32_clamped(150));

        assert_eq!(
            read(None, &quiet).balance,
            None,
            "rounding was taken for a balance to move in"
        );
        assert_eq!(shown(&moved(&quiet, 50)), [50, 50]);
    }
}
