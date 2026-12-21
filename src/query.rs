//! The answers to `hyprctl` queries, as JSON (`-j`) or text.

use serde_json::{json, Value};

use crate::model::{address, Monitor, View, Window, Workspace};

fn ws_ref(id: i64) -> Value {
    json!({ "id": id, "name": id.to_string() })
}

pub fn window(v: &View, w: &Window) -> Value {
    let focused = v.focused == Some(w.id);
    json!({
        "address": format!("0x{:x}", address(w.id)), "mapped": true, "hidden": false,
        "at": [w.at.0, w.at.1], "size": [w.size.0, w.size.1], "workspace": ws_ref(w.ws),
        "floating": w.floating, "pseudo": false, "monitor": w.monitor,
        "class": w.class, "title": w.title, "initialClass": w.class, "initialTitle": w.title,
        "pid": -1, "xwayland": false, "pinned": false,
        "fullscreen": w.fullscreen, "fullscreenClient": w.fullscreen,
        "grouped": [], "tags": [], "swallowing": "0x0",
        "focusHistoryID": if focused { 0 } else { 1 },
    })
}

pub fn workspace(w: &Workspace) -> Value {
    let (last, title) = w
        .last
        .clone()
        .map(|(id, t)| (format!("0x{:x}", address(id)), t))
        .unwrap_or_else(|| ("0x0".into(), String::new()));
    json!({
        "id": w.id, "name": w.id.to_string(), "monitor": w.monitor, "monitorID": w.monitor_id,
        "windows": w.windows, "hasfullscreen": w.fullscreen,
        "lastwindow": last, "lastwindowtitle": title, "ispersistent": false,
    })
}

fn transform_number(t: fht_compositor_ipc::OutputTransform) -> u8 {
    use fht_compositor_ipc::OutputTransform as T;
    match t {
        T::Normal => 0,
        T::_90 => 1,
        T::_180 => 2,
        T::_270 => 3,
        T::Flipped => 4,
        T::Flipped90 => 5,
        T::Flipped180 => 6,
        T::Flipped270 => 7,
    }
}

pub fn monitor(m: &Monitor) -> Value {
    let o = m.output.as_ref();
    let mode = o.and_then(|o| o.modes.get(o.active_mode_idx?));
    let (w, h) = mode
        .map(|m| m.dimensions)
        .or_else(|| o.map(|o| o.size))
        .unwrap_or((0, 0));
    let (x, y) = o.map(|o| o.position).unwrap_or((0, 0));
    let text =
        |f: fn(&fht_compositor_ipc::Output) -> &String| o.map(|o| f(o).clone()).unwrap_or_default();
    let (make, model, serial) = (text(|o| &o.make), text(|o| &o.model), text(|o| &o.serial));
    let modes: Vec<String> = o
        .map(|o| {
            o.modes
                .iter()
                .map(|m| format!("{}x{}@{:.2}Hz", m.dimensions.0, m.dimensions.1, m.refresh))
                .collect()
        })
        .unwrap_or_default();
    json!({
        "id": m.id, "name": m.name, "description": format!("{make} {model} {serial}").trim(),
        "make": make, "model": model, "serial": serial,
        "width": w, "height": h, "refreshRate": mode.map(|m| m.refresh).unwrap_or(0.0), "x": x, "y": y,
        "activeWorkspace": ws_ref(m.active_ws), "specialWorkspace": { "id": 0, "name": "" },
        "reserved": [0, 0, 0, 0], "scale": o.map(|o| o.scale).unwrap_or(1) as f64,
        "transform": o.map(|o| transform_number(o.transform)).unwrap_or(0),
        "focused": m.focused, "dpmsStatus": true, "vrr": false, "disabled": false, "availableModes": modes,
    })
}

pub fn monitors(v: &View) -> Value {
    v.monitors.iter().map(monitor).collect()
}

pub fn workspaces(v: &View) -> Value {
    v.workspaces.values().map(workspace).collect()
}

pub fn clients(v: &View) -> Value {
    v.windows.values().map(|w| window(v, w)).collect()
}

pub fn layers(v: &View) -> Value {
    let mut out = serde_json::Map::new();
    for m in &v.monitors {
        let mut levels = serde_json::Map::new();
        for level in 0..4u8 {
            let list: Vec<Value> = v.layers.iter().filter(|l| l.1 == m.name && l.2 == level).map(|l| json!({ "address": "0x0", "x": 0, "y": 0, "w": 0, "h": 0, "namespace": l.0 })).collect();
            levels.insert(level.to_string(), Value::Array(list));
        }
        out.insert(m.name.clone(), json!({ "levels": levels }));
    }
    Value::Object(out)
}

fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => u8::from(*b).to_string(),
        v => v.to_string(),
    }
}

/// hyprctl's plain text for one window, workspace or monitor object.
pub fn text(kind: &str, o: &Value) -> String {
    let head = match kind {
        "window" => format!(
            "Window {} -> {}:",
            s(&o["address"]).trim_start_matches("0x"),
            s(&o["title"])
        ),
        "workspace" => format!(
            "workspace ID {} ({}) on monitor {}:",
            o["id"],
            s(&o["name"]),
            s(&o["monitor"])
        ),
        _ => format!(
            "Monitor {} (ID {}):\n\t{}x{}@{:.5} at {}x{}",
            s(&o["name"]),
            o["id"],
            o["width"],
            o["height"],
            o["refreshRate"].as_f64().unwrap_or(0.0),
            o["x"],
            o["y"]
        ),
    };
    let skip: &[&str] = match kind {
        "window" => &["address"],
        "workspace" => &["id", "name", "monitor"],
        _ => &["name", "id", "width", "height", "refreshRate", "x", "y"],
    };
    let mut out = head + "\n";
    for (k, v) in o
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| !skip.contains(&k.as_str()))
    {
        let v = match (k.as_str(), v) {
            ("at" | "size", Value::Array(a)) => a.iter().map(s).collect::<Vec<_>>().join(","),
            ("workspace" | "activeWorkspace" | "specialWorkspace", v) => {
                format!("{} ({})", v["id"], s(&v["name"]))
            }
            (_, Value::Array(a)) => a.iter().map(s).collect::<Vec<_>>().join(" "),
            (_, v) => s(v),
        };
        out.push_str(&format!("\t{k}: {v}\n"));
    }
    out
}
