//! The mixer as one picture: every output, input and app, and finding one by name.

use std::collections::BTreeMap;
use std::ffi::CStr;

use anyhow::{Result, anyhow, bail};
use pulseaudio::protocol::port_info::PortInfo;
use pulseaudio::protocol::{ChannelMap, ChannelPosition, ChannelVolume};
use serde::Serialize;

use crate::balance::{self, Balance, Kept};
use crate::bluez;
use crate::chosen::{self, Chosen};
use crate::presets::Presets;
use crate::pulse::{self, Conn};
use crate::seen::Seen;
use crate::stored::{self, Identity};
use crate::volume;

/// The property this program's own streams carry, so the mixer leaves them out.
pub const OWN_STREAM: &str = "soundmeister.own";

/// What the sound server lists the role `Notification` as: it lists a role
/// under PulseAudio's name for it, where WirePlumber goes by PipeWire's.
const LISTED_NOTIFICATION: &str = "event";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Output,
    Input,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Output => "output",
            Kind::Input => "input",
        }
    }

    /// What goes before a name to say this kind is meant.
    fn prefix(self) -> &'static str {
        match self {
            Kind::Output => "out",
            Kind::Input => "in",
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Device {
    /// The node name, which a device keeps across reconnects.
    pub name: String,
    pub label: String,
    /// `None` while the device is not connected.
    pub volume: Option<u32>,
    pub muted: bool,
    /// Whether new sound goes to it now.
    pub default: bool,
    /// Whether it is the device the user chose, which is the default once connected.
    pub chosen: bool,
    /// False for a device that is only remembered.
    pub connected: bool,
    /// Each channel and the level it is at, none while the device is not connected.
    pub channels: Vec<Channel>,
    /// Whether another program put every channel at one level while a
    /// balance is kept for the device.
    pub levelled: bool,
    #[serde(skip)]
    pub kind: Kind,
    #[serde(skip)]
    pub index: u32,
    /// The level of each channel, as the server counts it.
    #[serde(skip)]
    pub levels: ChannelVolume,
    /// The balance to move the device in, `None` for every channel at one level.
    #[serde(skip)]
    pub balance: Option<Balance>,
    /// What its balance is kept under.
    #[serde(skip)]
    pub route: String,
}

impl Device {
    /// The level of each channel that puts the loudest at `percent`, in the
    /// balance the device has.
    pub fn at(&self, percent: u32) -> ChannelVolume {
        match &self.balance {
            Some(balance) => balance.at(volume::level_of(percent)),
            None => volume::channels_at(percent, self.levels.channels().len()),
        }
    }
}

/// One channel of a device and the level it is at.
#[derive(Debug, Serialize)]
pub struct Channel {
    pub name: String,
    pub volume: u32,
}

/// An output or input as the sound server has it.
pub struct Node {
    pub kind: Kind,
    pub index: u32,
    /// The node name, which a device keeps across reconnects.
    pub name: String,
    pub label: String,
    /// What its balance is kept under.
    pub route: String,
    /// What people call each channel, in the server's order.
    pub channels: Vec<String>,
    pub levels: ChannelVolume,
    pub muted: bool,
    /// Whether it is a sink's own sound played back as a source, which is
    /// not an input to pick.
    pub monitor: bool,
}

/// Every output and input the sound server has, monitors included.
pub fn nodes(conn: &mut Conn) -> Result<Vec<Node>> {
    let route = |name: &str, ports: &[PortInfo], active: usize| {
        let port = ports.get(active).map(|port| text(&port.name));
        balance::key(name, port.as_deref())
    };
    let mut nodes: Vec<Node> = conn
        .sinks()?
        .into_iter()
        .map(|sink| {
            let name = text(&sink.name);
            Node {
                kind: Kind::Output,
                index: sink.index,
                label: printable(&text(sink.description.as_deref().unwrap_or(&sink.name))),
                route: route(&name, &sink.ports, sink.active_port),
                name,
                channels: channel_names(&sink.channel_map, &sink.cvolume),
                levels: sink.cvolume,
                muted: sink.muted,
                monitor: false,
            }
        })
        .collect();
    nodes.extend(conn.sources()?.into_iter().map(|source| {
        let name = text(&source.name);
        Node {
            kind: Kind::Input,
            index: source.index,
            label: printable(&text(source.description.as_deref().unwrap_or(&source.name))),
            route: route(&name, &source.ports, source.active_port),
            name,
            channels: channel_names(&source.channel_map, &source.cvolume),
            levels: source.cvolume,
            muted: source.muted,
            monitor: source.monitor_of_sink_index.is_some(),
        }
    }));
    Ok(nodes)
}

/// What people call each channel that has a level in `levels`.
fn channel_names(map: &ChannelMap, levels: &ChannelVolume) -> Vec<String> {
    let mut positions = map.into_iter();
    (1..=levels.channels().len())
        .map(|number| {
            positions
                .next()
                .map_or_else(|| format!("Channel {number}"), channel_name)
        })
        .collect()
}

/// A position as people read it: `FrontLeft` is `Front Left`. The words come
/// from the name the position has in the `pulseaudio` crate.
fn channel_name(position: ChannelPosition) -> String {
    if position == ChannelPosition::Lfe {
        return "Subwoofer".to_string();
    }
    let mut name = String::new();
    for c in format!("{position:?}").chars() {
        let starts_number =
            c.is_ascii_digit() && !name.ends_with(|last: char| last.is_ascii_digit());
        if !name.is_empty() && (c.is_uppercase() || starts_number) {
            name.push(' ');
        }
        name.push(c);
    }
    name
}

/// Each channel with the level it goes from and to, or the one it stays at.
pub fn channels_line<'a>(
    names: impl IntoIterator<Item = &'a str>,
    old: &ChannelVolume,
    new: &ChannelVolume,
) -> String {
    let levels = old.channels().iter().zip(new.channels());
    let parts: Vec<String> = names
        .into_iter()
        .zip(levels)
        .map(|(name, (old, new))| {
            let (old, new) = (volume::percent_of_one(*old), volume::percent_of_one(*new));
            if old == new {
                format!("{name} {new}%")
            } else {
                format!("{name} {old}% → {new}%")
            }
        })
        .collect();
    parts.join("  ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AppState {
    Playing,
    Paused,
    Silent,
}

impl AppState {
    pub fn word(self) -> &'static str {
        match self {
            AppState::Playing => "playing",
            AppState::Paused => "paused",
            AppState::Silent => "silent",
        }
    }
}

