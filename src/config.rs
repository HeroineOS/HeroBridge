//! `~/.config/hero/bridge.conf`: `enabled = true`. Off by default.

use std::path::PathBuf;

pub fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".config"))
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn path() -> PathBuf {
    config_home().join("hero/bridge.conf")
}

fn enabled_in(text: &str) -> bool {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .any(|(k, v)| k.trim() == "enabled" && v.trim() == "true")
}

pub fn enabled() -> bool {
    std::fs::read_to_string(path())
        .map(|t| enabled_in(&t))
        .unwrap_or(false)
}

pub fn set_enabled(on: bool) -> Result<(), String> {
    let p = path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(
        &p,
        format!("# HeroBridge: Hyprland-compatible IPC for HeroWM\nenabled = {on}\n"),
    )
    .map_err(|e| format!("{}: {e}", p.display()))
}
