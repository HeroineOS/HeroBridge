//! `hyprctl` requests and dispatchers, mapped to what HeroWM can do. Anything
//! it can't do is answered with an error saying so (and logged), never "ok".

use fht_compositor_ipc::{self as fht, Action, Direction, Request, Response};
use regex_lite::Regex;

use crate::model::{address, State, View, Window, PER_MONITOR};
use crate::query;

/// What the bridge needs of the compositor.
pub trait Compositor {
    fn request(&self, r: Request) -> Result<Response, String>;
    fn action(&self, a: Action) -> Result<(), String> {
        self.request(Request::Action(a)).map(|_| ())
    }
}

fn unsupported(what: &str) -> String {
    format!("herobridge: not supported on HeroWM: {what}")
}

/// Answers one request, a `[[BATCH]]` too.
pub fn handle(raw: &str, state: &mut State, wm: &dyn Compositor) -> String {
    let raw = raw.trim_end_matches(['\0', '\n']);
    if let Some(batch) = raw.strip_prefix("[[BATCH]]") {
        return batch
            .split(';')
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(|c| one(c, state, wm))
            .collect::<Vec<_>>()
            .join("\n\n\n");
    }
    one(raw, state, wm)
}

fn one(raw: &str, state: &mut State, wm: &dyn Compositor) -> String {
    // "flags/command args"; the flags and slash are optional.
    let (flags, cmd) = match raw.split_once('/') {
        Some((f, c)) if f.len() <= 4 && !f.contains(' ') => (f, c),
        _ => ("", raw),
    };
    let json = flags.contains('j');
    let (name, args) = cmd.trim().split_once(' ').unwrap_or((cmd.trim(), ""));
    let args = args.trim();
    let answer = match name {
        "dispatch" => dispatch(args, state, wm).map(|()| "ok".to_owned()),
        "reload" => wm.action(Action::ReloadConfig).map(|()| "ok".to_owned()),
        _ => query(name, json, state, wm),
    };
    answer.unwrap_or_else(|e| {
        eprintln!("herobridge: {raw:?}: {e}");
        e
    })
}

fn query(name: &str, json: bool, state: &mut State, wm: &dyn Compositor) -> Result<String, String> {
    let v = state.view();
    let list = |kind: &str, items: serde_json::Value| {
        if json {
            items.to_string()
        } else {
            items
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|o| query::text(kind, o))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default()
        }
    };
    let single = |kind: &str, o: Option<serde_json::Value>| match o {
        Some(o) if json => o.to_string(),
        Some(o) => query::text(kind, &o),
        None if json => "{}".into(),
        None => "Invalid".into(),
    };
    Ok(match name {
        "monitors" => list("monitor", query::monitors(&v)),
        "workspaces" => list("workspace", query::workspaces(&v)),
        "clients" => list("window", query::clients(&v)),
        "activewindow" => single("window", v.active_window().map(|w| query::window(&v, w))),
        "activeworkspace" => single("workspace", v.focused_monitor().and_then(|m| v.workspaces.get(&m.active_ws)).map(query::workspace)),
        "cursorpos" => match wm.request(Request::CursorPosition)? {
            Response::CursorPosition { x, y } if json => format!("{{\"x\": {}, \"y\": {}}}", x as i64, y as i64),
            Response::CursorPosition { x, y } => format!("{}, {}", x as i64, y as i64),
            _ => return Err("herobridge: unexpected answer".into()),
        },
        "version" => {
            let real = match wm.request(Request::Version)? {
                Response::Version(s) => s,
                _ => String::new(),
            };
            // Tools choose their syntax by the tag.
            let text = format!("HeroBridge {} on HeroWM {real}", env!("CARGO_PKG_VERSION"));
            if json {
                serde_json::json!({ "branch": "", "commit": "", "dirty": false, "commit_message": text, "tag": "v0.45.0", "version": "0.45.0", "flags": [] }).to_string()
            } else {
                format!("Hyprland v0.45.0 compatible: {text}\nTag: v0.45.0")
            }
        }
        "layers" if json => query::layers(&v).to_string(),
        "devices" if json => serde_json::json!({ "mice": [], "keyboards": [], "tablets": [], "touch": [], "switches": [] }).to_string(),
        "binds" if json => "[]".into(),
        "globalshortcuts" => match wm.request(Request::GlobalShortcuts)? {
            Response::GlobalShortcuts(g) => g.iter().map(|g| format!("{}:{} -> {}", g.app_id, g.id, g.description)).collect::<Vec<_>>().join("\n"),
            _ => String::new(),
        },
        _ => return Err(unsupported(&format!("the {name:?} request"))),
    })
}