#[derive(Debug)]
pub struct Stream {
    pub index: u32,
    /// The level of each channel, as the server counts it.
    pub levels: ChannelVolume,
}

#[derive(Debug, Serialize)]
pub struct App {
    /// `<property>:<value>`, which names the app exactly.
    pub id: String,
    /// The value alone, or `id` when two apps share the value.
    pub name: String,
    pub state: AppState,
    /// `None` when the app is silent and WirePlumber stored no volume for it.
    pub volume: Option<u32>,
    pub muted: bool,
    /// The label of the output it plays on, `None` while silent.
    pub output: Option<String>,
    #[serde(skip)]
    pub identity: Option<Identity>,
    /// Its open streams, none while silent.
    #[serde(skip)]
    pub streams: Vec<Stream>,
    /// How many channels WirePlumber stored for it while silent, and the
    /// balance they are in when they are not level.
    #[serde(skip)]
    pub stored_channels: usize,
    #[serde(skip)]
    pub stored_balance: Option<Balance>,
}

#[derive(Debug, Serialize)]
pub struct Mixer {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub apps: Vec<App>,
    /// The devices the user chose as default, connected or not.
    #[serde(skip)]
    pub chosen: Chosen,
    /// The Bluetooth nodes BlueZ had no name for in this reading.
    #[serde(skip)]
    pub unnamed: Vec<String>,
}

#[derive(Clone, Copy)]
pub enum Target<'a> {
    Device(&'a Device),
    App(&'a App),
}

impl Target<'_> {
    /// The argument that names this and nothing else, as it can be printed.
    fn handle(&self) -> String {
        printable(&match self {
            Target::Device(device) => format!("{}:{}", device.kind.prefix(), device.name),
            Target::App(app) => format!("app:{}", app.id),
        })
    }

    /// The name people read for this.
    fn shown(&self) -> &str {
        match self {
            Target::Device(device) => &device.label,
            Target::App(app) => &app.name,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Target::Device(device) => device.kind.word(),
            Target::App(_) => "app",
        }
    }
}

