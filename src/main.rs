mod config;
mod crop;
mod enhance;
#[cfg(test)]
mod fixtures;
mod log;
mod ocr;
mod output;
mod pdf;
mod rotate;
mod scanner;
mod standalone;
mod ui;

use std::{io, path::PathBuf, process::ExitCode};

use anyhow::{Context, Result};
use clap::{CommandFactory, Parser, Subcommand, error::ErrorKind};

use crate::config::Config;

/// Scan documents into PDFs.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Choose the scanner and save folder again
    #[arg(short, long)]
    select: bool,

    /// Scan without reading the pages for a text layer, whatever the config says
    #[arg(long)]
    no_ocr: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Add an invisible text layer to scanned PDFs, in place
    ///
    /// Each file is one line of output: done, skipped with the reason, or
    /// failed with the error. Exit status 1 if any file failed. A file is
    /// never changed unless the new one has been read back and checked.
    Ocr {
        /// PDF files to read
        #[arg(required = true)]
        files: Vec<PathBuf>,

        /// Languages to read, in order of preference (default: the config's)
        #[arg(long, value_delimiter = ',', value_name = "LANGUAGES")]
        lang: Option<Vec<String>>,

        /// Replace the text layer of files that ScanExpress or inbox-ocr did
        #[arg(long)]
        redo: bool,
    },
    /// Add a text layer to every PDF in a folder, one pass
    ///
    /// Prints what "ocr" does, for each file named *.pdf in the folder. Links
    /// are not followed. Only one run at a time: a second one says so and does
    /// nothing.
    Ocrdir {
        /// The folder (default: the config's save folder)
        dir: Option<PathBuf>,

        /// Also read subfolders, except hidden ones
        #[arg(short, long)]
        recursive: bool,

        /// Languages to read, in order of preference (default: the config's)
        #[arg(long, value_delimiter = ',', value_name = "LANGUAGES")]
        lang: Option<Vec<String>>,

        /// Replace the text layer of files that ScanExpress or inbox-ocr did
        #[arg(long)]
        redo: bool,

        /// List what would be done and why not, and write nothing
        #[arg(long)]
        dry_run: bool,
    },
}

fn main() -> Result<ExitCode> {
    // Exits here for --help, --version and bad arguments.
    let cli = Cli::parse();
    for (given, flag) in [(cli.select, "--select"), (cli.no_ocr, "--no-ocr")] {
        if cli.command.is_some() && given {
            Cli::command()
                .error(
                    ErrorKind::ArgumentConflict,
                    format!("{flag} belongs to the scan flow, not to a command"),
                )
                .exit();
        }
    }
    // A log that cannot be opened must not stop a scan.
    if let Err(e) = log::default_path().and_then(|path| log::init(&path)) {
        eprintln!("warning: {e:#}");
    }
    match cli.command {
        None => run(&cli).map(|()| ExitCode::SUCCESS),
        Some(Command::Ocr { files, lang, redo }) => ocr(&files, lang.as_deref(), redo),
        Some(Command::Ocrdir {
            dir,
            recursive,
            lang,
            redo,
            dry_run,
        }) => {
            let options = standalone::Options {
                recursive,
                redo,
                dry_run,
            };
            ocrdir(dir, lang.as_deref(), options)
        }
    }
    .inspect_err(|e| tracing::error!("{e:#}"))
}

fn run(cli: &Cli) -> Result<()> {
    scanner::check_scanimage()?;
    let config_path = Config::default_path()?;
    let config = Config::load(&config_path)?;
    log::startup(&config_path, &config);
    ui::run(config, config_path, cli.select, cli.no_ocr)
}

/// `ocr [--redo] FILE...`: needs no scanner, and runs whether or not the config turns
/// OCR on for scans (§16.1).
fn ocr(files: &[PathBuf], lang: Option<&[String]>, redo: bool) -> Result<ExitCode> {
    let config = Config::load(&Config::default_path()?)?;
    let languages = languages(&config, lang)?;
    let failed = standalone::run(files, languages, redo, &mut io::stdout().lock());
    Ok(exit_code(failed))
}

/// `ocrdir [DIR]`: like `ocr`, over a folder.
fn ocrdir(
    dir: Option<PathBuf>,
    lang: Option<&[String]>,
    options: standalone::Options,
) -> Result<ExitCode> {
    let config = Config::load(&Config::default_path()?)?;
    let languages = languages(&config, lang)?;
    let dir = match dir {
        Some(dir) => dir,
        None => config
            .save_folder()
            .context("no save folder yet: name a folder, or run scanexpress --select")?
            .to_owned(),
    };
    let lock = log::default_path()?.with_file_name("ocrdir.lock");
    let failed = standalone::run_folder(&dir, options, languages, &lock, &mut io::stdout().lock())?;
    Ok(exit_code(failed))
}

/// `--lang`, or else the config's languages.
fn languages(config: &Config, lang: Option<&[String]>) -> Result<Vec<ocr::Model>> {
    match lang {
        Some(codes) => {
            let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
            config::parse_languages("--lang", &codes)
        }
        None => Ok(config.ocr_languages()),
    }
}

fn exit_code(failed: bool) -> ExitCode {
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
