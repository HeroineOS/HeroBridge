//! Turning the bridge on and off, and the `hyprctl` client.

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::{config, fht, server};

const VAR: &str = "HYPRLAND_INSTANCE_SIGNATURE";

/// `hyprctl [-j] [--batch] command args...`
pub fn ctl(args: &[String]) -> Result<(), String> {
    let (mut json, mut batch, mut words) = (false, false, Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-j" if words.is_empty() => json = true,
            "--batch" if words.is_empty() => batch = true,
            "-i" | "--instance" if words.is_empty() => {
                it.next();
            }
            _ => words.push(a.as_str()),
        }
    }
    if words.is_empty() {
        return Err("usage: hyprctl [-j] [--batch] <command> [args...]".into());
    }
    let flags = if json { "j" } else { "" };
    let request = if batch {
        let parts: Vec<String> = words
            .join(" ")
            .split(';')
            .map(|c| format!("{flags}/{}", c.trim()))
            .collect();
        format!("[[BATCH]]{}", parts.join(";"))
    } else {
        format!("{flags}/{}", words.join(" "))
    };
    let reply = server::send(&request)?;
    println!("{reply}");
    if reply.starts_with("herobridge:") {
        std::process::exit(1);
    }
    Ok(())
}

/// Starts the daemon, detached, logging to the runtime folder.
fn start() -> Result<(), String> {
    if server::running() || fht::socket().is_none() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let log = std::fs::File::create(fht::runtime_dir().join("herobridge.log"))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    Command::new(exe)
        .arg("run")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .process_group(0)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Programs started by systemd or D-Bus get the variable too.
fn export() {
    let _ = Command::new("dbus-update-activation-environment")
        .arg("--systemd")
        .arg(format!("{VAR}={}", server::signature()))
        .stderr(Stdio::null())
        .status();
}

fn link_path() -> PathBuf {
    config::home().join(".local/bin/hyprctl")
}

fn in_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).exists()))
}

/// Scripts call `hyprctl`: stand in for it where there is none.
fn link_hyprctl() {
    let link = link_path();
    if in_path("hyprctl") || link.symlink_metadata().is_ok() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if link
        .parent()
        .is_some_and(|d| std::fs::create_dir_all(d).is_ok())
        && std::os::unix::fs::symlink(exe, &link).is_ok()
    {
        println!("Added {} (for scripts that call hyprctl).", link.display());
    }
}

fn unlink_hyprctl() {
    let link = link_path();
    if std::fs::read_link(&link).is_ok_and(|t| t.file_name().is_some_and(|n| n == "herobridge")) {
        let _ = std::fs::remove_file(link);
    }
}

pub fn on() -> Result<(), String> {
    config::set_enabled(true)?;
    link_hyprctl();
    export();
    start()?;
    let sig = server::signature();
    println!("HeroBridge is on.");
    println!(
        "Programs HeroWM starts itself need this in compositor.toml:\n\n[env]\n{VAR} = \"{sig}\"\n"
    );
    println!("Programs started from HeroBar get it after HeroBar restarts.");
    Ok(())
}

pub fn off() -> Result<(), String> {
    config::set_enabled(false)?;
    if server::running() {
        server::send(server::STOP)?;
    }
    unlink_hyprctl();
    let _ = Command::new("systemctl")
        .args(["--user", "unset-environment", VAR])
        .stderr(Stdio::null())
        .status();
    println!("HeroBridge is off.");
    Ok(())
}

pub fn session() -> Result<(), String> {
    if config::enabled() {
        export();
        start()?;
    }
    Ok(())
}