impl Mixer {
    pub fn read(conn: &mut Conn) -> Result<Self> {
        let server = conn.server()?;
        let default_sink = server.default_sink_name.as_deref().map(text);
        let default_source = server.default_source_name.as_deref().map(text);

        let chosen = chosen::read();
        let nodes = nodes(conn)?;
        // A balance file that cannot be read keeps nothing here: the mixer still shows.
        let kept = Kept::load().unwrap_or_default();
        let listed = |kind: Kind, default: Option<&str>| -> Vec<Device> {
            nodes
                .iter()
                .filter(|node| node.kind == kind && !node.monitor)
                .map(|node| {
                    let reading = kept.read(node);
                    Device {
                        name: node.name.clone(),
                        label: node.label.clone(),
                        volume: Some(volume::percent_of(&node.levels)),
                        muted: node.muted,
                        default: default == Some(node.name.as_str()),
                        chosen: chosen.of(kind) == Some(node.name.as_str()),
                        connected: true,
                        channels: node
                            .channels
                            .iter()
                            .zip(node.levels.channels())
                            .map(|(name, level)| Channel {
                                name: name.clone(),
                                volume: volume::percent_of_one(*level),
                            })
                            .collect(),
                        levelled: reading.levelled,
                        kind,
                        index: node.index,
                        levels: node.levels,
                        balance: reading.balance,
                        route: node.route.clone(),
                    }
                })
                .collect()
        };
        let mut outputs = listed(Kind::Output, default_sink.as_deref());
        let mut inputs = listed(Kind::Input, default_source.as_deref());

        let presets = Presets::load().ok();
        let seen = Seen::load();
        let mut bluetooth = bluez::Names::default();
        let mut unnamed: Vec<String> = Vec::new();
        let named = |kind: Kind| -> Vec<String> {
            nodes
                .iter()
                .filter(|node| node.kind == kind)
                .map(|node| node.name.clone())
                .collect()
        };
        let (sink_names, source_names) = (named(Kind::Output), named(Kind::Input));
        for (kind, devices, connected) in [
            (Kind::Output, &mut outputs, &sink_names),
            (Kind::Input, &mut inputs, &source_names),
        ] {
            // The choice, then the ones chosen before it, then what a preset names.
            let known = chosen
                .of(kind)
                .map(str::to_string)
                .into_iter()
                .chain(chosen::remembered(kind))
                .chain(
                    presets
                        .iter()
                        .flat_map(|presets| presets.by_name.values())
                        .filter_map(|preset| preset.device(kind))
                        .map(|saved| saved.name.clone()),
                );
            let mut missing: Vec<String> = Vec::new();
            for name in known {
                if !connected.contains(&name) && !missing.contains(&name) {
                    missing.push(name);
                }
            }
            for name in missing {
                // The label it had when last seen connected, else the name
                // BlueZ has for it, else what a preset saved, else its node name.
                let mut label = seen.label(kind, &name).map(str::to_string);
                if label.is_none() && bluez::is_node(&name) && seen.may_ask(&name) {
                    label = bluetooth.name_of(&name);
                    if label.is_none() {
                        unnamed.push(name.clone());
                    }
                }
                let label = label
                    .or_else(|| {
                        let presets = presets.as_ref()?;
                        Some(presets.label_of(&name)?.to_string())
                    })
                    .unwrap_or_else(|| name.clone());
                let label = printable(&label);
                devices.push(Device {
                    chosen: chosen.of(kind) == Some(name.as_str()),
                    name,
                    label,
                    volume: None,
                    muted: false,
                    default: false,
                    connected: false,
                    channels: Vec::new(),
                    levelled: false,
                    kind,
                    index: u32::MAX,
                    levels: ChannelVolume::empty(),
                    balance: None,
                    route: String::new(),
                });
            }
        }

        let sink_labels: BTreeMap<u32, &str> = outputs
            .iter()
            .filter(|device| device.connected)
            .map(|device| (device.index, device.label.as_str()))
            .collect();
        let streams = conn.sink_inputs()?;
        let mut open: BTreeMap<String, (Option<Identity>, Vec<_>)> = BTreeMap::new();
        for stream in &streams {
            if pulse::prop(&stream.props, OWN_STREAM).is_some() {
                continue;
            }
            let identity = Identity::of(|key| {
                let value = pulse::prop(&stream.props, key)?;
                Some(if key == "media.role" && value == LISTED_NOTIFICATION {
                    "Notification".to_string()
                } else {
                    value
                })
            });
            let id = identity
                .as_ref()
                .map_or_else(|| format!("stream:{}", stream.index), Identity::id);
            open.entry(id)
                .or_insert((identity, Vec::new()))
                .1
                .push(stream);
        }

        let mut apps: Vec<App> = open
            .into_iter()
            .map(|(id, (identity, streams))| {
                // What a playing stream has is what the app sounds like, so it speaks for the rest.
                let lead = streams.iter().find(|s| !s.corked).unwrap_or(&streams[0]);
                App {
                    name: printable(identity.as_ref().map_or(&id, |identity| &identity.value)),
                    id,
                    state: if streams.iter().any(|s| !s.corked) {
                        AppState::Playing
                    } else {
                        AppState::Paused
                    },
                    volume: Some(volume::percent_of(&lead.cvolume)),
                    muted: lead.muted,
                    output: sink_labels
                        .get(&lead.sink_index)
                        .map(|label| (*label).to_string()),
                    identity,
                    streams: streams
                        .iter()
                        .map(|s| Stream {
                            index: s.index,
                            levels: s.cvolume,
                        })
                        .collect(),
                    stored_channels: 0,
                    stored_balance: None,
                }
            })
            .collect();

        for entry in stored::playback() {
            let is_open = apps
                .iter()
                .any(|app| app.identity.as_ref() == Some(&entry.identity));
            if is_open || !entry.identity.openable() {
                continue;
            }
            apps.push(App {
                id: entry.identity.id(),
                name: printable(&entry.identity.value),
                state: AppState::Silent,
                volume: entry.volume,
                muted: entry.muted,
                output: None,
                identity: Some(entry.identity),
                streams: Vec::new(),
                stored_channels: entry.channels,
                stored_balance: entry.balance,
            });
        }

        let mut shared: BTreeMap<String, usize> = BTreeMap::new();
        for app in &apps {
            *shared.entry(app.name.to_lowercase()).or_default() += 1;
        }
        for app in &mut apps {
            if shared[&app.name.to_lowercase()] > 1 {
                app.name = printable(&app.id);
            }
        }
        apps.sort_by_key(|app| (app.state, app.name.to_lowercase()));

        Ok(Mixer {
            outputs,
            inputs,
            apps,
            chosen,
            unnamed,
        })
    }

