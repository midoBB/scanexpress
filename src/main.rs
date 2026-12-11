mod config;
mod enhance;
#[cfg(test)]
mod fixtures;
mod log;
mod ocr;
mod output;
mod pdf;
mod rotate;
mod scanner;
mod ui;

use anyhow::Result;
use clap::Parser;

use crate::config::Config;

/// Scan documents into PDFs.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Choose the scanner and save folder again
    #[arg(short, long)]
    select: bool,
}

fn main() -> Result<()> {
    // Exits here for --help, --version and bad arguments.
    let cli = Cli::parse();
    // A log that cannot be opened must not stop a scan.
    if let Err(e) = log::default_path().and_then(|path| log::init(&path)) {
        eprintln!("warning: {e:#}");
    }
    run(&cli).inspect_err(|e| tracing::error!("{e:#}"))
}

fn run(cli: &Cli) -> Result<()> {
    scanner::check_scanimage()?;
    let config_path = Config::default_path()?;
    let config = Config::load(&config_path)?;
    log::startup(&config_path, &config);
    ui::run(config, config_path, cli.select)
}