/// The window a Hyprland selector means ("address:0x..", "class:..", "title:..").
fn find<'a>(v: &'a View, sel: &str) -> Result<&'a Window, String> {
    let none = || format!("herobridge: no window matches {sel:?}");
    let sel = sel.trim();
    if sel.is_empty() || sel == "activewindow" {
        return v.active_window().ok_or_else(none);
    }
    if let Some(a) = sel.strip_prefix("address:") {
        let a = u64::from_str_radix(a.trim_start_matches("0x"), 16).map_err(|_| none())?;
        return v
            .windows
            .values()
            .find(|w| address(w.id) == a)
            .ok_or_else(none);
    }
    if sel == "floating" || sel == "tiled" {
        return v
            .windows
            .values()
            .find(|w| w.floating == (sel == "floating"))
            .ok_or_else(none);
    }
    if sel.starts_with("pid:") || sel.starts_with("tag:") {
        return Err(unsupported(&format!("selecting windows by {sel:?}")));
    }
    let (by_title, pattern) = match sel.split_once(':') {
        Some(("title" | "initialtitle", p)) => (true, p),
        Some(("class" | "initialclass", p)) => (false, p),
        _ => (false, sel),
    };
    let re = Regex::new(&format!("^(?:{pattern})$"))
        .map_err(|e| format!("herobridge: bad pattern {pattern:?}: {e}"))?;
    v.windows
        .values()
        .find(|w| re.is_match(if by_title { &w.title } else { &w.class }))
        .ok_or_else(none)
}

/// A workspace argument as a Hyprland workspace number.
fn workspace_number(arg: &str, v: &View, previous: Option<i64>) -> Result<i64, String> {
    let m = v.focused_monitor().ok_or("herobridge: no monitor")?;
    let base = m.id * PER_MONITOR;
    let here = m.active_ws - base;
    let number = |s: &str| {
        s.parse::<i64>()
            .map_err(|_| unsupported(&format!("workspace {arg:?}")))
    };
    if arg == "previous" {
        return previous.ok_or_else(|| "herobridge: no previous workspace".into());
    }
    // Relative ones stay on the focused monitor.
    if let Some(rest) = arg
        .strip_prefix('m')
        .or_else(|| arg.strip_prefix('r'))
        .filter(|r| r.starts_with(['+', '-']))
    {
        return Ok(base + (here + number(rest)?).clamp(1, PER_MONITOR));
    }
    if let Some(rest) = arg.strip_prefix('e') {
        // Among the workspaces that exist on this monitor, wrapping.
        let ids: Vec<i64> = v
            .workspaces
            .values()
            .filter(|w| w.monitor_id == m.id)
            .map(|w| w.id)
            .collect();
        let at = ids
            .iter()
            .position(|&i| i == m.active_ws)
            .ok_or("herobridge: no active workspace")? as i64;
        return Ok(ids[(at + number(rest)?).rem_euclid(ids.len() as i64) as usize]);
    }
    if arg.starts_with(['+', '-']) {
        return Ok(base + (here + number(arg)?).clamp(1, PER_MONITOR));
    }
    number(arg.strip_prefix("name:").unwrap_or(arg))
}

