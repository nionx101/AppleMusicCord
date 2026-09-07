//! Minimal Discord Rich Presence IPC client.
//!
//! Written by hand instead of a crate so every activity field Discord accepts
//! (listening type, member-list artist, clickable title and artist) can be sent.
//!
//! The pipe is used strictly request-response on one thread: on Windows a
//! blocking read on a synchronous pipe handle blocks writers on the same pipe,
//! so a background reader would deadlock the client. Liveness is checked with
//! a non-blocking peek instead, which costs nothing while idle.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};

#[cfg(windows)]
type Stream = std::fs::File;
#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;
const MAX_FRAME: usize = 1 << 20;

pub struct Discord {
    stream: Mutex<Stream>,
    alive: AtomicBool,
    nonce: AtomicU64,
    pid: u32,
}

impl Discord {
    /// Try every IPC socket Discord may listen on. Fails fast when it is closed.
    pub fn connect(client_id: &str) -> io::Result<Self> {
        let mut stream = open_any()?;
        write_frame(&mut stream, OP_HANDSHAKE, &json!({ "v": 1, "client_id": client_id }))?;
        let (op, reply) = read_frame(&mut stream)?;
        let evt = reply.get("evt").and_then(Value::as_str).unwrap_or("");
        if op != OP_FRAME || evt != "READY" {
            // A refusal arrives as a CLOSE frame with the reason at the top level.
            let msg = reply
                .pointer("/data/message")
                .or_else(|| reply.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("handshake rejected");
            return Err(io::Error::other(format!("Discord: {msg}")));
        }
        Ok(Self {
            stream: Mutex::new(stream),
            alive: AtomicBool::new(true),
            nonce: AtomicU64::new(1),
            pid: std::process::id(),
        })
    }

    /// Cheap, non-blocking: drains anything Discord pushed (pings) and reports
    /// whether the connection still exists.
    pub fn check_alive(&self) -> bool {
        if !self.alive.load(Ordering::SeqCst) {
            return false;
        }
        let mut stream = self.stream.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match pending(&stream) {
                Pending::Nothing => return true,
                Pending::Closed => break,
                Pending::Data => match read_frame(&mut *stream) {
                    Ok((OP_PING, payload)) => {
                        if write_frame(&mut *stream, OP_PONG, &payload).is_err() {
                            break;
                        }
                    }
                    Ok((OP_CLOSE, _)) | Err(_) => break,
                    Ok(_) => {}
                },
            }
        }
        self.alive.store(false, Ordering::SeqCst);
        false
    }

    /// `None` clears the status. Blocks only for Discord's immediate reply.
    pub fn set_activity(&self, activity: Option<Value>) -> io::Result<()> {
        let nonce = self.nonce.fetch_add(1, Ordering::Relaxed).to_string();
        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": self.pid, "activity": activity },
            "nonce": nonce,
        });
        let mut stream = self.stream.lock().unwrap_or_else(|e| e.into_inner());
        let result = exchange(&mut stream, &payload, &nonce);
        if result.is_err() {
            self.alive.store(false, Ordering::SeqCst);
        }
        let reply = result?;
        if reply.get("evt").and_then(Value::as_str) == Some("ERROR") {
            let msg = reply
                .pointer("/data/message")
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            return Err(io::Error::other(format!("Discord rejected the update: {msg}")));
        }
        #[cfg(debug_assertions)]
        {
            let name = reply.pointer("/data/name").and_then(Value::as_str).unwrap_or("-");
            let details = reply.pointer("/data/details").and_then(Value::as_str).unwrap_or("(cleared)");
            let buttons = reply
                .pointer("/data/buttons")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            crate::log::log(format!("Discord accepted activity: {name} / {details} / buttons={buttons}"));
        }
        Ok(())
    }
}

