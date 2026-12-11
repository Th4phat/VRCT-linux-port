//! A local HTTP server VRCT starts and owns as a child process (speech.cpp's `serve`, llama.cpp's
//! server): a free port on 127.0.0.1, started without a window, put in a Windows job object
//! so that it dies with VRCT whatever way VRCT ends, and waited for until its health URL answers 200.
//! Linux: the child gets SIGKILL when VRCT ends in any way, a kill included (PR_SET_PDEATHSIG; see `Spawner`).
use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
#[cfg(windows)]
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Between two asks of the health URL
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// One ask of the health URL
const ASK_TIMEOUT: Duration = Duration::from_secs(2);
/// A GPU's first run compiles its kernels
const SPEECH_READY_TIMEOUT: Duration = Duration::from_secs(120);
/// llama.cpp's server on the CPU: PLaMo 3 Translate 0.8B is ready in about 2 s; this leaves room for a slow disk
const LLAMA_READY_TIMEOUT: Duration = Duration::from_secs(60);
/// Starts of llama.cpp's server that lost its port to another process before it could bind it
const BIND_TRIES: usize = 3;

pub struct LocalServer {
    child: Child,
    /// the job object's handle (an integer: a raw handle would make this not `Send`)
    #[cfg(windows)]
    job: usize,
    port: u16,
}

/// A job object that kills its processes when its last handle closes, with `child` in it
#[cfg(windows)]
fn kill_on_close_job(child: &Child) -> Result<usize> {
    unsafe {
        let job: HANDLE = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(std::io::Error::last_os_error()).context("CreateJobObjectW");
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let done = SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(),
                                           std::mem::size_of_val(&info) as u32) != 0
            && AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) != 0;
        if !done {
            let e = std::io::Error::last_os_error();
            CloseHandle(job);
            return Err(e).context("job object");
        }
        Ok(job as usize)
    }
}

#[cfg(windows)]
fn spawn(mut command: Command) -> std::io::Result<Child> {
    command.creation_flags(CREATE_NO_WINDOW).spawn()
}

/// What `spawn` hands to the spawner: the command, and where its child goes
#[cfg(not(windows))]
type SpawnRequest = (Command, std::sync::mpsc::Sender<std::io::Result<Child>>);

#[cfg(not(windows))]
static SPAWNER: std::sync::OnceLock<std::sync::mpsc::Sender<SpawnRequest>> = std::sync::OnceLock::new();

/// Linux: the thread the child servers are forked on. prctl(2): PR_SET_PDEATHSIG's "parent" is the
/// thread that forked the child, not the process, so a child forked on a short-lived thread (the
/// one that waits for the server to be ready) would be killed when that thread ends. One thread that
/// lives as long as the process forks them all: then a child gets SIGKILL when VRCT ends in any way,
/// SIGKILL included, as a Windows job object does.
#[cfg(not(windows))]
pub struct Spawner(std::sync::mpsc::Receiver<SpawnRequest>);

#[cfg(not(windows))]
impl Spawner {
    /// From now on the children wait for `serve` (once per process; a child asked for on the
    /// thread that is to serve, before it does, would wait forever)
    pub fn new() -> Self {
        let (requests, received) = std::sync::mpsc::channel();
        assert!(SPAWNER.set(requests).is_ok(), "one Spawner per process");
        Self(received)
    }

    /// Forks the children asked for, on this thread, until the process ends
    pub fn serve(self) -> ! {
        for (mut command, reply) in self.0 {
            let _ = reply.send(command.spawn());
        }
        unreachable!("SPAWNER keeps the channel open")
    }
}

/// The child, through the Spawner's thread with PR_SET_PDEATHSIG; without a Spawner (the tests)
/// forked here, ended by Drop only
#[cfg(not(windows))]
fn spawn(mut command: Command) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt;
    let Some(spawner) = SPAWNER.get() else { return command.spawn() };
    let parent = std::process::id();
    // SAFETY: between fork and exec only async-signal-safe calls, no allocation
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // VRCT ended before the prctl: no signal would come
            if libc::getppid() as u32 != parent {
                return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
    let (reply, child) = std::sync::mpsc::channel();
    spawner.send((command, reply)).map_err(|_| std::io::Error::other("the spawner is gone"))?;
    child.recv().map_err(|_| std::io::Error::other("the spawner is gone"))?
}