fn direction(s: &str) -> Result<Direction, String> {
    match s.trim() {
        "l" | "left" => Ok(Direction::Left),
        "r" | "right" => Ok(Direction::Right),
        "u" | "up" => Ok(Direction::Up),
        "d" | "down" => Ok(Direction::Down),
        other => Err(format!("herobridge: {other:?} is not a direction")),
    }
}

/// The monitor name for "NAME", an id, "+1"/"-1" or a direction.
fn monitor_name(v: &View, arg: &str) -> Result<String, String> {
    let n = v.monitors.len() as i64;
    let none = || format!("herobridge: no monitor {arg:?}");
    if arg.starts_with(['+', '-']) && n > 0 {
        let at = v.monitors.iter().position(|m| m.focused).unwrap_or(0) as i64;
        let step: i64 = arg.parse().map_err(|_| none())?;
        return Ok(v.monitors[(at + step).rem_euclid(n) as usize].name.clone());
    }
    v.monitors
        .iter()
        .find(|m| m.name == arg || arg.parse() == Ok(m.id))
        .map(|m| m.name.clone())
        .ok_or_else(none)
}

/// "X Y" for resizing and moving: "exact X Y" sets, else changes.
fn pair(s: &str) -> Result<(bool, i32, i32), String> {
    let exact = s.starts_with("exact ");
    let mut it = s.trim_start_matches("exact ").split_whitespace();
    let mut next = || {
        it.next()
            .and_then(|v| v.parse::<i32>().ok())
            .ok_or_else(|| unsupported(&format!("the size {s:?} (whole pixels only)")))
    };
    Ok((exact, next()?, next()?))
}