    pub fn devices(&self, kind: Kind) -> &[Device] {
        match kind {
            Kind::Output => &self.outputs,
            Kind::Input => &self.inputs,
        }
    }

    /// The device of this kind in use as the default.
    pub fn default(&self, kind: Kind) -> Option<&Device> {
        self.devices(kind).iter().find(|device| device.default)
    }

    /// What `query` names, of any kind.
    pub fn find(&self, query: &str) -> Result<Target<'_>> {
        self.one(query, "app, output or input", Some)
    }

    /// The device `query` names, of this `kind` when one is given.
    pub fn device(&self, query: &str, kind: Option<Kind>) -> Result<&Device> {
        let wanted = kind.map_or("output or input", Kind::word);
        self.one(query, wanted, |target| match target {
            Target::Device(device) if kind.is_none_or(|kind| device.kind == kind) => Some(device),
            _ => None,
        })
    }

    /// The app `query` names.
    pub fn app(&self, query: &str) -> Result<&App> {
        self.one(query, "app", |target| match target {
            Target::App(app) => Some(app),
            Target::Device(_) => None,
        })
    }

    /// The one thing `query` names among those `pick` takes, which `wanted`
    /// puts in words. `out` and `in` are the defaults, and `out:`, `in:` and
    /// `app:` before a name narrow it to one kind.
    fn one<'a, T: Copy>(
        &'a self,
        query: &str,
        wanted: &str,
        pick: impl Fn(Target<'a>) -> Option<T>,
    ) -> Result<T> {
        let (only, asked) = match query {
            "out" => (Some(Scope::Device(Kind::Output)), ""),
            "in" => (Some(Scope::Device(Kind::Input)), ""),
            _ => [
                ("out:", Scope::Device(Kind::Output)),
                ("in:", Scope::Device(Kind::Input)),
                ("app:", Scope::App),
            ]
            .into_iter()
            .find_map(|(prefix, scope)| Some((Some(scope), query.strip_prefix(prefix)?)))
            .unwrap_or((None, query)),
        };
        if let (Some(Scope::Device(kind)), "") = (only, asked) {
            let device = self.default(kind).ok_or_else(|| {
                anyhow!("there is no default {} for `{query}` to mean", kind.word())
            })?;
            return pick(Target::Device(device)).ok_or_else(|| {
                anyhow!(
                    "`{query}` is an {}, and this takes an {wanted}",
                    kind.word()
                )
            });
        }
        // Every name holds the empty one, which would fit whatever is there.
        if asked.is_empty() {
            bail!(
                "`{query}` names nothing: give a name `{} list` prints",
                env!("CARGO_PKG_NAME")
            );
        }

        let mut all: Vec<(Target<'a>, Fit)> = Vec::new();
        for device in self.outputs.iter().chain(&self.inputs) {
            if only.is_none_or(|scope| scope == Scope::Device(device.kind))
                && let Some(fit) = fit(asked, &device.name, &device.label)
            {
                all.push((Target::Device(device), fit));
            }
        }
        for app in &self.apps {
            if only.is_none_or(|scope| scope == Scope::App)
                && let Some(fit) = fit(asked, &app.id, &app.name)
            {
                all.push((Target::App(app), fit));
            }
        }

        let taken: Vec<(T, Target<'a>, Fit)> = all
            .iter()
            .filter_map(|(target, fit)| Some((pick(*target)?, *target, *fit)))
            .collect();
        let Some(best) = taken.iter().map(|(_, _, fit)| *fit).min() else {
            // It may still name something, of a kind this does not take.
            if let Some((other, _)) = all.iter().min_by_key(|(_, fit)| *fit) {
                bail!(
                    "`{}` is an {}, and this takes an {wanted}",
                    other.shown(),
                    other.kind()
                );
            }
            bail!(
                "no {wanted} is called `{query}`: `{} list` prints every name",
                env!("CARGO_PKG_NAME")
            );
        };
        let closest: Vec<&(T, Target<'a>, Fit)> =
            taken.iter().filter(|(_, _, fit)| *fit == best).collect();
        match closest.as_slice() {
            [(one, _, _)] => Ok(*one),
            several => {
                let width = several
                    .iter()
                    .map(|(_, target, _)| target.handle().chars().count())
                    .max()
                    .unwrap_or(0);
                // An app's handle already ends in its name, so only a device gets its label beside it.
                let lines: Vec<String> = several
                    .iter()
                    .map(|(_, target, _)| match target {
                        Target::Device(device) => {
                            format!("  {:width$}   {}", target.handle(), device.label)
                        }
                        Target::App(_) => format!("  {}", target.handle()),
                    })
                    .collect();
                bail!(
                    "`{query}` fits more than one, so use one of these, quoted where it has a space:\n{}",
                    lines.join("\n")
                )
            }
        }
    }
}

/// How well a name fits what was asked for, the best first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    Whole,
    WholeButCase,
    Part,
}

/// How `asked` fits a thing with an `exact` name, which is only ever taken
/// whole, and a `shown` one, which people read and may give a part of. An
/// exact name given whole must never land on another thing that contains it.
fn fit(asked: &str, exact: &str, shown: &str) -> Option<Fit> {
    if asked == exact || asked == shown {
        return Some(Fit::Whole);
    }
    let (asked, exact, shown) = (
        asked.to_lowercase(),
        exact.to_lowercase(),
        shown.to_lowercase(),
    );
    if asked == exact || asked == shown {
        Some(Fit::WholeButCase)
    } else {
        shown.contains(&asked).then_some(Fit::Part)
    }
}

/// `text` as it can go to a terminal: a name comes from another program, and
/// a control character in it would move the cursor or clear the screen.
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() {
                char::REPLACEMENT_CHARACTER
            } else {
                c
            }
        })
        .collect()
}

