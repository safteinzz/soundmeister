//! The volumes WirePlumber keeps for streams that are gone, read from its
//! `stream-properties` state file.
//!
//! Each line is `<class>:<property>:<value>`, `=`, then a JSON object with the
//! volume and the mute. WirePlumber rewrites the file a second or two after a
//! stream's volume changes, and gives a stream these values when it appears.

use std::path::PathBuf;

use serde_json::Value;

use crate::balance::Balance;
use crate::mixer::Kind;
use crate::volume;

/// The one role WirePlumber files a stream under, whatever app plays it.
const ROLE: &str = "media.role";
const NOTIFICATION: &str = "Notification";

/// The properties WirePlumber looks for on a stream of any other role, in its
/// order: the first one the stream carries, with its value, is its identity.
const IDENTITY_PROPS: [&str; 4] = [
    "application.id",
    "application.name",
    "media.name",
    "node.name",
];

/// How many of `IDENTITY_PROPS`, from the first, a stream opened by this
/// program can be given. The last two only count on a stream with no
/// `application.name`, and a stream opened here always carries one.
const OPENABLE: usize = 2;

/// The class WirePlumber files the streams that play under, or for
/// `Kind::Input` the ones that record.
fn class(kind: Kind) -> &'static str {
    match kind {
        Kind::Output => "Output/Audio",
        Kind::Input => "Input/Audio",
    }
}

/// What tells one app's streams from another's: a property and its value.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Identity {
    pub prop: String,
    pub value: String,
}

impl Identity {
    /// The identity of a stream whose properties, as PipeWire has them, `get` reads.
    pub fn of(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        if get(ROLE).as_deref() == Some(NOTIFICATION) {
            return Some(Identity {
                prop: ROLE.to_string(),
                value: NOTIFICATION.to_string(),
            });
        }
        IDENTITY_PROPS.iter().find_map(|prop| {
            Some(Identity {
                prop: (*prop).to_string(),
                value: get(prop)?,
            })
        })
    }

    /// Whether a stream opened by this program can carry this identity. An
    /// entry under another role is one WirePlumber no longer files anything under.
    pub fn openable(&self) -> bool {
        match self.prop.as_str() {
            ROLE => self.value == NOTIFICATION,
            prop => IDENTITY_PROPS[..OPENABLE].contains(&prop),
        }
    }

    /// `<property>:<value>`, which names the identity exactly.
    pub fn id(&self) -> String {
        format!("{}:{}", self.prop, self.value)
    }
}

/// One identity as WirePlumber stores it, for the streams that play or the
/// ones that record: an app that does both has one of each.
#[derive(Debug)]
pub struct Stored {
    pub identity: Identity,
    /// `None` when the entry holds no volume this can read.
    pub volume: Option<u32>,
    /// The gain of its loudest channel, as stored.
    pub gain: Option<f64>,
    pub muted: bool,
    pub channels: usize,
    /// The balance its channels are in, `None` when they are level.
    pub balance: Option<Balance>,
}

/// Every identity WirePlumber remembers for streams that play, or for
/// `Kind::Input` ones that record. Empty when it keeps no file.
pub fn streams(kind: Kind) -> Vec<Stored> {
    let Some(path) = state_file("stream-properties") else {
        return Vec::new();
    };
    std::fs::read_to_string(path)
        .map(|text| text.lines().filter_map(|line| stored(line, kind)).collect())
        .unwrap_or_default()
}

/// WirePlumber's state folder holds `name`, whether or not it exists yet.
pub fn state_file(name: &str) -> Option<PathBuf> {
    Some(dirs::state_dir()?.join("wireplumber").join(name))
}

