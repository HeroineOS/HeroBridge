use std::cell::RefCell;
use std::collections::HashMap;

use fht_compositor_ipc::{self as fht, Action, Event, Request, Response};

use crate::command::{handle, Compositor};
use crate::events::diff;
use crate::model::State;

#[derive(Default)]
struct Fake(RefCell<Vec<Action>>);

impl Compositor for Fake {
    fn request(&self, r: Request) -> Result<Response, String> {
        if let Request::Action(a) = r {
            self.0.borrow_mut().push(a);
        }
        Ok(Response::Noop)
    }
}

fn window(id: usize, ws: usize, app: &str) -> fht::Window {
    fht::Window {
        id,
        title: Some(format!("{app} title")),
        app_id: Some(app.into()),
        workspace_id: ws,
        size: (400, 300),
        location: (10, 20),
        fullscreened: false,
        maximized: false,
        tiled: true,
        activated: true,
        focused: false,
    }
}

/// Two monitors; DP-1 (left, focused) has workspaces 100.., DP-2 200..
fn state() -> State {
    let mon = |name: &str, base: usize, active: bool| {
        let workspaces = std::array::from_fn(|i| base + i);
        (
            name.to_owned(),
            fht::Monitor {
                output: name.into(),
                workspaces,
                active_workspace_idx: 0,
                active,
            },
        )
    };
    let output = |name: &str, x: i32| {
        let o = fht::Output {
            name: name.into(),
            make: "m".into(),
            model: "n".into(),
            serial: "s".into(),
            physical_size: None,
            modes: vec![],
            active_mode_idx: None,
            position: (x, 0),
            size: (1920, 1080),
            scale: 1,
            transform: Default::default(),
        };
        (name.to_owned(), o)
    };
    let mut s = State::default();
    s.outputs = HashMap::from([output("DP-2", 1920), output("DP-1", 0)]);
    s.apply(Event::Space(fht::Space {
        monitors: HashMap::from([mon("DP-2", 200, false), mon("DP-1", 100, true)]),
        primary_idx: 0,
        active_idx: 0,
    }));
    s.apply(Event::WindowChanged(window(0, 100, "foot")));
    s.apply(Event::WindowChanged(window(1, 202, "firefox")));
    s.apply(Event::FocusedWindowChanged { id: Some(0) });
    s
}

fn json(s: &mut State, cmd: &str) -> serde_json::Value {
    serde_json::from_str(&handle(&format!("j/{cmd}"), s, &Fake::default())).unwrap()
}

#[test]
fn queries() {
    let mut s = state();
    let m = json(&mut s, "monitors");
    assert_eq!(
        (m[0]["name"].as_str(), m[1]["name"].as_str()),
        (Some("DP-1"), Some("DP-2"))
    );
    assert_eq!(m[1]["activeWorkspace"]["id"], 10);
    let w = json(&mut s, "workspaces");
    let ids: Vec<i64> = w
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [1, 10, 12]);
    let c = json(&mut s, "clients");
    assert_eq!(c[1]["workspace"]["id"], 12);
    assert_eq!(c[1]["at"], serde_json::json!([1930, 20]));
    assert_eq!(json(&mut s, "activewindow")["address"], "0x10");
    assert!(
        handle("/activewindow", &mut s, &Fake::default()).starts_with("Window 10 -> foot title:")
    );
    s.apply(Event::FocusedWindowChanged { id: None });
    assert_eq!(json(&mut s, "activewindow"), serde_json::json!({}));
}

#[test]
fn dispatchers() {
    let mut s = state();
    let wm = Fake::default();
    s.view();
    for c in [
        "/dispatch workspace 12",
        "dispatch workspace +1",
        "dispatch workspace e+1",
        "dispatch focuswindow class:fire.*",
        "dispatch movetoworkspacesilent 3,address:0x10",
    ] {
        assert_eq!(handle(c, &mut s, &wm), "ok", "{c}");
    }
    let got = wm.0.borrow();
    assert_eq!(got[0], Action::FocusWorkspace { workspace_id: 202 });
    assert_eq!(got[1], Action::FocusWorkspace { workspace_id: 101 });
    assert_eq!(got[2], Action::FocusWorkspace { workspace_id: 100 });
    assert_eq!(got[3], Action::FocusWindow { window_id: 1 });
    assert_eq!(
        got[4],
        Action::SendWindowToWorkspace {
            window_id: Some(0),
            workspace_id: 102
        }
    );
}

#[test]
fn says_what_it_cannot_do() {
    let mut s = state();
    let wm = Fake::default();
    for c in [
        "dispatch togglespecialworkspace",
        "keyword general:gaps_in 0",
        "dispatch exec [float] foot",
        "dispatch workspace 19",
        "getoption general:gaps_in",
    ] {
        assert!(handle(c, &mut s, &wm).starts_with("herobridge:"), "{c}");
    }
    assert!(wm.0.borrow().is_empty());
    assert_eq!(
        handle("[[BATCH]]/dispatch killactive;/dispatch nope", &mut s, &wm)
            .lines()
            .next(),
        Some("ok")
    );
}

#[test]
fn events() {
    let mut s = state();
    let old = s.view();
    s.apply(Event::WindowChanged(window(2, 103, "mpv")));
    s.apply(Event::FocusedWindowChanged { id: Some(2) });
    let new = s.view();
    assert_eq!(
        diff(&old, &new),
        [
            "createworkspace>>4",
            "createworkspacev2>>4,4",
            "openwindow>>30,4,mpv,mpv title",
            "activewindow>>mpv,mpv title",
            "activewindowv2>>30"
        ]
    );
    // The blank update of a closing window says nothing.
    let mut blank = window(2, 103, "mpv");
    (blank.title, blank.app_id, blank.tiled) = (None, None, false);
    s.apply(Event::WindowChanged(blank));
    assert!(diff(&new, &s.view()).is_empty());
    let mut space = s.space.clone();
    space.monitors.get_mut("DP-1").unwrap().active_workspace_idx = 3;
    s.apply(Event::Space(space));
    s.apply(Event::WindowClosed { id: 0 });
    let third = s.view();
    assert_eq!(
        diff(&new, &third),
        [
            "closewindow>>10",
            "workspace>>4",
            "workspacev2>>4,4",
            "destroyworkspace>>1",
            "destroyworkspacev2>>1,1"
        ]
    );
}
