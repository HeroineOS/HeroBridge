//! The compositor side: HeroWM's (fht-compositor's) own IPC.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use fht_compositor_ipc::{Request, Response};

/// The compositor's socket: `FHTC_SOCKET_PATH`, else the one in the runtime
/// folder for this Wayland display (for processes not started by it).
pub fn socket() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FHTC_SOCKET_PATH").map(PathBuf::from) {
        if UnixStream::connect(&p).is_ok() {
            return Some(p);
        }
    }
    let dir = runtime_dir();
    let display = std::env::var("WAYLAND_DISPLAY").ok();
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            n.starts_with("fhtc-")
                && n.ends_with(".socket")
                && display
                    .as_ref()
                    .is_none_or(|d| n.ends_with(&format!("-{d}.socket")))
        })
        .filter(|p| UnixStream::connect(p).is_ok())
        .collect();
    found.sort();
    found.pop()
}

pub fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            extern "C" {
                fn getuid() -> u32;
            }
            PathBuf::from(format!("/run/user/{}", unsafe { getuid() }))
        })
}

fn send(stream: &mut UnixStream, req: &Request) -> Result<(), String> {
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    stream.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

/// One request and its answer.
pub fn request(path: &PathBuf, req: Request) -> Result<Response, String> {
    let mut s = UnixStream::connect(path).map_err(|e| format!("HeroWM isn't answering: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    send(&mut s, &req)?;
    let mut line = String::new();
    BufReader::new(s)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    match serde_json::from_str(&line)
        .map_err(|e| format!("unexpected answer from HeroWM (version mismatch?): {e}"))?
    {
        Response::Error(e) => Err(e),
        r => Ok(r),
    }
}

/// The event stream.
pub fn subscribe(path: &PathBuf) -> Result<BufReader<UnixStream>, String> {
    let mut s = UnixStream::connect(path).map_err(|e| e.to_string())?;
    send(&mut s, &Request::Subscribe)?;
    Ok(BufReader::new(s))
}
