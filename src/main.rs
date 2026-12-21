//! HeroBridge: Hyprland's IPC on top of HeroWM, so that tools written for
//! Hyprland work with it.

mod command;
mod config;
mod events;
mod fht;
mod model;
mod query;
mod server;
mod setup;
#[cfg(test)]
mod tests;

const HELP: &str = "herobridge - Hyprland-compatible IPC for HeroWM

Usage:
  herobridge on          enable it (now and at each login) and start it
  herobridge off         disable and stop it
  herobridge status      enabled and running?
  herobridge session     start it if enabled (HeroBar runs this at login)
  herobridge run         run in the foreground
  herobridge env         the variables Hyprland tools need, as KEY=VALUE
  herobridge ctl ...     like hyprctl (also used when run under the name hyprctl)
  herobridge --version
  herobridge --help";

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    let as_hyprctl = std::path::Path::new(&args.remove(0))
        .file_name()
        .is_some_and(|n| n == "hyprctl");
    let result = if as_hyprctl {
        setup::ctl(&args)
    } else {
        match args.first().map(String::as_str) {
            Some("ctl") => setup::ctl(&args[1..]),
            Some("on") => setup::on(),
            Some("off") => setup::off(),
            Some("status") => {
                println!("{}", if config::enabled() { "on" } else { "off" });
                println!(
                    "{}",
                    if server::running() {
                        "running"
                    } else {
                        "not running"
                    }
                );
                Ok(())
            }
            Some("session") => setup::session(),
            Some("run") => server::run(),
            Some("env") => {
                println!("HYPRLAND_INSTANCE_SIGNATURE={}", server::signature());
                Ok(())
            }
            Some("-V" | "--version") => {
                println!("herobridge {}", env!("CARGO_PKG_VERSION"));
                Ok(())
            }
            None | Some("-h" | "--help") => {
                println!("{HELP}");
                Ok(())
            }
            Some(other) => Err(format!("unknown argument {other:?} (see --help)")),
        }
    };
    if let Err(e) = result {
        eprintln!("herobridge: {e}");
        std::process::exit(1);
    }
}
