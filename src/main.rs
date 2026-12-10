// Used by the UI from ticket 10 on.
#[cfg_attr(not(test), expect(dead_code))]
mod config;
// Used by the UI from ticket 10 on.
#[cfg_attr(not(test), expect(dead_code))]
mod enhance;
#[cfg(test)]
mod fixtures;
mod log;
// Used by the UI from ticket 10 on.
#[cfg_attr(not(test), expect(dead_code))]
mod output;
// Used by the UI from ticket 10 on.
#[cfg_attr(not(test), expect(dead_code))]
mod pdf;
// Used by the UI from ticket 10 on.
#[cfg_attr(not(test), expect(dead_code))]
mod rotate;
// Used by the UI from ticket 10 on.
#[expect(dead_code)]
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
    Ok(())
}
