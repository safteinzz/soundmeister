//! One blocking connection to the PulseAudio socket that PipeWire serves.
//!
//! A command is written and its answer read before the next one goes out, so
//! there is no reactor and no thread. Whatever the server sends unasked while
//! an answer is awaited is dropped.

use std::env;
use std::ffi::CString;
use std::fmt;
use std::io::{BufRead, BufReader, Cursor, ErrorKind, Read};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use pulseaudio::protocol::stream::StreamFlags;
use pulseaudio::protocol::{
    self, AuthParams, AuthReply, ChannelMap, ChannelVolume, ClientInfo, Command, CommandReply,
    CommandTag, CreatePlaybackStreamReply, CreateRecordStreamReply, MoveStreamParams,
    PlaybackStreamParams, Props, ProtocolError, PulseError, RecordStreamParams, SampleSpec,
    ServerInfo, SetClientNameReply, SetDeviceMuteParams, SetDeviceVolumeParams,
    SetStreamMuteParams, SetStreamVolumeParams, SinkInfo, SinkInputInfo, SourceInfo,
    SourceOutputInfo, SubscriptionMask, TagStructReader,
};

use crate::mixer::Kind;

/// How long the server gets to answer one command.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

/// Changes come in bursts, one event per stream and device touched. A burst is
/// over once this long passes without an event, and is cut off after `BURST_LIMIT`.
const BURST_GAP: Duration = Duration::from_millis(120);
const BURST_LIMIT: Duration = Duration::from_millis(400);

/// No answer comes near this size, so a longer one means the stream is out of step.
const LARGEST_MESSAGE: u32 = 64 * 1024 * 1024;

/// The channel number of a message that carries a command and no audio.
const COMMAND_CHANNEL: u32 = u32::MAX;

/// How long the cookie a client shows the server is. PipeWire's server reads
/// nothing into the cookie, and still refuses one of any other length.
const COOKIE_LENGTH: usize = 256;

/// A command the server refused, in the server's own words.
#[derive(Debug)]
pub struct Refused(pub PulseError);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the sound server refused: {}", self.0)
    }
}

impl std::error::Error for Refused {}

/// A stream an app has open. The server lists the ones that play and the ones
/// that record apart, and this is what both have.
pub struct OpenStream {
    pub index: u32,
    /// The output it plays on, or the input it records from.
    pub device: u32,
    pub props: Props,
    pub levels: ChannelVolume,
    pub muted: bool,
    pub corked: bool,
}

/// A stream this program opened: its index, and the channel that closes it.
pub struct OwnStream {
    pub index: u32,
    channel: u32,
}

pub struct Conn {
    sock: BufReader<UnixStream>,
    version: u16,
    next_seq: u32,
}

impl Conn {
    /// Connects as this program.
    pub fn open() -> Result<Self> {
        Self::open_as(props(&[("application.name", env!("CARGO_PKG_NAME"))]))
    }

    /// Connects as a client with the properties in `client`, which every
    /// stream opened on the connection then carries too.
    pub fn open_as(client: Props) -> Result<Self> {
        let sock = UnixStream::connect(socket()?).map_err(|_| unreachable())?;
        sock.set_read_timeout(Some(ANSWER_TIMEOUT))
            .map_err(|_| unreachable())?;
        // A user who never ran a PulseAudio program has no cookie file yet.
        let cookie = pulseaudio::cookie_path_from_env()
            .and_then(|path| std::fs::read(path).ok())
            .filter(|cookie| cookie.len() == COOKIE_LENGTH)
            .unwrap_or_else(|| vec![0; COOKIE_LENGTH]);

        let mut conn = Conn {
            sock: BufReader::new(sock),
            version: protocol::MAX_VERSION,
            next_seq: 0,
        };
        let auth: AuthReply = conn.ask(Command::Auth(AuthParams {
            version: protocol::MAX_VERSION,
            supports_shm: false,
            supports_memfd: false,
            cookie,
        }))?;
        conn.version = conn.version.min(auth.version);
        let _: SetClientNameReply = conn.ask(Command::SetClientName(client))?;
        Ok(conn)
    }

    pub fn server(&mut self) -> Result<ServerInfo> {
        self.ask(Command::GetServerInfo)
    }