fn stored(line: &str, kind: Kind) -> Option<Stored> {
    let (key, value) = line.split_once('=')?;
    // WirePlumber writes ` `, `=`, `[` and `]` in a key as `\s`, `\e`, `\o` and `\c`.
    let key = unescaped(key, &[('s', ' '), ('e', '='), ('o', '['), ('c', ']')]);
    let mut parts = key.splitn(3, ':');
    let (filed, prop, name) = (parts.next()?, parts.next()?, parts.next()?);
    if filed != class(kind) {
        return None;
    }
    // GLib's key files write a leading space and control characters in a value as these.
    let value = unescaped(value, &[('s', ' '), ('n', '\n'), ('t', '\t'), ('r', '\r')]);
    let json: Value = serde_json::from_str(&value).unwrap_or(Value::Null);
    let gains: Vec<f64> = json["channelVolumes"]
        .as_array()
        .map(|gains| gains.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    let loudest = gains.iter().copied().reduce(f64::max);
    Some(Stored {
        identity: Identity {
            prop: prop.to_string(),
            value: name.to_string(),
        },
        volume: loudest
            .or_else(|| json["volume"].as_f64())
            .map(volume::percent_of_gain),
        gain: loudest,
        muted: json["mute"].as_bool().unwrap_or(false),
        channels: gains.len().max(1),
        balance: Balance::of_gains(&gains).filter(|balance| !balance.is_level()),
    })
}

/// `text` with each `\x` in `escapes` replaced by its character, and `\\` by `\`.
fn unescaped(text: &str, escapes: &[(char, char)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some(code) => match escapes.iter().find(|(from, _)| *from == code) {
                Some((_, to)) => out.push(*to),
                None => out.extend(['\\', code]),
            },
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The id of a stream that carries `props`, `None` when it has no identity.
    fn id_of(props: &[(&str, &str)]) -> Option<String> {
        let identity = Identity::of(|key| {
            let (_, value) = props.iter().find(|(prop, _)| *prop == key)?;
            Some((*value).to_string())
        })?;
        Some(identity.id())
    }

    /// A line of the state file as WirePlumber writes one, for `key` with these `gains`.
    fn line(key: &str, gains: &str, mute: bool) -> String {
        format!(
            r#"{key}={{"volume":1.000000, "mute":{mute}, "channelVolumes":[{gains}], "channelMap":["FL", "FR"]}}"#
        )
    }

    /// What `line` is read as, which has to be a playback identity.
    fn read(line: &str) -> Stored {
        stored(line, Kind::Output)
            .unwrap_or_else(|| panic!("`{line}` was not read as a playback identity"))
    }

    #[test]
    fn a_notification_is_filed_under_its_role_whatever_app_plays_it() {
        let props = [
            ("application.id", "org.example.Chat"),
            ("application.name", "chat"),
            ("media.role", "Notification"),
        ];
        assert_eq!(id_of(&props).as_deref(), Some("media.role:Notification"));
    }

    #[test]
    fn any_other_role_leaves_a_stream_under_its_app() {
        let props = [("application.name", "radio"), ("media.role", "Music")];
        assert_eq!(id_of(&props).as_deref(), Some("application.name:radio"));
    }

    #[test]
    fn the_first_property_a_stream_carries_in_wireplumbers_order_is_its_identity() {
        // Last in that order first, so the order they are given in decides nothing.
        let props = [
            ("node.name", "radio-node"),
            ("media.name", "Evening News"),
            ("application.name", "radio"),
            ("application.id", "org.example.Radio"),
        ];
        assert_eq!(
            id_of(&props).as_deref(),
            Some("application.id:org.example.Radio")
        );
        assert_eq!(
            id_of(&props[..3]).as_deref(),
            Some("application.name:radio")
        );
        assert_eq!(
            id_of(&props[..2]).as_deref(),
            Some("media.name:Evening News")
        );
        assert_eq!(id_of(&props[..1]).as_deref(), Some("node.name:radio-node"));
    }

    #[test]
    fn a_stream_that_carries_none_of_them_has_no_identity() {
        assert_eq!(id_of(&[("media.class", "Stream/Output/Audio")]), None);
        assert_eq!(id_of(&[]), None);
    }

    #[test]
    fn only_an_identity_a_stream_opened_here_can_carry_is_openable() {
        let openable = |prop: &str, value: &str| {
            Identity {
                prop: prop.to_string(),
                value: value.to_string(),
            }
            .openable()
        };
        assert!(openable("application.id", "org.example.Radio"));
        assert!(openable("application.name", "radio"));
        assert!(openable("media.role", "Notification"));
        assert!(
            !openable("media.name", "Evening News"),
            "the client's `application.name` ranks above it"
        );
        assert!(
            !openable("node.name", "radio-node"),
            "the client's `application.name` ranks above it"
        );
        assert!(
            !openable("media.role", "Music"),
            "only one role keys a stream"
        );
    }

    #[test]
    fn a_key_comes_back_from_the_escapes_wireplumber_writes_it_with() {
        let entry = read(&line(
            r"Output/Audio:application.name:Night\sRadio\s\o1\c\e2\\3",
            "0.125000, 0.125000",
            false,
        ));
        assert_eq!(
            entry.identity,
            Identity {
                prop: "application.name".to_string(),
                value: r"Night Radio [1]=2\3".to_string(),
            }
        );
    }

    #[test]
    fn a_colon_inside_a_value_stays_in_it() {
        let entry = read(&line(
            r"Output/Audio:media.name:Talk:\sthe\slate\sshow",
            "0.125000, 0.125000",
            false,
        ));
        assert_eq!(entry.identity.id(), "media.name:Talk: the late show");
    }

    #[test]
    fn the_volume_stored_is_the_cube_root_of_the_loudest_gain() {
        let level = read(&line(
            "Output/Audio:application.name:radio",
            "0.125000, 0.125000",
            true,
        ));
        assert_eq!(level.volume, Some(50));
        assert_eq!(level.channels, 2);
        assert!(level.muted);
        assert_eq!(level.balance, None, "level gains are no balance");

        let uneven = read(&line(
            "Output/Audio:application.name:radio",
            "0.064000, 0.512000",
            false,
        ));
        assert_eq!(uneven.volume, Some(80));
        assert!(!uneven.muted);
        let levels = uneven
            .balance
            .expect("uneven gains are a balance")
            .at(volume::level_of(80));
        let shown: Vec<u32> = levels
            .channels()
            .iter()
            .map(|level| volume::percent_of_one(*level))
            .collect();
        assert_eq!(shown, [40, 80]);
    }

    #[test]
    fn only_the_lines_of_playback_streams_are_read() {
        let of_an_input = line(
            "Input/Audio:application.name:recorder",
            "0.125000, 0.125000",
            false,
        );
        let of_a_device = line(
            "Audio/Sink:node.name:alsa_output.desk",
            "0.125000, 0.125000",
            false,
        );
        for other in [
            "[stream-properties]",
            "",
            of_an_input.as_str(),
            of_a_device.as_str(),
        ] {
            assert!(
                stored(other, Kind::Output).is_none(),
                "`{other}` was read as a playback identity"
            );
        }
    }
}
