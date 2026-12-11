//! Endpoint changes and activity on PulseAudio (PipeWire through pipewire-pulse), in place of
//! IMMNotificationClient and IAudioMeterInformation.
//!
//! `DeviceWatcher` subscribes to the server's device and server events and calls back when the
//! listed names or the defaults changed (not on volume or state changes, as on Windows). The
//! `ActiveEndpointTracker` records a level-meter stream (the server's peak detection, as
//! pavucontrol's meters) from every output a stream plays to (every input for `Flow::Capture`), lists
//! them again on device and stream events, and gives the loudest peak of each
//! 250 ms of every endpoint to the same `Selector`. Both reconnect every 2 s while the server is away.
use super::{ActiveEndpointTracker, Flow, Selector, TrackerState, POLL_INTERVAL};
use crate::devices::{Devices, LOOPBACK_SUFFIX};
use crate::pulse::{self, Conn, COMMAND_CHANNEL};
use pulseaudio::protocol::{Command, SinkInputInfoList, SubscriptionMask};
use std::ffi::CString;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How often a lost server is tried again
const RETRY: Duration = Duration::from_secs(2);
/// The level meters' rate: one peak per poll
const PEAK_RATE: u32 = 4;

/// What a change is told for: the names and the defaults
fn names(d: &Devices) -> (Vec<&str>, Vec<&str>, Option<&str>, Option<&str>) {
    let inputs = d.inputs.iter().map(|i| i.name.as_str()).collect();
    (inputs, d.loopbacks.iter().map(|i| i.name.as_str()).collect(), d.default_input.as_deref(), d.default_loopback.as_deref())
}

/// A connection subscribed to the device and server events, and the devices then
fn subscribe(mask: SubscriptionMask) -> Result<(Conn, Devices), String> {
    let mut conn = Conn::connect()?.ok_or("no sound server")?;
    conn.ack(Command::Subscribe(mask))?;
    let devices = pulse::listing(&mut conn)?.1;
    Ok((conn, devices))
}