fn dispatch(line: &str, state: &mut State, wm: &dyn Compositor) -> Result<(), String> {
    let (name, args) = line.split_once(' ').unwrap_or((line, ""));
    let args = args.trim();
    let v = state.view();
    let id_of = |sel: &str| -> Result<Option<usize>, String> {
        if sel.is_empty() {
            Ok(None)
        } else {
            find(&v, sel).map(|w| Some(w.id))
        }
    };
    let raw_ws = |n: i64, state: &State| {
        state.raw_workspace(n).ok_or_else(|| {
            format!("herobridge: there is no workspace {n} (each monitor has {PER_MONITOR})")
        })
    };
    match name {
        "exec" | "execr" => {
            if args.starts_with('[') {
                return Err(unsupported("window rules in exec"));
            }
            wm.action(Action::RunCommandLine {
                command_line: args.to_owned(),
            })
        }
        "workspace" | "focusworkspaceoncurrentmonitor" => {
            let n = workspace_number(args, &v, state.previous)?;
            let id = raw_ws(n, state)?;
            wm.action(Action::FocusWorkspace { workspace_id: id })
        }
        "movetoworkspace" | "movetoworkspacesilent" => {
            let (ws, sel) = args.split_once(',').unwrap_or((args, ""));
            let n = workspace_number(ws.trim(), &v, state.previous)?;
            let id = raw_ws(n, state)?;
            let window_id = id_of(sel.trim())?;
            wm.action(Action::SendWindowToWorkspace {
                window_id,
                workspace_id: id,
            })?;
            if name == "movetoworkspace" {
                wm.action(Action::FocusWorkspace { workspace_id: id })?;
            }
            Ok(())
        }
        "killactive" => wm.action(Action::CloseWindow {
            window_id: None,
            kill: false,
        }),
        "forcekillactive" => wm.action(Action::CloseWindow {
            window_id: None,
            kill: true,
        }),
        "closewindow" => wm.action(Action::CloseWindow {
            window_id: Some(find(&v, args)?.id),
            kill: false,
        }),
        "killwindow" => wm.action(Action::CloseWindow {
            window_id: Some(find(&v, args)?.id),
            kill: true,
        }),
        "togglefloating" => wm.action(Action::FloatWindow {
            state: None,
            window_id: id_of(args)?,
        }),
        "setfloating" => wm.action(Action::FloatWindow {
            state: Some(true),
            window_id: id_of(args)?,
        }),
        "settiled" => wm.action(Action::FloatWindow {
            state: Some(false),
            window_id: id_of(args)?,
        }),
        "fullscreen" => match args.split_whitespace().next() {
            Some("1") => wm.action(Action::MaximizeWindow {
                state: None,
                window_id: None,
            }),
            _ => wm.action(Action::FullscreenWindow {
                state: None,
                window_id: None,
            }),
        },
        "centerwindow" => wm.action(Action::CenterFloatingWindow { window_id: None }),
        "focuswindow" => wm.action(Action::FocusWindow {
            window_id: find(&v, args)?.id,
        }),
        "movefocus" => wm.action(Action::FocusWindowDirectional {
            direction: direction(args)?,
            workspace_id: None,
        }),
        "swapwindow" => wm.action(Action::SwapWindowDirectional {
            direction: direction(args)?,
            keep_focus: true,
            workspace_id: None,
        }),
        "movewindow" => match args.strip_prefix("mon:") {
            Some(m) => wm.action(Action::SendWindowToOutput {
                window_id: None,
                output_name: monitor_name(&v, m)?,
            }),
            None => wm.action(Action::SwapWindowDirectional {
                direction: direction(args)?,
                keep_focus: true,
                workspace_id: None,
            }),
        },
        "cyclenext" if args.is_empty() => wm.action(Action::FocusNextWindow { workspace_id: None }),
        "cyclenext" if args == "prev" => {
            wm.action(Action::FocusPreviousWindow { workspace_id: None })
        }
        "swapnext" if args.is_empty() => wm.action(Action::SwapWithNextWindow {
            keep_focus: true,
            workspace_id: None,
        }),
        "swapnext" if args == "prev" => wm.action(Action::SwapWithPreviousWindow {
            keep_focus: true,
            workspace_id: None,
        }),
        "focusmonitor" => wm.action(Action::FocusOutput {
            output: monitor_name(&v, args)?,
        }),
        "resizeactive" => {
            let (exact, x, y) = pair(args)?;
            let change = if exact {
                fht::WindowSizeChange::Set {
                    x: Some(x.max(0) as u32),
                    y: Some(y.max(0) as u32),
                }
            } else {
                fht::WindowSizeChange::Change {
                    dx: Some(x),
                    dy: Some(y),
                }
            };
            wm.action(Action::ResizeFloatingWindow {
                window_id: None,
                change,
            })
        }
        "moveactive" => {
            let (exact, x, y) = pair(args)?;
            let change = if exact {
                fht::WindowLocationChange::Set {
                    x: Some(x),
                    y: Some(y),
                }
            } else {
                fht::WindowLocationChange::Change {
                    dx: Some(x),
                    dy: Some(y),
                }
            };
            wm.action(Action::MoveFloatingWindow {
                window_id: None,
                change,
            })
        }
        "splitratio" => {
            let (exact, num) = match args.strip_prefix("exact ") {
                Some(n) => (true, n),
                None => (false, args),
            };
            let n: f64 = num
                .trim()
                .parse()
                .map_err(|_| format!("herobridge: {args:?} is not a ratio"))?;
            let change = if exact {
                fht::MwfactChange::Set { value: n }
            } else {
                fht::MwfactChange::Change { delta: n }
            };
            wm.action(Action::ChangeMwfact {
                workspace_id: None,
                change,
            })
        }
        "layoutmsg" if args == "addmaster" => wm.action(Action::ChangeNmaster {
            workspace_id: None,
            change: fht::NmasterChange::Change { delta: 1 },
        }),
        "layoutmsg" if args == "removemaster" => wm.action(Action::ChangeNmaster {
            workspace_id: None,
            change: fht::NmasterChange::Change { delta: -1 },
        }),
        "dpms" if args == "off" => wm.action(Action::DisableOutputs),
        "exit" => wm.action(Action::Quit),
        _ => Err(unsupported(&format!("dispatch {line}"))),
    }
}
