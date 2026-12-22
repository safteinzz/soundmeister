//! Volumes as the percentage a mixer shows, and the `<VOLUME>` argument, which
//! can be a balance too.

use std::str::FromStr;

use pulseaudio::protocol::{ChannelVolume, Volume};

/// The highest percentage a volume is set to. 100 is the sound as its app
/// sends it, and what is above amplifies it.
pub const MAX_PERCENT: u32 = 150;

/// What a balance shows for a channel as loud as the loudest.
const WHOLE: u32 = 100;

/// What the server counts as 100%.
const NORM: u64 = 0x10000;

/// The percentage one channel is at.
pub fn percent_of_one(level: Volume) -> u32 {
    let percent = (u64::from(level.as_u32()) * 100 + NORM / 2) / NORM;
    u32::try_from(percent).unwrap_or(u32::MAX)
}

/// The percentage of the loudest channel, which is what one slider for the
/// whole stream shows.
pub fn percent_of(channels: &ChannelVolume) -> u32 {
    channels
        .channels()
        .iter()
        .map(|level| percent_of_one(*level))
        .max()
        .unwrap_or(0)
}

/// The level of the loudest channel.
pub fn loudest(channels: &ChannelVolume) -> Volume {
    channels
        .channels()
        .iter()
        .copied()
        .max_by_key(Volume::as_u32)
        .unwrap_or(Volume::MUTED)
}

/// `percent` as the server counts a level.
pub fn level_of(percent: u32) -> Volume {
    let raw = (u64::from(percent) * NORM + 50) / 100;
    Volume::from_u32_clamped(u32::try_from(raw).unwrap_or(u32::MAX))
}

/// `percent` on each of `count` channels.
pub fn channels_at(percent: u32, count: usize) -> ChannelVolume {
    let mut channels = ChannelVolume::empty();
    for _ in 0..count.max(1) {
        channels.push(level_of(percent));
    }
    channels
}

/// The linear gain a percentage stands for: its cube.
pub fn gain_of(percent: u32) -> f64 {
    (f64::from(percent) / 100.0).powi(3)
}

/// The percentage a linear gain shows as. The percentage is the cube root of
/// the gain, so half the slider is an eighth of the gain.
pub fn percent_of_gain(gain: f64) -> u32 {
    let percent = (gain.max(0.0).cbrt() * 100.0).round();
    if percent.is_finite() && percent < f64::from(u32::MAX) {
        // The checks above leave a whole number that `u32` holds.
        percent as u32
    } else {
        0
    }
}

/// A level to go to, or a step from the current one.
#[derive(Clone, Copy, Debug)]
pub enum Change {
    To(u32),
    By(i64),
}

impl Change {
    /// The level this change leaves a volume that is at `current`.
    pub fn from(self, current: u32) -> u32 {
        match self {
            Change::To(percent) => percent,
            Change::By(step) => {
                // A volume another program put above the top is not pulled down by a step up.
                let top = i64::from(MAX_PERCENT.max(current));
                let level = (i64::from(current) + step).clamp(0, top);
                u32::try_from(level).unwrap_or(MAX_PERCENT)
            }
        }
    }
}

/// A `<VOLUME>` argument.
#[derive(Clone, Debug)]
pub enum Changes {
    /// One change for the whole of a thing, or one for the volume of each of
    /// its channels with a comma between them.
    Volume(Vec<Change>),
    /// How loud each channel is next to the others, with a colon between them.
    Balance(Vec<Change>),
}

/// The channels of a balance, each a number up to that of a channel as loud as the loudest.
fn balance(text: &str) -> Result<Changes, String> {
    text.split(':')
        .map(|part| match part.parse() {
            Ok(Change::To(share)) if share > WHOLE => Err(()),
            Ok(change) => Ok(change),
            Err(_) => Err(()),
        })
        .collect::<Result<Vec<Change>, ()>>()
        .map(Changes::Balance)
        .map_err(|()| {
            format!(
                "`{text}` is not a balance: write a number from 0 to {WHOLE} for each channel, as `90:100`"
            )
        })
}

impl FromStr for Changes {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        if text.contains(':') {
            return balance(text);
        }
        let parts: Vec<&str> = text.split(',').collect();
        if parts.len() > 1 && parts.iter().any(|part| part.is_empty()) {
            return Err(format!(
                "`{text}` leaves a channel without a volume: write one for each, as `54,60`"
            ));
        }
        parts
            .into_iter()
            .map(Change::from_str)
            .collect::<Result<Vec<Change>, String>>()
            .map(Changes::Volume)
    }
}

