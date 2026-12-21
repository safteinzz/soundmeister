//! The names BlueZ keeps for paired Bluetooth devices, asked of `bluetoothctl`.
//!
//! PipeWire describes a device only while it is connected, so a Bluetooth
//! device that is away is otherwise known by a node name built on its address.

use std::collections::BTreeMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// How long `bluetoothctl` gets to answer, which takes it a few hundredths of
/// a second. Without a Bluetooth service it waits for one and never does.
const PATIENCE: Duration = Duration::from_millis(300);

/// Whether `node` is named the way a Bluetooth device's node is.
pub fn is_node(node: &str) -> bool {
    address_in(node).is_some()
}

/// The names asked for so far, by address: a headset's output and its
/// microphone are two nodes on one address.
#[derive(Default)]
pub struct Names {
    asked: BTreeMap<String, Option<String>>,
}

impl Names {
    /// The name of the Bluetooth device behind the node called `node`, when
    /// BlueZ knows the device.
    pub fn name_of(&mut self, node: &str) -> Option<String> {
        let address = address_in(node)?;
        self.asked
            .entry(address)
            .or_insert_with_key(|address| ask(address))
            .clone()
    }
}

/// What BlueZ calls the device at `address`.
fn ask(address: &str) -> Option<String> {
    let mut child = Command::new("bluetoothctl")
        .args(["info", address])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + PATIENCE;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut printed = String::new();
    child.stdout.take()?.read_to_string(&mut printed).ok()?;
    // The alias is the name the user gave the device, and is the name itself until they do.
    let field = |key: &str| {
        printed
            .lines()
            .find_map(|line| line.trim().strip_prefix(key))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    field("Alias:").or_else(|| field("Name:"))
}

/// The Bluetooth address in a node name such as `bluez_output.00_11_22_33_44_55.1`,
/// as BlueZ writes it: `00:11:22:33:44:55`.
fn address_in(node: &str) -> Option<String> {
    let rest = node
        .strip_prefix("bluez_output.")
        .or_else(|| node.strip_prefix("bluez_input."))?;
    let pairs: Vec<&str> = rest.split(['_', ':', '.']).take(6).collect();
    let is_pair = |pair: &&str| pair.len() == 2 && pair.bytes().all(|b| b.is_ascii_hexdigit());
    (pairs.len() == 6 && pairs.iter().all(is_pair)).then(|| pairs.join(":"))
}