    pub fn sinks(&mut self) -> Result<Vec<SinkInfo>> {
        self.ask(Command::GetSinkInfoList)
    }

    pub fn sources(&mut self) -> Result<Vec<SourceInfo>> {
        self.ask(Command::GetSourceInfoList)
    }

    /// The programs connected to the server.
    pub fn clients(&mut self) -> Result<Vec<ClientInfo>> {
        self.ask(Command::GetClientInfoList)
    }

    /// The streams that play, or for `Kind::Input` the ones that record.
    pub fn streams(&mut self, kind: Kind) -> Result<Vec<OpenStream>> {
        Ok(match kind {
            Kind::Output => {
                let playing: Vec<SinkInputInfo> = self.ask(Command::GetSinkInputInfoList)?;
                playing
                    .into_iter()
                    .map(|stream| OpenStream {
                        index: stream.index,
                        device: stream.sink_index,
                        props: stream.props,
                        levels: stream.cvolume,
                        muted: stream.muted,
                        corked: stream.corked,
                    })
                    .collect()
            }
            Kind::Input => {
                let recording: Vec<SourceOutputInfo> =
                    self.ask(Command::GetSourceOutputInfoList)?;
                recording
                    .into_iter()
                    .map(|stream| OpenStream {
                        index: stream.index,
                        device: stream.source_index,
                        props: stream.props,
                        levels: stream.cvolume,
                        muted: stream.muted,
                        corked: stream.corked,
                    })
                    .collect()
            }
        })
    }

    pub fn set_sink_volume(&mut self, index: u32, volume: ChannelVolume) -> Result<()> {
        self.tell(Command::SetSinkVolume(SetDeviceVolumeParams {
            device_index: Some(index),
            device_name: None,
            volume,
        }))
    }

    pub fn set_source_volume(&mut self, index: u32, volume: ChannelVolume) -> Result<()> {
        self.tell(Command::SetSourceVolume(SetDeviceVolumeParams {
            device_index: Some(index),
            device_name: None,
            volume,
        }))
    }

    pub fn set_stream_volume(
        &mut self,
        kind: Kind,
        index: u32,
        volume: ChannelVolume,
    ) -> Result<()> {
        let params = SetStreamVolumeParams { index, volume };
        self.tell(match kind {
            Kind::Output => Command::SetSinkInputVolume(params),
            Kind::Input => Command::SetSourceOutputVolume(params),
        })
    }

    pub fn set_sink_mute(&mut self, index: u32, mute: bool) -> Result<()> {
        self.tell(Command::SetSinkMute(SetDeviceMuteParams {
            device_index: Some(index),
            device_name: None,
            mute,
        }))
    }

    pub fn set_source_mute(&mut self, index: u32, mute: bool) -> Result<()> {
        self.tell(Command::SetSourceMute(SetDeviceMuteParams {
            device_index: Some(index),
            device_name: None,
            mute,
        }))
    }

    pub fn set_stream_mute(&mut self, kind: Kind, index: u32, mute: bool) -> Result<()> {
        let params = SetStreamMuteParams { index, mute };
        self.tell(match kind {
            Kind::Output => Command::SetSinkInputMute(params),
            Kind::Input => Command::SetSourceOutputMute(params),
        })
    }

    pub fn set_default_sink(&mut self, name: &str) -> Result<()> {
        self.tell(Command::SetDefaultSink(sendable(name)?))
    }

    pub fn set_default_source(&mut self, name: &str) -> Result<()> {
        self.tell(Command::SetDefaultSource(sendable(name)?))
    }

    /// Moves a stream to the output called `device`, or for `Kind::Input` to
    /// the input. The server takes a move to the default one as "follow the
    /// default again".
    pub fn move_stream(&mut self, kind: Kind, index: u32, device: &str) -> Result<()> {
        let params = MoveStreamParams {
            index: Some(index),
            device_index: None,
            device_name: Some(sendable(device)?),
        };
        self.tell(match kind {
            Kind::Output => Command::MoveSinkInput(params),
            Kind::Input => Command::MoveSourceOutput(params),
        })
    }