impl FromStr for Change {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || format!("`{text}` is not a volume: write `30`, `30%`, `+5` or `-5`");
        let digits = text.strip_suffix('%').unwrap_or(text);
        let (sign, digits) = match digits.as_bytes().first() {
            Some(b'+') => (Some(1), &digits[1..]),
            Some(b'-') => (Some(-1), &digits[1..]),
            _ => (None, digits),
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(wrong());
        }
        let amount: u32 = digits.parse().map_err(|_| wrong())?;
        match sign {
            Some(sign) => Ok(Change::By(sign * i64::from(amount))),
            None if amount <= MAX_PERCENT => Ok(Change::To(amount)),
            None => Err(format!(
                "a volume goes from 0 to {MAX_PERCENT}, and `{text}` is above that"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The level `text` leaves a volume that is at `current`, `None` when it is refused.
    fn after(text: &str, current: u32) -> Option<u32> {
        let change: Change = text.parse().ok()?;
        Some(change.from(current))
    }

    /// The level `text` leaves each channel of a thing that has them all at
    /// `current`, `None` when it is refused.
    fn each_after(text: &str, current: u32) -> Option<Vec<u32>> {
        let Changes::Volume(changes) = text.parse().ok()? else {
            return None;
        };
        Some(changes.iter().map(|change| change.from(current)).collect())
    }

    #[test]
    fn a_plain_number_is_the_level_to_go_to_with_or_without_a_percent_sign() {
        assert_eq!(after("30", 80), Some(30));
        assert_eq!(after("30%", 80), Some(30));
        assert_eq!(after("0", 80), Some(0));
        assert_eq!(after(&MAX_PERCENT.to_string(), 80), Some(MAX_PERCENT));
    }

    #[test]
    fn a_signed_number_is_a_step_from_where_the_volume_is() {
        assert_eq!(after("+5", 80), Some(85));
        assert_eq!(after("-5", 80), Some(75));
        assert_eq!(after("+5%", 80), Some(85));
        assert_eq!(after("+0", 80), Some(80));
    }

    #[test]
    fn a_step_stops_at_silence_and_at_the_top() {
        assert_eq!(after("-50", 20), Some(0));
        assert_eq!(after("+50", MAX_PERCENT - 10), Some(MAX_PERCENT));
        assert_eq!(after("-4294967295", 80), Some(0));
        assert_eq!(after("+4294967295", 80), Some(MAX_PERCENT));
    }

    #[test]
    fn a_step_never_pulls_down_a_volume_another_program_put_above_the_top() {
        let above = MAX_PERCENT + 30;
        assert_eq!(after("+5", above), Some(above));
        assert_eq!(after("+0", above), Some(above));
        assert_eq!(after("-5", above), Some(above - 5));
    }

    #[test]
    fn a_level_above_the_top_is_refused() {
        let above = MAX_PERCENT + 1;
        assert_eq!(after(&above.to_string(), 80), None);
        assert_eq!(after(&format!("{above}%"), 80), None);
    }

    #[test]
    fn text_that_is_no_volume_is_refused() {
        for text in [
            "", "%", "+", "-", "x", "5x", "5.5", " 5", "5 ", "--5", "+-5", "++5", "-+5", "5%%",
        ] {
            assert_eq!(after(text, 80), None, "`{text}` was taken for a volume");
        }
    }

    #[test]
    fn a_number_too_big_to_hold_is_refused() {
        for text in ["4294967296", "+4294967296", "-99999999999999999999"] {
            assert_eq!(after(text, 80), None, "`{text}` was taken for a volume");
        }
    }

    #[test]
    fn one_volume_is_one_change_for_the_whole_thing() {
        assert_eq!(each_after("30", 80), Some(vec![30]));
        assert_eq!(each_after("-5", 80), Some(vec![75]));
    }

    #[test]
    fn commas_give_each_channel_its_own_change_in_the_order_written() {
        assert_eq!(each_after("54,60", 80), Some(vec![54, 60]));
        assert_eq!(each_after("54,+0", 80), Some(vec![54, 80]));
        assert_eq!(each_after("-5%,+0,100,+5", 80), Some(vec![75, 80, 100, 85]));
    }

    #[test]
    fn a_channel_left_without_a_volume_is_refused() {
        for text in ["54,", ",54", "54,,60", ","] {
            assert_eq!(
                each_after(text, 80),
                None,
                "`{text}` was taken for a volume"
            );
        }
    }

    #[test]
    fn one_bad_volume_refuses_the_whole_argument() {
        let above = format!("54,{}", MAX_PERCENT + 1);
        for text in ["54,x", "x,54", "54, 60", above.as_str()] {
            assert_eq!(
                each_after(text, 80),
                None,
                "`{text}` was taken for a volume"
            );
        }
    }

    #[test]
    fn every_percentage_a_volume_is_set_to_reads_back_as_itself() {
        for percent in 0..=MAX_PERCENT {
            assert_eq!(percent_of_one(level_of(percent)), percent);
        }
    }

    #[test]
    fn the_volume_of_a_thing_is_that_of_its_loudest_channel() {
        let mut channels = ChannelVolume::empty();
        for percent in [30, 60, 45] {
            channels.push(level_of(percent));
        }
        assert_eq!(percent_of(&channels), 60);
        assert_eq!(percent_of_one(loudest(&channels)), 60);
    }

    #[test]
    fn a_stored_gain_shows_as_its_cube_root() {
        assert_eq!(percent_of_gain(0.125), 50);
        for percent in 0..=MAX_PERCENT {
            assert_eq!(percent_of_gain(gain_of(percent)), percent);
        }
    }
}
