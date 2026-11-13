use std::fs::File;
use std::path::PathBuf;
use std::process::ExitCode;

use locus_polkit::PolkitError;
use tracing_subscriber::EnvFilter;

const USAGE: &str = "usage: locus-polkit [--config FILE]\n\
    Reads the polkit hand-off as JSON from FILE, else from stdin.";

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_env("LOCUS_LOG").unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error[{}]: {err}", err.code());
            ExitCode::from(err.exit_code())
        }
    }
}

fn run() -> Result<(), PolkitError> {
    let mut args = std::env::args_os().skip(1);
    let config = match (args.next(), args.next()) {
        (None, _) => None,
        (Some(flag), Some(path)) if flag == "--config" => Some(PathBuf::from(path)),
        _ => return Err(PolkitError::Config(USAGE.into())),
    };
    let handoff = match config {
        Some(path) => {
            let file = File::open(&path)
                .map_err(|err| PolkitError::io(format!("opening {}", path.display()), err))?;
            locus_polkit::read_handoff(file)?
        }
        None => locus_polkit::read_handoff(std::io::stdin().lock())?,
    };
    locus_polkit::run(&handoff)
}