impl Drop for Discord {
    fn drop(&mut self) {
        if self.alive.load(Ordering::SeqCst) {
            if let Ok(mut s) = self.stream.lock() {
                let _ = write_frame(&mut *s, OP_CLOSE, &json!({}));
            }
        }
    }
}

/// Write one command and wait for the reply carrying our nonce, answering
/// pings and skipping unrelated events on the way.
fn exchange(stream: &mut Stream, payload: &Value, nonce: &str) -> io::Result<Value> {
    write_frame(stream, OP_FRAME, payload)?;
    for _ in 0..16 {
        match read_frame(stream)? {
            (OP_PING, p) => write_frame(stream, OP_PONG, &p)?,
            (OP_CLOSE, _) => return Err(io::Error::other("Discord closed the connection")),
            (OP_FRAME, reply) if reply.get("nonce").and_then(Value::as_str) == Some(nonce) => {
                return Ok(reply);
            }
            _ => {}
        }
    }
    Err(io::Error::other("no reply from Discord"))
}

fn write_frame(w: &mut impl Write, op: u32, payload: &Value) -> io::Result<()> {
    let data = payload.to_string();
    let mut buf = Vec::with_capacity(8 + data.len());
    buf.extend_from_slice(&op.to_le_bytes());
    buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
    buf.extend_from_slice(data.as_bytes());
    w.write_all(&buf)?;
    w.flush()
}

fn read_frame(r: &mut impl Read) -> io::Result<(u32, Value)> {
    let mut header = [0u8; 8];
    r.read_exact(&mut header)?;
    let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::other("frame too large"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok((op, serde_json::from_slice(&body).unwrap_or(Value::Null)))
}

enum Pending {
    Nothing,
    Data,
    Closed,
}

#[cfg(windows)]
fn pending(stream: &Stream) -> Pending {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Pipes::PeekNamedPipe;
    let handle = HANDLE(stream.as_raw_handle());
    let mut available = 0u32;
    // Safety: valid handle, all out-pointers point at live locals or are None.
    let ok = unsafe { PeekNamedPipe(handle, None, 0, None, Some(&mut available), None) };
    match ok {
        Ok(()) if available > 0 => Pending::Data,
        Ok(()) => Pending::Nothing,
        Err(_) => Pending::Closed,
    }
}

#[cfg(unix)]
fn pending(stream: &Stream) -> Pending {
    use std::os::unix::io::AsRawFd;
    let mut fd = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // Safety: one valid pollfd, zero timeout so this never blocks.
    let n = unsafe { libc::poll(&mut fd, 1, 0) };
    if n <= 0 {
        return Pending::Nothing;
    }
    if fd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 && fd.revents & libc::POLLIN == 0 {
        return Pending::Closed;
    }
    // POLLIN: a frame or EOF is ready, read_frame tells which.
    Pending::Data
}

#[cfg(windows)]
fn open_any() -> io::Result<Stream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "Discord is not running");
    for i in 0..10 {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!(r"\\.\pipe\discord-ipc-{i}"))
        {
            Ok(f) => return Ok(f),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[cfg(unix)]
fn open_any() -> io::Result<Stream> {
    use std::path::PathBuf;
    let mut dirs: Vec<PathBuf> = Vec::new();
    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Ok(v) = std::env::var(var) {
            if !v.is_empty() {
                dirs.push(PathBuf::from(v));
            }
        }
    }
    dirs.push(PathBuf::from("/tmp"));
    // Flatpak and Snap builds of Discord keep the socket in a sub-folder.
    let extra: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|d| [d.join("app/com.discordapp.Discord"), d.join("snap.discord")])
        .collect();
    dirs.extend(extra);

    let mut last = io::Error::new(io::ErrorKind::NotFound, "Discord is not running");
    for dir in dirs {
        for i in 0..10 {
            match Stream::connect(dir.join(format!("discord-ipc-{i}"))) {
                Ok(s) => return Ok(s),
                Err(e) => last = e,
            }
        }
    }
    Err(last)
}
