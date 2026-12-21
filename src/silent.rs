//! Changes the volume WirePlumber keeps for an app that has no stream open.
//!
//! WirePlumber gives a stream its stored volume when the stream appears, and
//! stores again whenever the volume changes while the stream exists. So a
//! stream carrying the app's identity is opened without playing, changed and
//! closed, and WirePlumber does the remembering itself.

use std::fs::File;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use pulseaudio::protocol::stream::StreamFlags;
use pulseaudio::protocol::{ChannelMap, PlaybackStreamParams, SampleFormat, SampleSpec};

use crate::balance::Balance;
use crate::mixer::{OWN_STREAM, printable};
use crate::pulse::{self, Conn};
use crate::stored::{self, Identity};
use crate::volume;

/// WirePlumber hands the stream its stored values a moment after it appears,
/// and they would overwrite a change made before that.
const SETTLE: Duration = Duration::from_millis(250);

/// WirePlumber writes its state a second or two after a change.
const STORE_WAIT: Duration = Duration::from_millis(2500);

/// A change made before the stored values arrived is lost, so it is made again.
const ATTEMPTS: usize = 3;

/// WirePlumber stores a level only when its gain differs from the stored one
/// in the first four decimals, and every level under 5% is zero there. A
/// change between two such levels goes through this one first.
const ASIDE: u32 = 5;

const POLL: Duration = Duration::from_millis(100);

/// What to store for the app, where a `None` leaves that value as it is.
#[derive(Clone, Copy)]
pub struct Edit {
    pub volume: Option<u32>,
    pub mute: Option<bool>,
}

/// Stores `edit` for the app with this `identity`, and returns once
/// WirePlumber's state file shows it. `channels` is how many WirePlumber
/// stored for the app, and `balance` the one they are in, which a new volume keeps.
pub fn change(
    identity: &Identity,
    channels: usize,
    balance: Option<&Balance>,
    edit: Edit,
) -> Result<()> {
    let _alone = alone();
    let channels: u8 = if channels == 1 { 1 } else { 2 };
    let balance = balance.filter(|balance| balance.fits(usize::from(channels)));
    // The client carries the name too, as an app's own streams inherit theirs from it.
    let client = if identity.prop == "application.name" {
        identity.value.as_str()
    } else {
        env!("CARGO_PKG_NAME")
    };
    let mut conn = Conn::open_as(pulse::props(&[("application.name", client)]))?;
    let stream = conn.open_stream(PlaybackStreamParams {
        sample_spec: SampleSpec {
            format: SampleFormat::S16Le,
            channels,
            sample_rate: 48000,
        },
        channel_map: if channels == 1 {
            ChannelMap::mono()
        } else {
            ChannelMap::stereo()
        },
        props: pulse::props(&[
            (identity.prop.as_str(), identity.value.as_str()),
            ("media.name", "a volume change, nothing plays"),
            (OWN_STREAM, "true"),
        ]),
        // Corked, so the stream exists and plays nothing.
        flags: StreamFlags {
            start_corked: true,
            ..Default::default()
        },
        ..Default::default()
    })?;
    sleep(SETTLE);
    if let Some(percent) = edit.volume
        && lost_on_wireplumber(identity, percent)
    {
        let aside = Edit {
            volume: Some(ASIDE),
            mute: None,
        };
        if let Err(error) = store(
            &mut conn,
            stream.stream_index,
            identity,
            usize::from(channels),
            balance,
            aside,
        ) {
            let _ = conn.close_stream(stream.channel);
            return Err(error);
        }
    }
    let outcome = store(
        &mut conn,
        stream.stream_index,
        identity,
        usize::from(channels),
        balance,
        edit,
    );
    // The connection closes right after, which takes the stream with it either way.
    let _ = conn.close_stream(stream.channel);
    outcome
}

fn store(
    conn: &mut Conn,
    index: u32,
    identity: &Identity,
    channels: usize,
    balance: Option<&Balance>,
    edit: Edit,
) -> Result<()> {
    for _ in 0..ATTEMPTS {
        if let Some(percent) = edit.volume {
            let levels = match balance {
                Some(balance) => balance.at(volume::level_of(percent)),
                None => volume::channels_at(percent, channels),
            };
            conn.set_sink_input_volume(index, levels)?;
        }
        if let Some(mute) = edit.mute {
            conn.set_sink_input_mute(index, mute)?;
        }
        let deadline = Instant::now() + STORE_WAIT;
        while Instant::now() < deadline {
            if is_stored(identity, edit) {
                return Ok(());
            }
            sleep(POLL);
        }
    }
    bail!(
        "WirePlumber did not store the change for `{}`: is `wireplumber` running?",
        printable(&identity.value)
    )
}

/// Held for the whole of a silent change, so two never overlap: WirePlumber
/// stores only the later of two values, and the earlier change would wait out
/// its retries for one that never shows. `None` where there is no folder for
/// the lock, which is no reason to refuse the change.
fn alone() -> Option<File> {
    let path = dirs::state_dir()?
        .join(env!("CARGO_PKG_NAME"))
        .join("silent.lock");
    std::fs::create_dir_all(path.parent()?).ok()?;
    let held = File::create(path).ok()?;
    held.lock().ok()?;
    Some(held)
}

/// Whether WirePlumber would take `percent` for the level it already stores
/// for `identity`, and so store nothing.
fn lost_on_wireplumber(identity: &Identity, percent: u32) -> bool {
    // What its `numbersEqualRounded(a, b, 4)` compares: the gain cut off after four decimals.
    let cut = |gain: f64| (gain * 1e4).trunc();
    stored::playback().iter().any(|entry| {
        entry.identity == *identity
            && entry.volume != Some(percent)
            && entry
                .gain
                .is_some_and(|gain| cut(gain) == cut(volume::gain_of(percent)))
    })
}

fn is_stored(identity: &Identity, edit: Edit) -> bool {
    stored::playback().iter().any(|entry| {
        entry.identity == *identity
            && edit
                .volume
                .is_none_or(|percent| entry.volume == Some(percent))
            && edit.mute.is_none_or(|mute| entry.muted == mute)
    })
}
