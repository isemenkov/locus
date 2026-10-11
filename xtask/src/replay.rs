use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use locus_wm::log::Log;

pub(crate) fn run(args: &[String]) -> Result<()> {
    let (log, redact) = match args {
        [log] => (PathBuf::from(log), None),
        [log, flag, out] if flag == "--redact" => (PathBuf::from(log), Some(PathBuf::from(out))),
        _ => bail!("usage: cargo xtask replay <log> [--redact <out>]"),
    };
    let file = File::open(&log).with_context(|| format!("opening {}", log.display()))?;
    let parsed = Log::parse(BufReader::new(file))
        .map_err(|err| anyhow::anyhow!("error[{}]: {err}", err.code()))?;
    println!(
        "{}: written by locus {}, {} rules, {} lines{}",
        log.display(),
        parsed.header.locus,
        parsed.header.rules.len(),
        parsed.lines.len() + 1,
        if parsed.truncated {
            " (last line cut short, ignored)"
        } else {
            ""
        },
    );
    if let Some(out) = &redact {
        let file = File::create(out).with_context(|| format!("creating {}", out.display()))?;
        let mut writer = BufWriter::new(file);
        parsed
            .redact(&mut writer)
            .and_then(|()| writer.flush())
            .with_context(|| format!("writing {}", out.display()))?;
        println!("redacted copy: {}", out.display());
    }
    let replay = parsed
        .replay()
        .map_err(|err| anyhow::anyhow!("error[{}]: {err}", err.code()))?;
    println!(
        "replayed {} events, {} checkpoints equal",
        replay.events, replay.checkpoints
    );
    for (kind, count) in &replay.effects {
        println!("  {kind}: {count}");
    }
    Ok(())
}
