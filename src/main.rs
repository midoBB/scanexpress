mod config;
mod enhance;
#[cfg(test)]
mod fixtures;
mod log;
mod output;
mod pdf;
mod rotate;
mod scanner;
mod ui;

use anyhow::Result;

use crate::config::Config;

fn main() -> Result<()> {
    // A log that cannot be opened must not stop a scan.
    if let Err(e) = log::default_path().and_then(|path| log::init(&path)) {
        eprintln!("warning: {e:#}");
    }
    run().inspect_err(|e| tracing::error!("{e:#}"))
}

fn run() -> Result<()> {
    let config_path = Config::default_path()?;
    let config = Config::load(&config_path)?;
    log::startup(&config_path, &config);
    // `--select` comes with ticket 11.
    ui::run(config, config_path, false)
}
