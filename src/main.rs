//! EasyPeasyEffects — effets micro pour PipeWire qui ne touchent jamais aux
//! flux des autres applications.

mod config;
mod ctl;
mod dsp;
mod engine;
mod gui;
mod ipc;
mod model;

use argh::FromArgs;
use std::path::PathBuf;

/// EasyPeasyEffects: microphone effects for PipeWire that never touch your other streams.
#[derive(FromArgs)]
struct Args {
    #[argh(subcommand)]
    cmd: Option<Sub>,
}

#[derive(FromArgs)]
#[argh(subcommand)]
enum Sub {
    Daemon(DaemonArgs),
    Gui(GuiArgs),
    Ctl(ctl::CtlArgs),
}

/// Run the audio engine (usually a systemd user service).
#[derive(FromArgs)]
#[argh(subcommand, name = "daemon")]
struct DaemonArgs {
    /// config file (default: $XDG_CONFIG_HOME/easypeasyeffects/config.toml)
    #[argh(option)]
    config: Option<PathBuf>,
}

/// Open the window (default; starts the daemon if needed).
#[derive(FromArgs)]
#[argh(subcommand, name = "gui")]
struct GuiArgs {
    /// do not start the daemon automatically
    #[argh(switch)]
    no_spawn: bool,
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args: Args = argh::from_env();
    let code = match args.cmd {
        Some(Sub::Daemon(a)) => match engine::run(a.config.unwrap_or_else(config::default_path)) {
            Ok(code) => code,
            Err(e) => {
                log::error!("{e:#}");
                1
            }
        },
        Some(Sub::Ctl(a)) => ctl::run(a),
        Some(Sub::Gui(a)) => gui::launch(!a.no_spawn),
        None => gui::launch(true),
    };
    std::process::exit(code);
}
