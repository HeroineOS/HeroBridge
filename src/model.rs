//! What HeroWM reports, turned into Hyprland's picture of the desktop.
//!
//! HeroWM has nine workspaces on every monitor; Hyprland numbers workspaces
//! across monitors. So workspace `n` (1-9) of the monitor with id `m` is
//! Hyprland's workspace `m * 9 + n`. As in Hyprland, a workspace "exists" when
//! it has windows or is shown on a monitor.

use std::collections::{BTreeMap, HashMap};

use fht_compositor_ipc as fht;

pub const PER_MONITOR: i64 = 9;

/// The compositor's state as received so far.
#[derive(Default)]
pub struct State {
    pub windows: HashMap<usize, fht::Window>,
    pub workspaces: HashMap<usize, fht::Workspace>,
    pub space: fht::Space,
    pub outputs: HashMap<String, fht::Output>,
    pub layers: Vec<fht::LayerShell>,
    pub focused: Option<usize>,
    /// The workspace shown before the current one (`workspace previous`).
    pub previous: Option<i64>,
    /// Monitor ids, kept for as long as we run.
    ids: Vec<String>,
}

impl State {
    pub fn apply(&mut self, e: fht::Event) {
        use fht::Event as E;
        match e {
            E::Windows(w) => self.windows = w,
            E::FocusedWindowChanged { id } => self.focused = id,
            E::WindowChanged(w) => {
                // A closing window is reported once more, blank, before it goes.
                let blank = w.title.is_none() && w.app_id.is_none();
                let had = |o: &fht::Window| o.title.is_some() || o.app_id.is_some();
                if !(blank && self.windows.get(&w.id).is_some_and(had)) {
                    self.windows.insert(w.id, w);
                }
            }
            E::WindowClosed { id } => {
                self.windows.remove(&id);
            }
            E::Workspaces(w) => self.workspaces = w,
            E::WorkspaceChanged(w) => {
                self.workspaces.insert(w.id, w);
            }
            E::WorkspaceRemoved { id } => {
                self.workspaces.remove(&id);
            }
            E::Space(s) => self.space = s,
            E::LayerShells(l) => self.layers = l,
            // The focused monitor's workspace comes with Space.
            E::ActiveWorkspaceChanged { .. } | E::Disconnect => {}
        }
    }

    pub fn track_previous(&mut self, old: &View, new: &View) {
        if let (Some(o), Some(n)) = (old.focused_monitor(), new.focused_monitor()) {
            if o.active_ws != n.active_ws {
                self.previous = Some(o.active_ws);
            }
        }
    }

    /// Whether the space has a monitor we have no details of yet.
    pub fn outputs_stale(&self) -> bool {
        self.space.monitors.len() != self.outputs.len()
            || self
                .space
                .monitors
                .keys()
                .any(|k| !self.outputs.contains_key(k))
    }