/// The status of `GET http://127.0.0.1:<port><path>` over a plain connection (the system proxy is
/// not involved), None when it cannot be asked
fn http_status(port: u16, path: &str) -> Option<u16> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, ASK_TIMEOUT).ok()?;
    stream.set_read_timeout(Some(ASK_TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(ASK_TIMEOUT)).ok()?;
    stream.write_all(format!("GET {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes()).ok()?;
    // "HTTP/1.x NNN"
    let mut head = [0u8; 12];
    stream.read_exact(&mut head).ok()?;
    std::str::from_utf8(&head).ok()?.strip_prefix("HTTP/1.")?.get(2..)?.trim().parse().ok()
}

impl LocalServer {
    /// Starts `exe` with `args` (`{port}` replaced by a free port; the working folder is the exe's),
    /// its output appended to `log`, and returns once `GET <health_path>` answers 200. An error when
    /// the process ends first (with its exit status) or does not answer within `ready_timeout` (then
    /// it is killed).
    pub fn start(exe: &Path, args: &[String], health_path: &str, ready_timeout: Duration, log: &Path) -> Result<LocalServer> {
        Self::start_with(exe, args, &[], health_path, ready_timeout, log)
    }

    /// `start`, the server getting the environment variables `env` too
    pub fn start_with(exe: &Path, args: &[String], env: &[(&str, &str)], health_path: &str, ready_timeout: Duration,
                      log: &Path) -> Result<LocalServer> {
        // ponytail: another process may take the port between here and the server's bind; the server then ends and the error says so
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("find a free port")?.local_addr()?.port();
        if let Some(parent) = log.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let log_file = std::fs::OpenOptions::new().create(true).append(true).open(log).with_context(|| log.display().to_string())?;
        let mut command = Command::new(exe);
        command
            .args(args.iter().map(|a| a.replace("{port}", &port.to_string())))
            .envs(env.iter().copied())
            .current_dir(exe.parent().unwrap_or(Path::new(".")))
            .stdin(Stdio::null())
            .stdout(log_file.try_clone()?)
            .stderr(log_file);
        let child = spawn(command).with_context(|| format!("start {}", exe.display()))?;
        // from here on a failure drops `server`, which kills the child
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut server = LocalServer { child, #[cfg(windows)] job: 0, port };
        #[cfg(windows)]
        {
            server.job = kill_on_close_job(&server.child)?;
        }
        let deadline = Instant::now() + ready_timeout;
        loop {
            if let Some(status) = server.child.try_wait()? {
                bail!("{} ended before it was ready ({status})", exe.display());
            }
            if http_status(port, health_path) == Some(200) {
                return Ok(server);
            }
            if Instant::now() >= deadline {
                bail!("{} was not ready within {}s", exe.display(), ready_timeout.as_secs());
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The OpenAI-compatible API's base URL
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    /// false once the process has ended
    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// The process id (to see that it is gone)
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn stop(self) {}
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        #[cfg(windows)]
        if self.job != 0 {
            unsafe { CloseHandle(self.job as HANDLE) };
        }
    }
}

/// speech.cpp's `serve` of the GGUF `model` on a free port, ready to answer /v1/audio/transcriptions.
/// `device` is speech.cpp's `--device` ("auto": the first GPU, else the CPU; "cpu").
pub fn start_speech_server(exe: &Path, model: &Path, device: &str, log: &Path) -> Result<LocalServer> {
    // ponytail: 4 threads, measured with VRChat running (it cut the worst-case delay); a CPU with fewer
    // performance cores gains nothing from more, a setting only if a machine shows otherwise
    let args = ["serve".to_string(), model.to_string_lossy().into_owned(), "--port".into(), "{port}".into(), "--device".into(),
                device.into(), "--threads".into(), "4".into()];
    LocalServer::start(exe, &args, "/health", SPEECH_READY_TIMEOUT, log).map_err(|e| anyhow!("speech.cpp server: {e:#}"))
}

/// The first error line llama.cpp wrote to `log` past `offset` ("<time> E <text>": the text)
fn llama_error(log: &Path, offset: u64) -> Option<String> {
    let text = std::fs::read(log).ok()?;
    let text = String::from_utf8_lossy(text.get(offset as usize..)?).into_owned();
    text.lines().find_map(|line| match line.splitn(3, ' ').collect::<Vec<_>>()[..] {
        [_, "E", error] => Some(error.trim().to_string()),
        _ => None,
    })
}

/// LocalServer::start of a llama.cpp server (`args`), started again when another process took its port
/// first (its log says "couldn't bind"); the error of a failed start carries the server's first error line
pub fn start_llama(exe: &Path, args: &[String], ready_timeout: Duration, log: &Path) -> Result<LocalServer> {
    let mut tries = 0;
    loop {
        tries += 1;
        let offset = std::fs::metadata(log).map_or(0, |m| m.len());
        // the server runs on the CPU here, yet its Vulkan backend loads every Vulkan driver at start
        // (79 MB with PLaMo 3 Translate 0.8B, measured): the loader is told to offer none
        let e = match LocalServer::start_with(exe, args, &[("VK_LOADER_DRIVERS_DISABLE", "*")], "/health", ready_timeout, log) {
            Ok(server) => return Ok(server),
            Err(e) => e,
        };
        match llama_error(log, offset) {
            Some(reason) if reason.contains("couldn't bind") && tries < BIND_TRIES => continue,
            Some(reason) => bail!("{reason} ({e:#})"),
            None => return Err(e),
        }
    }
}

/// llama.cpp's server with the GGUF `model` on the CPU on a free port, ready to answer /v1/completions
pub fn start_llama_server(exe: &Path, model: &Path, log: &Path) -> Result<LocalServer> {
    // measured with PLaMo 3 Translate 0.8B Q4_K_M: --no-repack 787 MB instead of 1041 MB; -cram 0 (no
    // prompt cache in RAM) gives the same answer to the same text every time; 3 threads take 13% less
    // CPU time than 4 for the same answers, 33 ms later on a short sentence (memory-bound decoding).
    // ponytail: the GPU (Vulkan) is not offered yet
    let args = ["-m", &model.to_string_lossy(), "--host", "127.0.0.1", "--port", "{port}", "-c", "4096", "-np", "1", "-t", "3",
                "-cram", "0", "--no-repack", "--device", "none", "--no-webui"].map(String::from);
    start_llama(exe, &args, LLAMA_READY_TIMEOUT, log).map_err(|e| anyhow!("llama.cpp server: {e:#}"))
}
