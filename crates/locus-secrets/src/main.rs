use std::fs::File;
use std::path::PathBuf;
use std::process::ExitCode;

use locus_secrets::SecretsError;
use tracing_subscriber::EnvFilter;

const USAGE: &str = "usage: locus-secrets [--config FILE]\n\
    Reads the Secret Service hand-off as JSON from FILE, else from stdin.";

fn main() -> ExitCode {
    let hardened = locus_secrets::harden();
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

fn run() -> Result<(), SecretsError> {
    let mut args = std::env::args_os().skip(1);
    let config = match (args.next(), args.next()) {
        (None, _) => None,
        (Some(flag), Some(path)) if flag == "--config" => Some(PathBuf::from(path)),
        _ => return Err(SecretsError::Config(USAGE.into())),
    };
    let handoff = match config {
        Some(path) => {
            let file = File::open(&path)
                .map_err(|err| SecretsError::io(format!("opening {}", path.display()), err))?;
            locus_secrets::read_handoff(file)?
        }
        None => locus_secrets::read_handoff(std::io::stdin().lock())?,
    };
    locus_secrets::run(&handoff)
}
