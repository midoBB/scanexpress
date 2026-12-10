// Used by the UI from ticket 10 on.
#[cfg_attr(not(test), expect(dead_code))]
mod config;
mod enhance;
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
    let config_path = Config::default_path()?;
    let config = Config::load(&config_path).inspect_err(|e| tracing::error!("{e:#}"))?;
    log::startup(&config_path, &config);
    Ok(())
}
