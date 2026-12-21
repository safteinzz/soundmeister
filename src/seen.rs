//! The label each device had when `list` last saw it, kept so a device that
//! is not connected still shows under the name people know it by.
//!
//! PipeWire only describes a device while it is there, and WirePlumber
//! remembers a device by its node name alone. A label worked out for a device
//! that is away, such as a Bluetooth name, is kept too, so it is asked for once.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::files;
use crate::mixer::{Device, Kind, Mixer};

/// How long after BlueZ had no name for a device it is asked again, in
/// seconds: an unanswered question is paid for at every listing otherwise.
const ASK_AGAIN: u64 = 3600;

/// Node name to label, for each kind of device.
#[derive(Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    #[serde(default)]
    outputs: BTreeMap<String, String>,
    #[serde(default)]
    inputs: BTreeMap<String, String>,
    /// Node name to when BlueZ last had no name for it, in seconds since 1970.
    #[serde(default)]
    unnamed: BTreeMap<String, u64>,
}

impl Seen {
    /// What was seen so far, nothing when the file is missing or unreadable.
    pub fn load() -> Self {
        path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn label(&self, kind: Kind, name: &str) -> Option<&str> {
        let labels = match kind {
            Kind::Output => &self.outputs,
            Kind::Input => &self.inputs,
        };
        labels.get(name).map(String::as_str)
    }

    /// Whether BlueZ is worth asking for the name of the node called `name`.
    pub fn may_ask(&self, name: &str) -> bool {
        self.unnamed
            .get(name)
            .is_none_or(|asked| now().saturating_sub(*asked) > ASK_AGAIN)
    }

    /// Keeps the label of every device in `mixer` that has one, which leaves
    /// out a device known by its node name alone. The file is a convenience,
    /// so failing to write it is no error, and it is written only when a label
    /// is new or changed.
    pub fn note(mixer: &Mixer) {
        let mut seen = Self::load();
        let before = toml::to_string(&seen).ok();
        let labelled = |devices: &[Device]| -> Vec<(String, String)> {
            devices
                .iter()
                .filter(|device| device.label != device.name)
                .map(|device| (device.name.clone(), device.label.clone()))
                .collect()
        };
        seen.outputs.extend(labelled(&mixer.outputs));
        seen.inputs.extend(labelled(&mixer.inputs));
        for name in &mixer.unnamed {
            seen.unnamed.insert(name.clone(), now());
        }
        let (outputs, inputs) = (&seen.outputs, &seen.inputs);
        seen.unnamed
            .retain(|name, _| !outputs.contains_key(name) && !inputs.contains_key(name));
        let (Some(path), Ok(text)) = (path(), toml::to_string(&seen)) else {
            return;
        };
        if before.as_deref() == Some(text.as_str()) {
            return;
        }
        let _ = files::write_whole(&path, &text);
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn path() -> Option<PathBuf> {
    Some(
        dirs::state_dir()?
            .join(env!("CARGO_PKG_NAME"))
            .join("devices.toml"),
    )
}
