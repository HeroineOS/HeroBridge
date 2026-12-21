//! Hyprland's event lines (`event>>data`), from what changed between two views.

use crate::model::{address, View};

/// Event data is one line.
fn clean(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

pub fn diff(old: &View, new: &View) -> Vec<String> {
    let mut out = Vec::new();
    let mut e = |name: &str, data: String| out.push(format!("{name}>>{data}"));
    let addr = |id: usize| format!("{:x}", address(id));

    for m in new
        .monitors
        .iter()
        .filter(|m| !old.monitors.iter().any(|o| o.name == m.name))
    {
        let desc = m
            .output
            .as_ref()
            .map(|o| format!("{} {} {}", o.make, o.model, o.serial))
            .unwrap_or_default();
        e("monitoradded", m.name.clone());
        e(
            "monitoraddedv2",
            format!("{},{},{}", m.id, m.name, clean(&desc)),
        );
    }
    for id in new
        .workspaces
        .keys()
        .filter(|id| !old.workspaces.contains_key(id))
    {
        e("createworkspace", id.to_string());
        e("createworkspacev2", format!("{id},{id}"));
    }
    for w in new.windows.values() {
        let a = addr(w.id);
        let Some(o) = old.windows.get(&w.id) else {
            e(
                "openwindow",
                format!("{a},{},{},{}", w.ws, clean(&w.class), clean(&w.title)),
            );
            continue;
        };
        if o.ws != w.ws {
            e("movewindow", format!("{a},{}", w.ws));
            e("movewindowv2", format!("{a},{},{}", w.ws, w.ws));
        }
        if o.title != w.title {
            e("windowtitle", a.clone());
            e("windowtitlev2", format!("{a},{}", clean(&w.title)));
        }
        if o.floating != w.floating {
            e(
                "changefloatingmode",
                format!("{a},{}", u8::from(w.floating)),
            );
        }
        if o.fullscreen != w.fullscreen {
            e("fullscreen", u8::from(w.fullscreen > 0).to_string());
        }
    }
    for id in old
        .windows
        .keys()
        .filter(|id| !new.windows.contains_key(id))
    {
        e("closewindow", addr(*id));
    }
    if let Some(n) = new.focused_monitor() {
        match old.focused_monitor() {
            Some(o) if o.name != n.name => {
                e("focusedmon", format!("{},{}", n.name, n.active_ws));
                e("focusedmonv2", format!("{},{}", n.name, n.active_ws));
            }
            Some(o) if o.active_ws != n.active_ws => {
                e("workspace", n.active_ws.to_string());
                e("workspacev2", format!("{0},{0}", n.active_ws));
            }
            _ => {}
        }
    }
    let title = |v: &View| {
        v.active_window()
            .map(|w| (w.id, w.class.clone(), w.title.clone()))
    };
    if title(old) != title(new) {
        match new.active_window() {
            Some(w) => {
                e(
                    "activewindow",
                    format!("{},{}", clean(&w.class), clean(&w.title)),
                );
                e("activewindowv2", addr(w.id));
            }
            None => {
                e("activewindow", ",".into());
                e("activewindowv2", String::new());
            }
        }
    }
    for id in old
        .workspaces
        .keys()
        .filter(|id| !new.workspaces.contains_key(id))
    {
        e("destroyworkspace", id.to_string());
        e("destroyworkspacev2", format!("{id},{id}"));
    }
    for m in old
        .monitors
        .iter()
        .filter(|m| !new.monitors.iter().any(|n| n.name == m.name))
    {
        e("monitorremoved", m.name.clone());
        e("monitorremovedv2", format!("{},{},", m.id, m.name));
    }
    for (event, from, to) in [("openlayer", new, old), ("closelayer", old, new)] {
        let count =
            |v: &View, l: &(String, String, u8)| v.layers.iter().filter(|x| *x == l).count();
        let mut seen: Vec<&(String, String, u8)> = Vec::new();
        for l in &from.layers {
            if !seen.contains(&l) {
                seen.push(l);
                for _ in count(to, l)..count(from, l) {
                    e(event, clean(&l.0));
                }
            }
        }
    }
    out
}
