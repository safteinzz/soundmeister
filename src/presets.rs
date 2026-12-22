//! Presets: an output and an input kept under one name, in `presets.toml`.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::files;
use crate::mixer::Kind;

/// A device as a preset keeps it: the node name that finds it again, and the
/// label it had when saved, which is what shows while it is not connected.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Preset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Saved>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Saved>,
}

impl Preset {
    pub fn device(&self, kind: Kind) -> Option<&Saved> {
        match kind {
            Kind::Output => self.output.as_ref(),
            Kind::Input => self.input.as_ref(),
        }
    }
}

pub struct Presets {
    path: PathBuf,
    pub by_name: BTreeMap<String, Preset>,
}

impl Presets {
    /// The presets on disk, none when the file is not there yet.
    pub fn load() -> Result<Self> {
        let path = dirs::config_dir()
            .ok_or_else(|| anyhow!("no home folder to keep presets in: set `HOME`"))?
            .join(env!("CARGO_PKG_NAME"))
            .join("presets.toml");
        let by_name = match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|e| {
                let said: Vec<String> = e.to_string().lines().take(5).map(String::from).collect();
                anyhow!(
                    "`{}` is not a presets file this can read, fix or delete it:\n{}",
                    path.display(),
                    said.join("\n")
                )
            })?,
            Err(e) if e.kind() == ErrorKind::NotFound => BTreeMap::new(),
            Err(_) => bail!("`{}` cannot be read: check its permissions", path.display()),
        };
        Ok(Presets { path, by_name })
    }

    /// Changes the presets on disk. One program does this at a time: two would
    /// each write back a file without what the other had just changed.
    pub fn change(edit: impl FnOnce(&mut Presets) -> Result<()>) -> Result<()> {
        let _alone = files::alone("presets");
        let mut presets = Presets::load()?;
        edit(&mut presets)?;
        presets.save()
    }

    /// Writes every preset back.
    fn save(&self) -> Result<()> {
        let unwritable = || {
            anyhow!(
                "`{}` cannot be written: check the folder's permissions",
                self.path.display()
            )
        };
        let text = toml::to_string(&self.by_name).map_err(|_| unwritable())?;
        files::write_whole(&self.path, &text).map_err(|_| unwritable())
    }

    /// The preset called `name`, or an error naming the ones there are.
    pub fn get(&self, name: &str) -> Result<&Preset> {
        self.by_name.get(name).ok_or_else(|| {
            let names: Vec<&str> = self.by_name.keys().map(String::as_str).collect();
            if names.is_empty() {
                anyhow!(
                    "there is no preset `{name}`, and none is saved yet: `{} preset save <NAME>` saves one",
                    env!("CARGO_PKG_NAME")
                )
            } else {
                anyhow!("there is no preset `{name}`: there is `{}`", names.join("`, `"))
            }
        })
    }

    /// The label some preset saved for the device called `name`.
    pub fn label_of(&self, name: &str) -> Option<&str> {
        self.by_name
            .values()
            .flat_map(|preset| [&preset.output, &preset.input])
            .flatten()
            .find(|saved| saved.name == name)
            .map(|saved| saved.label.as_str())
    }
}

/// Refuses a name that would need quoting in the file or on the command
/// line, or that the command line would take for an option.
pub fn check_name(name: &str) -> Result<()> {
    let plain = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    if name.is_empty() || name.starts_with('-') || !name.chars().all(plain) {
        bail!(
            "`{name}` cannot name a preset: use letters, digits, `-` and `_`, and never start with `-`"
        );
    }
    Ok(())
}
