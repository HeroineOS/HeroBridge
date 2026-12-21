# HeroBridge

Hyprland's IPC on top of [HeroWM](https://github.com/HeroineOS/HeroWM), so that bars, widgets and
scripts written for Hyprland work with it. It is a small separate program: HeroWM is not changed.

**Off by default.**

```sh
herobridge on       # now and at each login
herobridge off
herobridge status
```

It serves the two sockets Hyprland tools look for, in `$XDG_RUNTIME_DIR/hypr/herowm/`:
`.socket.sock` (the `hyprctl` requests) and `.socket2.sock` (the `event>>data` lines).
Where `hyprctl` isn't installed, `herobridge on` adds `~/.local/bin/hyprctl`.

## Telling tools where it is

Tools find the sockets through `HYPRLAND_INSTANCE_SIGNATURE=herowm`. HeroBar passes it to what it
starts. For programs HeroWM starts itself (autostart, keybinds), add to
`~/.config/fht/compositor.toml`:

```toml
[env]
HYPRLAND_INSTANCE_SIGNATURE = "herowm"
```

## What works

- **Requests** (text and `-j`): `monitors`, `workspaces`, `activeworkspace`, `clients`,
  `activewindow`, `cursorpos`, `layers -j`, `version`, `globalshortcuts`, `reload`, `--batch`;
  `devices` and `binds` answer with empty lists.
- **Dispatchers:** `exec`, `workspace`, `movetoworkspace[silent]`, `killactive`, `closewindow`,
  `killwindow`, `togglefloating`, `setfloating`, `settiled`, `fullscreen`, `centerwindow`,
  `focuswindow`, `movefocus`, `swapwindow`, `movewindow`, `cyclenext`, `swapnext`, `focusmonitor`,
  `resizeactive`, `moveactive`, `splitratio`, `layoutmsg addmaster|removemaster`, `dpms off`, `exit`.
- **Events:** workspace, window, focus, title, fullscreen, floating, monitor and layer events.

Anything else gets an error starting with `herobridge:` and a line in
`$XDG_RUNTIME_DIR/herobridge.log` — it never answers "ok" for something it didn't do. That log is
the list of what a rice still needs from the compositor.

## Differences from Hyprland

- HeroWM has 9 workspaces per monitor: workspace `n` of the second monitor is `9 + n`.
- No special workspaces, groups, pins, `keyword`/`getoption`, window rules in `exec`, or
  `hyprland.conf` (that would be compositor work).
- Window `pid` is `-1` (HeroWM's IPC doesn't give it).

License: GPL-3.0 (it uses HeroWM's IPC types).
