#![allow(clippy::unwrap_used, reason = "tests")]

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;

use locus_wm::log::Log;

/// Every recorded log in `tests/logs/`: a bug report becomes a regression
/// test by adding its (redacted) log there. Logs are written by
/// `locus-compositor`'s `tests/record.rs` with `LOCUS_WRITE_LOGS=1`.
fn logs() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/logs");
    let mut logs: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    logs.sort();
    logs
}

#[test]
fn there_are_seed_logs() {
    assert!(logs().len() >= 3, "{:?}", logs());
}

#[test]
fn every_log_replays_to_its_checkpoints() {
    for path in logs() {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let log = Log::parse(BufReader::new(File::open(&path).unwrap()))
            .unwrap_or_else(|err| panic!("{name}: {} {err}", err.code()));
        let replay = log
            .replay()
            .unwrap_or_else(|err| panic!("{name}: {} {err}", err.code()));
        assert!(replay.checkpoints > 0, "{name} has no checkpoint");
        assert!(!replay.truncated, "{name} is cut short");
        insta::assert_json_snapshot!(
            name,
            serde_json::json!({
                "events": replay.events,
                "checkpoints": replay.checkpoints,
                "effects": replay.effects,
                "state": replay.state.snapshot(),
            })
        );
    }
}
