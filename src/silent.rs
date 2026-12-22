//! Changes the volume WirePlumber keeps for an app that has no stream open.
//!
//! WirePlumber gives a stream its stored volume when the stream appears, and
//! stores again whenever the volume changes while the stream exists. So a
//! stream carrying the app's identity is opened without playing or recording,
//! changed and closed, and WirePlumber does the remembering itself.

use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use pulseaudio::protocol::{ChannelMap, SampleFormat, SampleSpec};

use crate::balance::Balance;
use crate::files;
use crate::mixer::{App, Kind, METER, OWN_STREAM};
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

/// The stream opened to carry an app's identity.
struct Carrier<'a> {
    kind: Kind,
    identity: &'a Identity,
    /// The name `list` prints for the app.
    shown: String,
    index: u32,
    channels: usize,
    /// The balance the app's channels are in, which a new volume keeps.
    balance: Option<&'a Balance>,
}

/// Stores `edit` for `app`, which has this `identity` and no stream open, and
/// returns once WirePlumber's state file shows it.
pub fn change(app: &App, identity: &Identity, edit: Edit) -> Result<()> {
    // Two never overlap: WirePlumber stores only the later of two values, and the
    // earlier change would wait out its retries for one that never shows.
    let _alone = files::alone("silent");
    let kind = app.kind;
    let channels: u8 = if app.stored_channels == 1 { 1 } else { 2 };
    // The client carries the name too, as an app's own streams inherit theirs from it.
    let client = if identity.prop == "application.name" {
        identity.value.as_str()
    } else {
        env!("CARGO_PKG_NAME")
    };
    let mut conn = Conn::open_as(pulse::props(&[
        ("application.name", client),
        (OWN_STREAM, "true"),
    ]))?;
    let mut props = vec![
        (identity.prop.as_str(), identity.value.as_str()),
        ("media.name", "a volume change, no sound"),
        (OWN_STREAM, "true"),
    ];
    if kind == Kind::Input {
        // WirePlumber puts a Bluetooth headset in its call mode for a stream that records, unless it is a meter.
        props.push((METER, "true"));
    }
    let stream = conn.open_corked(
        kind,
        SampleSpec {
            format: SampleFormat::S16Le,
            channels,
            sample_rate: 48000,
        },
        if channels == 1 {
            ChannelMap::mono()
        } else {
            ChannelMap::stereo()
        },
        pulse::props(&props),
    )?;
    let carrier = Carrier {
        kind,
        identity,
        shown: app.shown(),
        index: stream.index,
        channels: usize::from(channels),
        balance: app
            .stored_balance
            .as_ref()
            .filter(|balance| balance.fits(usize::from(channels))),
    };
    sleep(SETTLE);
    if let Some(percent) = edit.volume
        && lost_on_wireplumber(&carrier, percent)
    {
        let aside = Edit {
            volume: Some(ASIDE),
            mute: None,
        };
        if let Err(error) = store(&mut conn, &carrier, aside) {
            let _ = conn.close_stream(kind, &stream);
            return Err(error);
        }
    }
    let outcome = store(&mut conn, &carrier, edit);
    // The connection closes right after, which takes the stream with it either way.
    let _ = conn.close_stream(kind, &stream);
    outcome
}

fn store(conn: &mut Conn, carrier: &Carrier<'_>, edit: Edit) -> Result<()> {
    for _ in 0..ATTEMPTS {
        if let Some(percent) = edit.volume {
            let levels = match carrier.balance {
                Some(balance) => balance.at(volume::level_of(percent)),
                None => volume::channels_at(percent, carrier.channels),
            };
            conn.set_stream_volume(carrier.kind, carrier.index, levels)?;
        }
        if let Some(mute) = edit.mute {
            conn.set_stream_mute(carrier.kind, carrier.index, mute)?;
        }
        let deadline = Instant::now() + STORE_WAIT;
        while Instant::now() < deadline {
            if is_stored(carrier, edit) {
                return Ok(());
            }
            sleep(POLL);
        }
    }
    bail!(
        "WirePlumber did not store the change for `{}`: is `wireplumber` running?",
        carrier.shown
    )
}

/// Whether WirePlumber would take `percent` for the level it already stores
/// for the app, and so store nothing.
fn lost_on_wireplumber(carrier: &Carrier<'_>, percent: u32) -> bool {
    // What its `numbersEqualRounded(a, b, 4)` compares: the gain cut off after four decimals.
    let cut = |gain: f64| (gain * 1e4).trunc();
    stored::streams(carrier.kind).iter().any(|entry| {
        entry.identity == *carrier.identity
            && entry.volume != Some(percent)
            && entry
                .gain
                .is_some_and(|gain| cut(gain) == cut(volume::gain_of(percent)))
    })
}

fn is_stored(carrier: &Carrier<'_>, edit: Edit) -> bool {
    stored::streams(carrier.kind).iter().any(|entry| {
        entry.identity == *carrier.identity
            && edit
                .volume
                .is_none_or(|percent| entry.volume == Some(percent))
            && edit.mute.is_none_or(|mute| entry.muted == mute)
    })
}