/// What a prefix on an argument narrows it to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Device(Kind),
    App,
}

fn text(name: &CStr) -> String {
    name.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(kind: Kind, name: &str, label: &str) -> Device {
        Device {
            name: name.to_string(),
            label: label.to_string(),
            volume: Some(50),
            muted: false,
            default: false,
            chosen: false,
            connected: true,
            channels: Vec::new(),
            levelled: false,
            kind,
            index: 0,
            levels: ChannelVolume::empty(),
            balance: None,
            route: String::new(),
        }
    }

    /// A silent app called `name`, filed under its `application.name`.
    fn app(name: &str) -> App {
        App {
            id: format!("application.name:{name}"),
            name: name.to_string(),
            state: AppState::Silent,
            volume: None,
            muted: false,
            output: None,
            identity: None,
            streams: Vec::new(),
            stored_channels: 0,
            stored_balance: None,
        }
    }

    fn mixer(outputs: Vec<Device>, inputs: Vec<Device>, apps: Vec<App>) -> Mixer {
        Mixer {
            outputs,
            inputs,
            apps,
            chosen: Chosen::default(),
            unnamed: Vec::new(),
        }
    }

    /// A desk where the name of one output and of one app is inside a longer
    /// one, and three labels hold `desk`.
    fn desk() -> Mixer {
        mixer(
            vec![
                device(Kind::Output, "alsa_output.desk", "Desk Speakers"),
                device(Kind::Output, "alsa_output.desk.2", "Desk Speakers 2"),
                device(Kind::Output, "alsa_output.tv", "Living Room TV"),
            ],
            vec![device(Kind::Input, "alsa_input.desk", "Desk Microphone")],
            vec![app("radio"), app("radio news")],
        )
    }

    /// The handle of the one thing `query` reaches, `None` when it is refused.
    fn reached(mixer: &Mixer, query: &str) -> Option<String> {
        mixer.find(query).ok().map(|target| target.handle())
    }

    #[test]
    fn every_handle_reaches_its_own_thing_and_no_other() {
        let desk = desk();
        let devices = desk.outputs.iter().chain(&desk.inputs).map(Target::Device);
        for target in devices.chain(desk.apps.iter().map(Target::App)) {
            let handle = target.handle();
            assert_eq!(reached(&desk, &handle), Some(handle));
        }
    }

    #[test]
    fn a_name_given_whole_beats_the_longer_names_it_is_part_of() {
        let desk = desk();
        assert_eq!(
            reached(&desk, "Desk Speakers").as_deref(),
            Some("out:alsa_output.desk")
        );
        assert_eq!(
            reached(&desk, "alsa_output.desk").as_deref(),
            Some("out:alsa_output.desk")
        );
        assert_eq!(
            reached(&desk, "radio").as_deref(),
            Some("app:application.name:radio")
        );
    }

    #[test]
    fn part_of_a_label_or_of_an_app_name_reaches_the_one_thing_it_fits() {
        let desk = desk();
        assert_eq!(
            reached(&desk, "living").as_deref(),
            Some("out:alsa_output.tv")
        );
        assert_eq!(
            reached(&desk, "microphone").as_deref(),
            Some("in:alsa_input.desk")
        );
        assert_eq!(
            reached(&desk, "news").as_deref(),
            Some("app:application.name:radio news")
        );
    }

    #[test]
    fn part_of_a_node_name_or_of_an_app_id_reaches_nothing() {
        let desk = desk();
        for part in [
            "alsa_output",
            "output.tv",
            "out:alsa_output.des",
            "application.name",
            "app:application.name:rad",
        ] {
            assert_eq!(reached(&desk, part), None, "`{part}` reached something");
        }
    }

    #[test]
    fn a_part_that_fits_several_is_refused_with_the_handle_of_each() {
        let desk = desk();
        let refusal = match desk.find("desk") {
            Ok(target) => panic!("`desk` fits three and reached `{}`", target.handle()),
            Err(refusal) => refusal.to_string(),
        };
        for handle in [
            "out:alsa_output.desk",
            "out:alsa_output.desk.2",
            "in:alsa_input.desk",
        ] {
            assert!(
                refusal.contains(handle),
                "`{handle}` is missing from: {refusal}"
            );
        }
        assert!(
            !refusal.contains("out:alsa_output.tv"),
            "a device `desk` does not fit is offered in: {refusal}"
        );
    }

    #[test]
    fn names_that_differ_only_in_case_both_stay_reachable() {
        let studio = mixer(
            vec![
                device(Kind::Output, "alsa_output.a", "Studio"),
                device(Kind::Output, "alsa_output.b", "studio"),
            ],
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(
            reached(&studio, "Studio").as_deref(),
            Some("out:alsa_output.a")
        );
        assert_eq!(
            reached(&studio, "studio").as_deref(),
            Some("out:alsa_output.b")
        );
        assert_eq!(
            reached(&studio, "STUDIO"),
            None,
            "one was picked where two fit alike"
        );
    }

    #[test]
    fn out_and_in_alone_are_the_default_output_and_input() {
        let mut desk = desk();
        assert_eq!(reached(&desk, "out"), None, "there is no default output");
        assert_eq!(reached(&desk, "in"), None, "there is no default input");
        desk.outputs[2].default = true;
        desk.inputs[0].default = true;
        assert_eq!(reached(&desk, "out").as_deref(), Some("out:alsa_output.tv"));
        assert_eq!(reached(&desk, "in").as_deref(), Some("in:alsa_input.desk"));
    }

    #[test]
    fn a_kind_before_a_name_reaches_only_that_kind() {
        let shared = mixer(
            vec![device(Kind::Output, "bluez_output.headset", "Headset")],
            vec![device(Kind::Input, "bluez_input.headset", "Headset")],
            vec![app("Headset")],
        );
        assert_eq!(
            reached(&shared, "Headset"),
            None,
            "one was picked where three share the name"
        );
        assert_eq!(
            reached(&shared, "out:Headset").as_deref(),
            Some("out:bluez_output.headset")
        );
        assert_eq!(
            reached(&shared, "in:Headset").as_deref(),
            Some("in:bluez_input.headset")
        );
        assert_eq!(
            reached(&shared, "app:Headset").as_deref(),
            Some("app:application.name:Headset")
        );
    }

    #[test]
    fn a_name_of_another_kind_than_the_one_asked_for_is_refused() {
        let mut desk = desk();
        desk.outputs[2].default = true;
        assert!(
            desk.app("Living Room TV").is_err(),
            "an output passed for an app"
        );
        assert!(
            desk.app("out").is_err(),
            "the default output passed for an app"
        );
        assert!(
            desk.device("radio", None).is_err(),
            "an app passed for a device"
        );
        assert!(
            desk.device("Desk Microphone", Some(Kind::Output)).is_err(),
            "an input passed for an output"
        );
        assert!(
            desk.device("out", Some(Kind::Input)).is_err(),
            "the default output passed for an input"
        );
        assert!(desk.device("Living Room TV", Some(Kind::Output)).is_ok());
    }

    #[test]
    fn a_name_with_nothing_in_it_is_refused_even_when_one_thing_is_there() {
        let alone = mixer(
            vec![device(Kind::Output, "alsa_output.desk", "Desk Speakers")],
            Vec::new(),
            vec![app("radio")],
        );
        for empty in ["", "app:"] {
            assert_eq!(
                reached(&alone, empty),
                None,
                "`{empty}` reached the only thing there"
            );
        }
        assert!(alone.app("").is_err(), "no name reached the only app");
        assert!(
            alone.device("", Some(Kind::Output)).is_err(),
            "no name reached the only output"
        );
    }
}
