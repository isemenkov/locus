//! Who is asking: the bus peer's process, by its executable's file name
//! and its command line, for the card's detail lines.

use std::path::PathBuf;

use zbus::Connection;
use zbus::fdo::DBusProxy;
use zbus::names::BusName;

use crate::prompts::Caller;

/// A process's executable and command line.
pub trait Proc {
    fn exe(&self, pid: u32) -> Option<PathBuf>;
    fn cmdline(&self, pid: u32) -> Option<Vec<u8>>;
}

/// `/proc`.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

impl Proc for System {
    fn exe(&self, pid: u32) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{pid}/exe")).ok()
    }

    fn cmdline(&self, pid: u32) -> Option<Vec<u8>> {
        std::fs::read(format!("/proc/{pid}/cmdline")).ok()
    }
}

#[must_use]
pub fn describe(pid: u32, proc: &impl Proc) -> Caller {
    let program = proc
        .exe(pid)
        .and_then(|exe| exe.file_name().map(|n| n.to_string_lossy().into_owned()))
        .map(|name| name.trim_end_matches(" (deleted)").to_owned());
    let command = proc.cmdline(pid).and_then(|raw| {
        let words: Vec<String> = raw
            .split(|&b| b == 0)
            .filter(|w| !w.is_empty())
            .map(|w| String::from_utf8_lossy(w).into_owned())
            .collect();
        (!words.is_empty()).then(|| words.join(" "))
    });
    Caller { program, command }
}

/// The process behind the connection `unique`; empty when the bus does
/// not say.
pub async fn of(conn: &Connection, unique: &str) -> Caller {
    let pid = async {
        let dbus = DBusProxy::new(conn).await.ok()?;
        let name = BusName::try_from(unique).ok()?;
        dbus.get_connection_unix_process_id(name).await.ok()
    }
    .await;
    pid.map_or_else(Caller::default, |pid| describe(pid, &System))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;

    impl Proc for Fake {
        fn exe(&self, pid: u32) -> Option<PathBuf> {
            (pid == 7).then(|| PathBuf::from("/usr/bin/gramdy (deleted)"))
        }

        fn cmdline(&self, pid: u32) -> Option<Vec<u8>> {
            (pid == 7).then(|| b"gramdy\0--profile\0work\0".to_vec())
        }
    }

    #[test]
    fn a_caller_is_its_program_and_command_line() {
        assert_eq!(
            describe(7, &Fake),
            Caller {
                program: Some("gramdy".into()),
                command: Some("gramdy --profile work".into()),
            }
        );
        assert_eq!(describe(8, &Fake), Caller::default());
    }
}
