//! A blocking client of the PulseAudio native protocol, which PulseAudio serves and PipeWire serves
//! through pipewire-pulse: one socket per user and no libpulse, so a system without a sound server
//! (or without libpulse) only has no devices. Shared by `devices` and `endpoints` on Linux.
//!
//! The devices are named by their descriptions, as the Windows friendly names are; a description
//! that more than one device of a kind has gets the device's unique server name added. A loopback
//! is the monitor of an output.
use crate::devices::{DeviceInfo, Devices, LOOPBACK_SUFFIX};
use pulseaudio::protocol::{self, ChannelMap, Command, CommandReply, TagStructReader};
use std::ffi::{CStr, CString};
use std::io::{self, Cursor, Read};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// How long a reply may take (a server that hangs must not hang the caller)
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// A packet larger than this is not from a sound server (PulseAudio's own frame limit)
const MAX_PACKET: usize = 16 * 1024 * 1024;
/// The channel of a command packet (every other channel is a stream's audio)
pub const COMMAND_CHANNEL: u32 = u32::MAX;

pub struct Conn {
    pub sock: UnixStream,
    version: u16,
    seq: u32,
    timeout: Option<Duration>,
    /// The last packet read (in 4-byte words, so that f32 samples are read where they lie)
    buf: Vec<[u8; 4]>,
    len: usize,
}

