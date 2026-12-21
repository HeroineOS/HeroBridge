//! The daemon: Hyprland's two sockets, fed from HeroWM's event stream.

use std::io::{BufRead, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use fht_compositor_ipc::{Request, Response};

use crate::command::{self, Compositor};
use crate::model::State;
use crate::{events, fht};

pub const STOP: &str = "herobridge-stop";

pub struct Wm(pub PathBuf);

impl Compositor for Wm {
    fn request(&self, r: Request) -> Result<Response, String> {
        fht::request(&self.0, r)
    }
}

pub fn signature() -> String {
    std::env::var("HEROBRIDGE_SIGNATURE")
        .ok()
        .filter(|s| !s.is_empty() && !s.contains('/'))
        .unwrap_or_else(|| "herowm".into())
}

pub fn dir() -> PathBuf {
    fht::runtime_dir().join("hypr").join(signature())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

type Listeners = Arc<Mutex<Vec<UnixStream>>>;

fn bind(path: &Path) -> Result<UnixListener, String> {
    let _ = std::fs::remove_file(path);
    UnixListener::bind(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Runs until HeroWM goes away or `herobridge off`.
pub fn run() -> Result<(), String> {
    let wm = fht::socket().ok_or("HeroWM's IPC socket not found: is HeroWM running?")?;
    let dir = dir();
    if UnixStream::connect(dir.join(".socket.sock")).is_ok() {
        eprintln!("herobridge: already running");
        return Ok(());
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let commands = bind(&dir.join(".socket.sock"))?;
    let listen = bind(&dir.join(".socket2.sock"))?;
    // Tools that look for running instances read this.
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    let _ = std::fs::write(
        dir.join("hyprland.lock"),
        format!("{}\n{display}\n", std::process::id()),
    );

    let mut reader = fht::subscribe(&wm)?;
    let state = Arc::new(Mutex::new(State::default()));
    let listeners: Listeners = Arc::default();

    {
        let listeners = listeners.clone();
        std::thread::spawn(move || {
            for c in listen.incoming().flatten() {
                // A reader that stops reading is dropped, not waited for.
                let _ = c.set_write_timeout(Some(Duration::from_millis(100)));
                lock(&listeners).push(c);
            }
        });
    }
    {
        let state = state.clone();
        let wm = wm.clone();
        let dir = dir.clone();
        std::thread::spawn(move || {
            for c in commands.incoming().flatten() {
                let (state, wm, dir) = (state.clone(), Wm(wm.clone()), dir.clone());
                std::thread::spawn(move || answer(c, &state, &wm, &dir));
            }
        });
    }

    let mut old = lock(&state).view();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let event = serde_json::from_str(&line);
        match event {
            Ok(e) => lock(&state).apply(e),
            Err(e) => eprintln!("herobridge: unknown event from HeroWM (version mismatch?): {e}"),
        }
        // Changes come in bursts: tell listeners once the burst is read.
        if !reader.buffer().is_empty() {
            continue;
        }
        if lock(&state).outputs_stale() {
            if let Ok(Response::Outputs(o)) = fht::request(&wm, Request::Outputs) {
                lock(&state).outputs = o;
            }
        }
        let new = lock(&state).view();
        lock(&state).track_previous(&old, &new);
        for event in events::diff(&old, &new) {
            let line = format!("{event}\n");
            lock(&listeners).retain_mut(|c| c.write_all(line.as_bytes()).is_ok());
        }
        old = new;
    }
    cleanup(&dir);
    Ok(())
}

fn cleanup(dir: &Path) {
    for f in [".socket.sock", ".socket2.sock", "hyprland.lock"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    let _ = std::fs::remove_dir(dir);
}

fn answer(mut c: UnixStream, state: &Mutex<State>, wm: &Wm, dir: &Path) {
    // Clients send one request and then wait, without closing their side.
    let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
    let mut request = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match c.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                request.extend_from_slice(&buf[..n]);
                if n < buf.len() || request.len() > 1 << 20 {
                    break;
                }
            }
        }
    }
    let request = String::from_utf8_lossy(&request);
    if request == STOP {
        let _ = c.write_all(b"ok");
        cleanup(dir);
        std::process::exit(0);
    }
    if request.is_empty() {
        return;
    }
    let reply = command::handle(&request, &mut lock(state), wm);
    let _ = c.write_all(reply.as_bytes());
}

/// Sends a request to the running bridge.
pub fn send(request: &str) -> Result<String, String> {
    let mut c = UnixStream::connect(dir().join(".socket.sock"))
        .map_err(|_| "herobridge isn't running (try `herobridge on`)".to_owned())?;
    c.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
    let mut out = String::new();
    c.read_to_string(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn running() -> bool {
    UnixStream::connect(dir().join(".socket.sock")).is_ok()
}