    pub fn view(&mut self) -> View {
        // Give new monitors ids, left to right.
        let mut new: Vec<&String> = self
            .space
            .monitors
            .keys()
            .filter(|n| !self.ids.contains(n))
            .collect();
        new.sort_by_key(|n| (self.outputs.get(*n).map(|o| o.position), (*n).clone()));
        let new: Vec<String> = new.into_iter().cloned().collect();
        self.ids.extend(new);

        let mut v = View::default();
        // HeroWM workspace id -> Hyprland workspace id.
        let mut hid: HashMap<usize, (i64, String, i64)> = HashMap::new();
        for (id, name) in self.ids.iter().enumerate() {
            let Some(m) = self.space.monitors.get(name) else {
                continue;
            };
            let id = id as i64;
            for (i, ws) in m.workspaces.iter().enumerate() {
                hid.insert(*ws, (id * PER_MONITOR + i as i64 + 1, name.clone(), id));
            }
            let o = self.outputs.get(name);
            v.monitors.push(Monitor {
                id,
                name: name.clone(),
                output: o.cloned(),
                active_ws: id * PER_MONITOR + m.active_workspace_idx as i64 + 1,
                focused: m.active,
            });
        }
        for w in self.windows.values() {
            let Some((ws, mon, mon_id)) = hid.get(&w.workspace_id) else {
                continue;
            };
            let origin = self.outputs.get(mon).map(|o| o.position).unwrap_or((0, 0));
            v.windows.insert(
                w.id,
                Window {
                    id: w.id,
                    ws: *ws,
                    monitor: *mon_id,
                    title: w.title.clone().unwrap_or_default(),
                    class: w.app_id.clone().unwrap_or_default(),
                    at: (w.location.0 + origin.0, w.location.1 + origin.1),
                    size: w.size,
                    floating: !w.tiled,
                    // Hyprland: 1 maximized, 2 fullscreen.
                    fullscreen: if w.fullscreened {
                        2
                    } else if w.maximized {
                        1
                    } else {
                        0
                    },
                },
            );
        }
        v.focused = self.focused.filter(|id| v.windows.contains_key(id));
        for (raw, (ws, mon, mon_id)) in &hid {
            let windows: Vec<&Window> = v.windows.values().filter(|w| w.ws == *ws).collect();
            let shown = v.monitors.iter().any(|m| m.active_ws == *ws);
            if windows.is_empty() && !shown {
                continue;
            }
            // The workspace's active window.
            let last = self
                .workspaces
                .get(raw)
                .and_then(|w| {
                    let active = w.active_window_idx?;
                    w.windows.get(active).copied()
                })
                .and_then(|id| v.windows.get(&id))
                .or_else(|| windows.last().copied());
            v.workspaces.insert(
                *ws,
                Workspace {
                    id: *ws,
                    monitor: mon.clone(),
                    monitor_id: *mon_id,
                    windows: windows.len(),
                    fullscreen: windows.iter().any(|w| w.fullscreen > 0),
                    last: last.map(|w| (w.id, w.title.clone())),
                },
            );
        }
        v.layers = self
            .layers
            .iter()
            .map(|l| (l.namespace.clone(), l.output.clone(), l.layer.clone() as u8))
            .collect();
        v
    }

    /// HeroWM's id of Hyprland workspace `n`.
    pub fn raw_workspace(&self, n: i64) -> Option<usize> {
        if n < 1 {
            return None;
        }
        let name = self.ids.get(((n - 1) / PER_MONITOR) as usize)?;
        self.space
            .monitors
            .get(name)?
            .workspaces
            .get(((n - 1) % PER_MONITOR) as usize)
            .copied()
    }
}

#[derive(Default, Clone)]
pub struct View {
    pub monitors: Vec<Monitor>,
    pub workspaces: BTreeMap<i64, Workspace>,
    pub windows: BTreeMap<usize, Window>,
    pub focused: Option<usize>,
    /// (namespace, monitor, layer)
    pub layers: Vec<(String, String, u8)>,
}

impl View {
    pub fn focused_monitor(&self) -> Option<&Monitor> {
        self.monitors
            .iter()
            .find(|m| m.focused)
            .or_else(|| self.monitors.first())
    }

    pub fn active_window(&self) -> Option<&Window> {
        self.windows.get(&self.focused?)
    }
}

#[derive(Clone)]
pub struct Monitor {
    pub id: i64,
    pub name: String,
    pub output: Option<fht::Output>,
    pub active_ws: i64,
    pub focused: bool,
}

#[derive(Clone)]
pub struct Workspace {
    pub id: i64,
    pub monitor: String,
    pub monitor_id: i64,
    pub windows: usize,
    pub fullscreen: bool,
    pub last: Option<(usize, String)>,
}

#[derive(Clone, PartialEq)]
pub struct Window {
    pub id: usize,
    pub ws: i64,
    pub monitor: i64,
    pub title: String,
    pub class: String,
    pub at: (i32, i32),
    pub size: (u32, u32),
    pub floating: bool,
    pub fullscreen: u8,
}

/// The "address" Hyprland tools tell windows apart by (never 0).
pub fn address(id: usize) -> u64 {
    (id as u64 + 1) << 4
}