    /// Opens a stream that plays on the default output, or for `Kind::Input`
    /// records from the default input. It is corked, so it exists and no sound
    /// goes through it.
    pub fn open_corked(
        &mut self,
        kind: Kind,
        sample_spec: SampleSpec,
        channel_map: ChannelMap,
        props: Props,
    ) -> Result<OwnStream> {
        let flags = StreamFlags {
            start_corked: true,
            ..Default::default()
        };
        Ok(match kind {
            Kind::Output => {
                let opened: CreatePlaybackStreamReply =
                    self.ask(Command::CreatePlaybackStream(PlaybackStreamParams {
                        sample_spec,
                        channel_map,
                        props,
                        flags,
                        ..Default::default()
                    }))?;
                OwnStream {
                    index: opened.stream_index,
                    channel: opened.channel,
                }
            }
            Kind::Input => {
                let opened: CreateRecordStreamReply =
                    self.ask(Command::CreateRecordStream(RecordStreamParams {
                        sample_spec,
                        channel_map,
                        props,
                        flags,
                        ..Default::default()
                    }))?;
                OwnStream {
                    index: opened.stream_index,
                    channel: opened.channel,
                }
            }
        })
    }

    /// Closes a stream `open_corked` opened for this `kind`.
    pub fn close_stream(&mut self, kind: Kind, stream: &OwnStream) -> Result<()> {
        self.tell(match kind {
            Kind::Output => Command::DeletePlaybackStream(stream.channel),
            Kind::Input => Command::DeleteRecordStream(stream.channel),
        })
    }

    fn ask<T: CommandReply>(&mut self, command: Command) -> Result<T> {
        let seq = self.send(&command)?;
        self.answer(seq, |ts| ts.read())
    }

    fn tell(&mut self, command: Command) -> Result<()> {
        let seq = self.send(&command)?;
        self.answer(seq, |_| Ok(()))
    }

    fn send(&mut self, command: &Command) -> Result<u32> {
        let seq = self.next_seq;
        self.next_seq += 1;
        protocol::write_command_message(self.sock.get_mut(), seq, command, self.version)
            .map_err(broken)?;
        Ok(seq)
    }

    /// Waits until the server reports a change to a device, a stream or a
    /// default, and returns whether one came before `limit` passed. After
    /// the first change it stays for the rest of the burst.
    pub fn changed(&mut self, limit: Option<Duration>) -> Result<bool> {
        self.tell(Command::Subscribe(
            SubscriptionMask::SINK
                | SubscriptionMask::SOURCE
                | SubscriptionMask::SINK_INPUT
                | SubscriptionMask::SOURCE_OUTPUT
                | SubscriptionMask::SERVER,
        ))?;
        // A limit too long to add to the clock is no limit.
        let deadline = limit.and_then(|limit| Instant::now().checked_add(limit));
        let mut burst_end: Option<Instant> = None;
        loop {
            let left = |until: Instant| until.saturating_duration_since(Instant::now());
            let patience = match burst_end {
                Some(end) => Some(left(end).min(BURST_GAP)),
                None => deadline.map(left),
            };
            if !self.arrives(patience)? {
                return Ok(burst_end.is_some());
            }
            let payload = self.payload()?;
            let mut cursor = Cursor::new(payload.as_slice());
            let mut ts = TagStructReader::new(&mut cursor, self.version);
            if matches!(ts.read_enum(), Ok(CommandTag::SubscribeEvent)) && burst_end.is_none() {
                burst_end = Some(Instant::now() + BURST_LIMIT);
            }
        }
    }

    /// Whether a message starts to arrive within `patience`, or ever when it is `None`.
    fn arrives(&mut self, patience: Option<Duration>) -> Result<bool> {
        // No time left is no message, and a zero timeout cannot be set on a socket.
        if patience == Some(Duration::ZERO) {
            return Ok(false);
        }
        let timeout =
            |sock: &UnixStream, wait| sock.set_read_timeout(wait).map_err(|e| broken(e.into()));
        timeout(self.sock.get_ref(), patience)?;
        // `fill_buf` keeps what it read, so running out of time loses no part of
        // a message. A signal such as the one that continues a stopped process
        // interrupts the read, which then starts over.
        let arrived = loop {
            match self.sock.fill_buf() {
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                read => break read.map(|buffer| !buffer.is_empty()),
            }
        };
        timeout(self.sock.get_ref(), Some(ANSWER_TIMEOUT))?;
        match arrived {
            Ok(true) => Ok(true),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(false),
            Ok(false) | Err(_) => Err(broken(ProtocolError::Io(ErrorKind::UnexpectedEof.into()))),
        }
    }

