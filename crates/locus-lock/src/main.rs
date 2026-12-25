use std::fs::File;
use std::path::PathBuf;
use std::process::ExitCode;

use locus_lock::LockError;
use tracing_subscriber::EnvFilter;

const USAGE: &str = "usage: locus-lock [--config FILE | --check]\n\
    Reads the lock screen hand-off as JSON from FILE, else from stdin.\n\
    --check checks passwords for a running lock screen over stdin and stdout.";

fn main() -> ExitCode {
    let hardened = locus_lock::harden();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_env("LOCUS_LOG").unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();
    if let Err(err) = hardened {
        tracing::warn!(%err, "running dumpable");
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error[{}]: {err}", err.code());
            ExitCode::from(err.exit_code())
        }
    }
}

fn run() -> Result<(), LockError> {
    let mut args = std::env::args_os().skip(1);
    let config = match (args.next(), args.next()) {
        (None, _) => None,
        (Some(flag), None) if flag == "--check" => return locus_lock::check::run(),
        (Some(flag), Some(path)) if flag == "--config" => Some(PathBuf::from(path)),
        _ => return Err(LockError::Config(USAGE.into())),
    };
    let handoff = match config {
        Some(path) => {
            let file = File::open(&path)
                .map_err(|err| LockError::io(format!("opening {}", path.display()), err))?;
            locus_lock::read_handoff(file)?
        }
        None => locus_lock::read_handoff(std::io::stdin().lock())?,
    };
    locus_lock::run(&handoff, |name| std::env::var_os(name))
}