/// Calls `on_change` (from its own thread: keep it short) while it lives
pub struct DeviceWatcher {
    stop: Option<mpsc::Sender<()>>,
    /// The connection being waited on, shut down to end the wait at once
    socket: Arc<Mutex<Option<UnixStream>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DeviceWatcher {
    pub fn start(on_change: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let mask = SubscriptionMask::SINK | SubscriptionMask::SOURCE | SubscriptionMask::SERVER;
        let (conn, devices) = subscribe(mask)?;
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let socket = Arc::new(Mutex::new(Some(conn.sock.try_clone().map_err(|e| e.to_string())?)));
        let slot = socket.clone();
        let thread = std::thread::Builder::new().name("audio-device-watcher".into()).spawn(move || {
            let stopped = || !matches!(stop_rx.try_recv(), Err(TryRecvError::Empty));
            let mut conn = Some(conn);
            let mut last = devices;
            loop {
                if let Some(c) = conn.as_mut() {
                    // returns when the server went away or Drop shut the socket
                    while let Ok(Some(channel)) = c.next(None) {
                        if channel != COMMAND_CHANNEL || !matches!(c.command(), Some(Command::SubscribeEvent(_))) {
                            continue;
                        }
                        let Ok((_, now)) = pulse::listing(c) else { break };
                        if names(&now) != names(&last) {
                            on_change();
                        }
                        last = now;
                    }
                    conn = None;
                    if stopped() {
                        break;
                    }
                    // the devices went with the server
                    last = Devices::default();
                    on_change();
                }
                if !matches!(stop_rx.recv_timeout(RETRY), Err(RecvTimeoutError::Timeout)) {
                    break;
                }
                let Ok((c, now)) = subscribe(mask) else { continue };
                {
                    let mut slot = slot.lock().unwrap();
                    if stopped() {
                        break;
                    }
                    *slot = c.sock.try_clone().ok();
                }
                if names(&now) != names(&last) {
                    on_change();
                }
                (conn, last) = (Some(c), now);
            }
        }).map_err(|e| e.to_string())?;
        Ok(Self { stop: Some(stop_tx), socket, thread: Some(thread) })
    }
}

impl Drop for DeviceWatcher {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(s) = self.socket.lock().unwrap().take() {
            let _ = s.shutdown(Shutdown::Both);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// An endpoint's level: its name, its source, its meter stream and the loudest peak since the last poll
struct Meter {
    name: String,
    source: CString,
    channel: Option<u32>,
    peak: f32,
}

/// The endpoints of `flow` now, in the listing's order (the selector takes the first of equally
/// loud ones), the meters already open kept. An output is metered only while a stream plays to it
/// (its peak is 0 otherwise): a meter on an idle output keeps PipeWire from suspending the device,
/// and PipeWire tells no event when such a sink goes idle.
fn list_meters(conn: &mut Conn, flow: Flow, meters: &mut Vec<Meter>) -> Result<(), String> {
    let (endpoints, _) = pulse::listing(conn)?;
    let playing: Vec<u32> = match flow {
        Flow::Render => conn.request::<SinkInputInfoList>(Command::GetSinkInputInfoList)?.iter().filter(|i| !i.corked).map(|i| i.sink_index).collect(),
        Flow::Capture => vec![],
    };
    let mut listed = vec![];
    for e in endpoints.into_iter().filter(|e| e.loopback == (flow == Flow::Render)) {
        let name = e.name.strip_suffix(LOOPBACK_SUFFIX).unwrap_or(&e.name).to_string();
        let mut meter = match meters.iter().position(|m| m.source == e.source) {
            Some(i) => Meter { name, ..meters.swap_remove(i) },
            None => Meter { name, source: e.source, channel: None, peak: 0.0 },
        };
        let wanted = flow == Flow::Capture || playing.contains(&e.index);
        if !wanted {
            if let Some(c) = meter.channel.take() {
                let _ = conn.ack(Command::DeleteRecordStream(c));
            }
        } else if meter.channel.is_none() {
            meter.channel = conn.record(&meter.source, PEAK_RATE, pulseaudio::protocol::ChannelMap::mono(), POLL_INTERVAL, true).ok();
        }
        listed.push(meter);
    }
    for c in std::mem::replace(meters, listed).into_iter().filter_map(|m| m.channel) {
        let _ = conn.ack(Command::DeleteRecordStream(c));
    }
    Ok(())
}

/// Tracks on `conn` until the tracker stops (true) or the connection fails (false)
fn track(conn: &mut Conn, flow: Flow, state: &(Mutex<TrackerState>, Condvar), selector: &mut Selector, started: Instant,
         on_change: &dyn Fn(Option<String>)) -> bool {
    let mask = if flow == Flow::Render { SubscriptionMask::SINK | SubscriptionMask::SINK_INPUT } else { SubscriptionMask::SOURCE };
    let mut meters = vec![];
    if conn.ack(Command::Subscribe(mask)).is_err() || list_meters(conn, flow, &mut meters).is_err() {
        return false;
    }
    let mut polled = Instant::now();
    loop {
        if state.0.lock().unwrap().stop {
            return true;
        }
        match conn.next(Some(POLL_INTERVAL)) {
            Err(_) => return false,
            Ok(None) => {}
            Ok(Some(COMMAND_CHANNEL)) => match conn.command() {
                Some(Command::SubscribeEvent(_)) => {
                    if list_meters(conn, flow, &mut meters).is_err() {
                        return false;
                    }
                }
                Some(Command::RecordStreamKilled(c)) => meters.iter_mut().filter(|m| m.channel == Some(c)).for_each(|m| m.channel = None),
                _ => {}
            },
            Ok(Some(c)) => {
                if let (Some(m), Some(data)) = (meters.iter_mut().find(|m| m.channel == Some(c)), conn.samples()) {
                    m.peak = data.iter().map(|&b| f32::from_le_bytes(b).abs()).fold(m.peak, f32::max);
                }
            }
        }
        if polled.elapsed() < POLL_INTERVAL {
            continue;
        }
        polled = Instant::now();
        let paused = state.0.lock().unwrap().paused;
        if !paused {
            let peaks: Vec<(String, f64)> = meters.iter().map(|m| (m.name.clone(), m.peak as f64)).collect();
            let before = selector.current.clone();
            let selected = selector.update(&peaks, started.elapsed().as_secs_f64());
            state.0.lock().unwrap().current = selected.clone();
            if selected != before {
                on_change(selected);
            }
        }
        meters.iter_mut().for_each(|m| m.peak = 0.0);
    }
}

impl ActiveEndpointTracker {
    pub fn start(flow: Flow, on_change: impl Fn(Option<String>) + Send + 'static) -> Self {
        let state = Arc::new((Mutex::new(TrackerState { stop: false, paused: false, current: None }), Condvar::new()));
        let s = state.clone();
        let thread = std::thread::Builder::new().name("active-endpoint-tracker".into()).spawn(move || {
            let started = Instant::now();
            let mut selector = Selector::default();
            let (lock, wake) = &*s;
            loop {
                if let Ok(Some(mut conn)) = Conn::connect() {
                    if track(&mut conn, flow, &s, &mut selector, started, &on_change) {
                        break;
                    }
                }
                let st = lock.lock().unwrap();
                let (st, _) = wake.wait_timeout_while(st, RETRY, |st| !st.stop).unwrap();
                if st.stop {
                    break;
                }
            }
        }).ok();
        Self { state, thread }
    }
}