    /// The payload of the next message that carries a command, past the ones that carry audio.
    fn payload(&mut self) -> Result<Vec<u8>> {
        loop {
            let desc = protocol::read_descriptor(&mut self.sock).map_err(broken)?;
            if desc.length > LARGEST_MESSAGE {
                bail!("the sound server sent something this cannot read");
            }
            let mut payload = vec![0; desc.length as usize];
            self.sock
                .read_exact(&mut payload)
                .map_err(|e| broken(e.into()))?;
            if desc.channel == COMMAND_CHANNEL {
                return Ok(payload);
            }
        }
    }

    /// Reads messages until the answer to command `seq`, whose payload `read` then parses.
    fn answer<T>(
        &mut self,
        seq: u32,
        read: impl FnOnce(&mut TagStructReader<'_>) -> Result<T, ProtocolError>,
    ) -> Result<T> {
        loop {
            let payload = self.payload()?;
            let mut cursor = Cursor::new(payload.as_slice());
            let mut ts = TagStructReader::new(&mut cursor, self.version);
            // A tag this protocol version does not know is an event, never an answer.
            let Ok(tag) = ts.read_enum::<CommandTag>() else {
                continue;
            };
            if ts.read_u32().map_err(broken)? != seq {
                continue;
            }
            match tag {
                CommandTag::Reply => return read(&mut ts).map_err(broken),
                CommandTag::Error => {
                    let said: PulseError = ts.read_enum().map_err(broken)?;
                    return Err(Refused(said).into());
                }
                _ => continue,
            }
        }
    }
}

fn unreachable() -> anyhow::Error {
    anyhow!("no sound server to talk to: is `pipewire-pulse` running for this user?")
}

/// The socket of the sound server: the one `PULSE_SERVER` names, else the one
/// under the runtime folder. Only a socket on this machine can be talked to.
fn socket() -> Result<PathBuf> {
    if let Ok(server) = env::var("PULSE_SERVER")
        && !server.is_empty()
    {
        let path = server.strip_prefix("unix:").unwrap_or(&server);
        if !path.starts_with('/') {
            bail!(
                "`PULSE_SERVER` is `{server}`, and only a sound server on this machine can be reached: unset it, or give it a socket as `unix:<path>`"
            );
        }
        return Ok(PathBuf::from(path));
    }
    let folder = match env::var_os("PULSE_RUNTIME_PATH") {
        Some(folder) => PathBuf::from(folder),
        None => {
            PathBuf::from(env::var_os("XDG_RUNTIME_DIR").ok_or_else(unreachable)?).join("pulse")
        }
    };
    Ok(folder.join("native"))
}

/// A property list holding `pairs`. A key or value with a NUL inside cannot be
/// sent, so that pair is left out.
pub fn props(pairs: &[(&str, &str)]) -> Props {
    let mut props = Props::new();
    for (key, value) in pairs {
        if let (Ok(key), Ok(value)) = (CString::new(*key), CString::new(*value)) {
            props.set_bytes(key, value.as_bytes_with_nul());
        }
    }
    props
}

/// The text of property `key`, without the NUL the protocol ends it with.
pub fn prop(props: &Props, key: &str) -> Option<String> {
    let bytes = props.get_bytes(CString::new(key).ok()?)?;
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn sendable(name: &str) -> Result<CString> {
    CString::new(name)
        .map_err(|_| anyhow!("`{}` is not a name a device can have", name.escape_debug()))
}

fn broken(error: ProtocolError) -> anyhow::Error {
    match error {
        ProtocolError::Io(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            anyhow!(
                "the sound server did not answer in {} seconds",
                ANSWER_TIMEOUT.as_secs()
            )
        }
        ProtocolError::Io(_) => {
            anyhow!("the connection to the sound server broke: is `pipewire-pulse` still running?")
        }
        other => anyhow!("the sound server sent something this cannot read ({other})"),
    }
}
