//! The output and input the user chose as default, which WirePlumber keeps in
//! PipeWire's `default` metadata and `pw-metadata` reads and writes.
//!
//! A choice outlives its device: a chosen device that is not connected takes
//! over when it connects, and until then WirePlumber falls back to another.
//! The sound server only tells the device in use, so the choice is read here.

use std::process::Command;

use anyhow::{Result, anyhow, bail};
use serde_json::Value;

use crate::mixer::Kind;
use crate::stored;

/// The node names of the chosen devices.
#[derive(Debug, Default)]
pub struct Chosen {
    pub output: Option<String>,
    pub input: Option<String>,
}

impl Chosen {
    pub fn of(&self, kind: Kind) -> Option<&str> {
        match kind {
            Kind::Output => self.output.as_deref(),
            Kind::Input => self.input.as_deref(),
        }
    }
}

fn key(kind: Kind) -> &'static str {
    match kind {
        Kind::Output => "default.configured.audio.sink",
        Kind::Input => "default.configured.audio.source",
    }
}

/// The choices as they are now. Without `pw-metadata` they come from the file
/// WirePlumber saves them to, which trails a change by about a second.
pub fn read() -> Chosen {
    let live = Command::new("pw-metadata")
        .args(["-n", "default"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    match live {
        Some(text) => Chosen {
            output: listed(&text, key(Kind::Output)),
            input: listed(&text, key(Kind::Input)),
        },
        None => {
            let text = stored::state_file("default-nodes")
                .and_then(|path| std::fs::read_to_string(path).ok())
                .unwrap_or_default();
            Chosen {
                output: saved(&text, key(Kind::Output)),
                input: saved(&text, key(Kind::Input)),
            }
        }
    }
}

/// Every device of this `kind` WirePlumber remembers being chosen, the latest
/// first. Its `default-nodes` file has `<key>=<name>` for the current choice
/// and `<key>.<n>=<name>` for each one before it.
pub fn remembered(kind: Kind) -> Vec<String> {
    let text = stored::state_file("default-nodes")
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    let mut found: Vec<(u32, &str)> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter_map(|(found, name)| {
            let rest = found.strip_prefix(key(kind))?;
            let order = match rest.strip_prefix('.') {
                Some(n) => n.parse::<u32>().ok()?.checked_add(1)?,
                None if rest.is_empty() => 0,
                None => return None,
            };
            Some((order, name))
        })
        .collect();
    found.sort_by_key(|(order, _)| *order);
    let mut names: Vec<String> = Vec::new();
    for (_, name) in found {
        if !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
    }
    names
}

/// Chooses the device called `name`, connected or not.
pub fn write(kind: Kind, name: &str) -> Result<()> {
    let value = serde_json::json!({ "name": name }).to_string();
    let out = Command::new("pw-metadata")
        .args(["-n", "default", "0", key(kind), &value, "Spa:String:JSON"])
        .output()
        .map_err(|_| {
            anyhow!(
                "`pw-metadata` is needed to choose a device that is not connected, and it is not installed: it comes with PipeWire's tools"
            )
        })?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let said: Vec<&str> = said
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(5)
            .collect();
        bail!("`pw-metadata` failed:\n{}", said.join("\n"));
    }
    Ok(())
}

/// The name under `key` in what `pw-metadata -n default` prints, one line per
/// key: `update: id:0 key:'<key>' value:'{"name":"<name>"}' type:'Spa:String:JSON'`.
fn listed(text: &str, key: &str) -> Option<String> {
    let marker = format!("key:'{key}' value:'");
    let line = text.lines().find(|line| line.contains(&marker))?;
    let value = &line[line.find(&marker)? + marker.len()..];
    let value = &value[..value.rfind("' type:")?];
    let json: Value = serde_json::from_str(value).ok()?;
    Some(json["name"].as_str()?.to_string())
}

/// The name under `key` in WirePlumber's `default-nodes` file, a `<key>=<name>` per line.
fn saved(text: &str, key: &str) -> Option<String> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(found, _)| *found == key)
        .map(|(_, name)| name.to_string())
}
