//! Recording devices on PulseAudio (PipeWire through pipewire-pulse), in place of WASAPI.
//!
//! Names are the server's device descriptions (see `crate::pulse`); a loopback is the monitor of
//! an output, listed as "<output name> [Loopback]" as on Windows. A capture records f32 at the
//! device's rate and gives PCM16 as on Windows: a microphone averaged to mono, a loopback with all
//! its channels.
use super::{push_frames, Capture, Devices, Shared, MAX_BUFFERED_SECONDS};
use crate::pulse::{self, Conn, COMMAND_CHANNEL};
use pulseaudio::protocol::Command;
use std::collections::VecDeque;
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// How much audio a packet carries (WASAPI's shared mode uses 10 ms)
const FRAGMENT: Duration = Duration::from_millis(20);
/// How soon a capture with no audio coming notices it was dropped
const STOP_CHECK: Duration = Duration::from_millis(200);

/// The devices on the sound server now; none without a server
pub fn list() -> Result<Devices, String> {
    match Conn::connect()? {
        Some(mut conn) => Ok(pulse::listing(&mut conn)?.1),
        None => Ok(Devices::default()),
    }
}

impl Capture {
    /// Opens `name` (an input, or "<output> [Loopback]"); None is the default input
    pub fn open(name: Option<&str>) -> Result<Self, String> {
        let mut conn = Conn::connect()?.ok_or("no sound server")?;
        let (endpoints, devices) = pulse::listing(&mut conn)?;
        let name = match name {
            Some(n) => n.to_string(),
            None => devices.default_input.ok_or("no default input device")?,
        };
        let device = endpoints.into_iter().find(|e| e.name == name).ok_or_else(|| format!("no device {name:?}"))?;
        let channel = conn.record(&device.source, device.rate, device.map, FRAGMENT, false)?;
        let device_channels = device.map.num_channels() as usize;
        let mono = !device.loopback;
        let channels = if mono { 1 } else { device_channels as u16 };
        let limit = MAX_BUFFERED_SECONDS * device.rate as usize * channels as usize;
        let shared = Arc::new((Mutex::new(Shared { samples: VecDeque::new(), error: None, stopped: false }), Condvar::new()));
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("audio-capture".into()).spawn(move || {
            let (lock, wake) = &*s;
            let fail = |e: String| {
                lock.lock().unwrap().error = Some(e);
                wake.notify_all();
            };
            // until the Capture is dropped (its sender with it)
            while matches!(stop_rx.try_recv(), Err(TryRecvError::Empty)) {
                match conn.next(Some(STOP_CHECK)) {
                    Err(e) => return fail(e.to_string()),
                    Ok(Some(c)) if c == channel => {
                        let Some(data) = conn.samples() else { return fail("the sound server sent part of a sample".into()) };
                        let mut shared = lock.lock().unwrap();
                        push_frames(data, device_channels, mono, f32::from_le_bytes, &mut shared.samples);
                        let over = shared.samples.len().saturating_sub(limit);
                        shared.samples.drain(..over);
                        wake.notify_all();
                    }
                    Ok(Some(COMMAND_CHANNEL)) => {
                        if matches!(conn.command(), Some(Command::RecordStreamKilled(c)) if c == channel) {
                            return fail("the device was removed".into());
                        }
                    }
                    Ok(_) => {}
                }
            }
        }).map_err(|e| e.to_string())?;
        Ok(Self { sample_rate: device.rate, channels, shared, stop: Some(stop_tx), thread: Some(thread) })
    }
}