/// `out` filled; false when the timeout passed before its first byte. A packet once begun is read
/// to its end (an error when the server stalls in it for REPLY_TIMEOUT).
fn read_full(sock: &mut UnixStream, out: &mut [u8], may_time_out: bool) -> io::Result<bool> {
    let mut got = 0;
    let begun = std::time::Instant::now();
    while got < out.len() {
        match sock.read(&mut out[got..]) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the sound server closed the connection")),
            Ok(n) => got += n,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) && got == 0 && may_time_out => {
                return Ok(false)
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) && begun.elapsed() < REPLY_TIMEOUT => {}
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

impl Conn {
    /// The server named by the environment ($PULSE_SERVER, $PULSE_RUNTIME_PATH, $XDG_RUNTIME_DIR);
    /// None when there is none
    pub fn connect() -> Result<Option<Self>, String> {
        // shortcut: only a local socket, found as the pulseaudio crate finds it (no client.conf, no
        // remote server), enough for desktop sessions; read client.conf if a session's server is missed
        let Some(path) = pulseaudio::socket_path_from_env() else { return Ok(None) };
        let sock = UnixStream::connect(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut conn = Conn { sock, version: protocol::MAX_VERSION, seq: 0, timeout: None, buf: vec![], len: 0 };
        let cookie = pulseaudio::cookie_path_from_env().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        let auth = protocol::AuthParams { version: protocol::MAX_VERSION, supports_shm: false, supports_memfd: false, cookie };
        let reply: protocol::AuthReply = conn.request(Command::Auth(auth))?;
        conn.version = reply.version.min(protocol::MAX_VERSION);
        if conn.version < protocol::MIN_VERSION {
            return Err(format!("the sound server speaks protocol {}, too old", conn.version));
        }
        let mut props = protocol::Props::new();
        props.set(protocol::Prop::ApplicationName, c"VRCT");
        let _: protocol::SetClientNameReply = conn.request(Command::SetClientName(props))?;
        Ok(Some(conn))
    }

    /// The next packet into `bytes`/`samples`: its channel (COMMAND_CHANNEL for a command), None
    /// when `timeout` passed first (None waits for ever)
    pub fn next(&mut self, timeout: Option<Duration>) -> io::Result<Option<u32>> {
        if self.timeout != timeout {
            self.sock.set_read_timeout(timeout)?;
            self.timeout = timeout;
        }
        let mut header = [0; protocol::DESCRIPTOR_SIZE];
        if !read_full(&mut self.sock, &mut header, true)? {
            return Ok(None);
        }
        let desc = protocol::read_descriptor(&mut &header[..]).map_err(io::Error::other)?;
        self.len = desc.length as usize;
        if self.len > MAX_PACKET {
            return Err(io::Error::other(format!("a packet of {} bytes from the sound server", self.len)));
        }
        self.buf.resize(self.len.div_ceil(4), [0; 4]);
        read_full(&mut self.sock, &mut self.buf.as_flattened_mut()[..self.len], false)?;
        Ok(Some(desc.channel))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.buf.as_flattened()[..self.len]
    }

    /// The last packet as 4-byte samples; None when it does not hold whole samples
    pub fn samples(&self) -> Option<&[[u8; 4]]> {
        (self.len % 4 == 0).then(|| &self.buf[..self.len / 4])
    }

    /// The last packet as a command from the server (None when it is not one this client reads)
    pub fn command(&self) -> Option<Command> {
        Command::read_tag_prefixed(&mut Cursor::new(self.bytes()), self.version).ok().map(|(_, c)| c)
    }

    /// Sends `command` and reads until its reply, whose payload starts at the returned offset of
    /// `bytes`. What comes meanwhile (audio, events) is dropped: a reply already reflects the events
    /// sent before it.
    fn roundtrip(&mut self, command: Command) -> Result<usize, String> {
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        protocol::write_command_message(&mut self.sock, seq, &command, self.version).map_err(|e| e.to_string())?;
        loop {
            match self.next(Some(REPLY_TIMEOUT)).map_err(|e| e.to_string())? {
                None => return Err("the sound server did not reply".into()),
                Some(COMMAND_CHANNEL) => {}
                Some(_) => continue,
            }
            let mut cursor = Cursor::new(self.bytes());
            match Command::read_tag_prefixed(&mut cursor, self.version) {
                Ok((s, Command::Reply)) if s == seq => return Ok(cursor.position() as usize),
                Ok((s, Command::Error(e))) if s == seq => return Err(format!("the sound server refused: {e:?}")),
                _ => {}
            }
        }
    }

    pub fn request<T: CommandReply>(&mut self, command: Command) -> Result<T, String> {
        let at = self.roundtrip(command)?;
        let mut payload = &self.bytes()[at..];
        T::read(&mut TagStructReader::new(&mut payload, self.version), self.version).map_err(|e| e.to_string())
    }

    /// For a command whose reply is empty
    pub fn ack(&mut self, command: Command) -> Result<(), String> {
        self.roundtrip(command).map(|_| ())
    }

    /// Records `source` (a server device name) in f32 at `rate` with `map`'s channels. `peak`: one
    /// value per 1/`rate` s, the peak of that time (what level meters read), and the source may
    /// still suspend. Returns the stream's channel.
    pub fn record(&mut self, source: &CStr, rate: u32, map: ChannelMap, fragment: Duration, peak: bool) -> Result<u32, String> {
        let spec = protocol::SampleSpec { format: protocol::SampleFormat::Float32Le, channels: map.num_channels(), sample_rate: rate };
        let mut props = protocol::Props::new();
        props.set(protocol::Prop::MediaName, if peak { c"VRCT level meter" } else { c"VRCT capture" });
        let fragment_size = (spec.channels as f64 * 4.0 * rate as f64 * fragment.as_secs_f64()).max(4.0) as u32;
        let reply: protocol::CreateRecordStreamReply = self.request(Command::CreateRecordStream(protocol::RecordStreamParams {
            sample_spec: spec,
            channel_map: map,
            source_name: Some(source.to_owned()),
            buffer_attr: protocol::stream::BufferAttr { fragment_size, ..Default::default() },
            // a stream stays on its device and ends with it, as a WASAPI stream does
            flags: protocol::stream::StreamFlags { adjust_latency: true, no_move: true, peak_detect: peak, no_inhibit_auto_suspend: peak, ..Default::default() },
            props,
            ..Default::default()
        }))?;
        if reply.sample_spec != spec {
            return Err(format!("the sound server records {:?}, not {spec:?}", reply.sample_spec));
        }
        Ok(reply.channel)
    }
}

/// One listed device: its name as listed, the server's name of the source to record, its rate
/// and channels, and the server's index of the device (the sink of a loopback)
pub struct Endpoint {
    pub name: String,
    pub source: CString,
    pub rate: u32,
    pub map: ChannelMap,
    pub loopback: bool,
    pub index: u32,
}

/// The visible names of devices of one kind, from (description, unique name): the description,
/// with the unique name added when another device has the same description
pub fn visible_names(devices: &[(Option<&CStr>, &CStr)]) -> Vec<String> {
    fn label<'a>((description, name): &(Option<&'a CStr>, &'a CStr)) -> std::borrow::Cow<'a, str> {
        description.map(|d| d.to_string_lossy()).filter(|d| !d.trim().is_empty()).unwrap_or_else(|| name.to_string_lossy())
    }
    devices.iter().map(|d| {
        let shown = label(d);
        if devices.iter().filter(|o| label(o) == shown).count() > 1 { format!("{shown} ({})", d.1.to_string_lossy()) } else { shown.into() }
    }).collect()
}

/// The inputs then the loopbacks, in the server's order, and the devices list
pub fn listing(conn: &mut Conn) -> Result<(Vec<Endpoint>, Devices), String> {
    let server: protocol::ServerInfo = conn.request(Command::GetServerInfo)?;
    let sinks: protocol::SinkInfoList = conn.request(Command::GetSinkInfoList)?;
    let sources: protocol::SourceInfoList = conn.request(Command::GetSourceInfoList)?;
    // a monitor is listed as its output's loopback, not as an input
    let sources: Vec<_> = sources.iter().filter(|s| s.monitor_of_sink_index.is_none()).collect();
    let sinks: Vec<_> = sinks.iter().filter(|s| s.monitor_source_name.is_some()).collect();
    let source_names = visible_names(&sources.iter().map(|s| (s.description.as_deref(), s.name.as_c_str())).collect::<Vec<_>>());
    let sink_names = visible_names(&sinks.iter().map(|s| (s.description.as_deref(), s.name.as_c_str())).collect::<Vec<_>>());
    let mut endpoints = vec![];
    let mut devices = Devices::default();
    for (s, name) in sources.into_iter().zip(source_names) {
        if server.default_source_name.as_deref() == Some(s.name.as_c_str()) {
            devices.default_input = Some(name.clone());
        }
        devices.inputs.push(DeviceInfo { name: name.clone(), sample_rate: s.sample_spec.sample_rate, channels: s.channel_map.num_channels().into() });
        endpoints.push(Endpoint { name, source: s.name.clone(), rate: s.sample_spec.sample_rate, map: s.channel_map, loopback: false, index: s.index });
    }
    for (s, name) in sinks.into_iter().zip(sink_names) {
        let name = format!("{name}{LOOPBACK_SUFFIX}");
        if server.default_sink_name.as_deref() == Some(s.name.as_c_str()) {
            devices.default_loopback = Some(name.clone());
        }
        devices.loopbacks.push(DeviceInfo { name: name.clone(), sample_rate: s.sample_spec.sample_rate, channels: s.channel_map.num_channels().into() });
        let source = s.monitor_source_name.clone().unwrap_or_default();
        endpoints.push(Endpoint { name, source, rate: s.sample_spec.sample_rate, map: s.channel_map, loopback: true, index: s.index });
    }
    Ok((endpoints, devices))
}

#[cfg(test)]
mod tests {
    use super::visible_names;

    #[test]
    fn repeated_descriptions_get_the_unique_name() {
        let names = visible_names(&[
            (Some(c"USB Audio Analog Stereo"), c"alsa_output.usb-A"),
            (Some(c"Built-in Audio"), c"alsa_output.pci"),
            (Some(c"USB Audio Analog Stereo"), c"alsa_output.usb-B"),
            (None, c"bluez_output.X"),
            (Some(c" "), c"null"),
        ]);
        assert_eq!(names, [
            "USB Audio Analog Stereo (alsa_output.usb-A)",
            "Built-in Audio",
            "USB Audio Analog Stereo (alsa_output.usb-B)",
            "bluez_output.X",
            "null",
        ]);
    }
}
