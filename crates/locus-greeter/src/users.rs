//! Who can log in: accounts with a login shell and a uid in the range
//! `useradd` gives to people.

use std::ops::RangeInclusive;
use std::process::Command;

use crate::GreeterError;

const LOGIN_DEFS: &str = "/etc/login.defs";
/// `login.defs(5)`'s defaults.
const UIDS: RangeInclusive<u32> = 1000..=60000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub uid: u32,
    pub name: String,
}

/// The accounts of this machine, through `getent` and so through NSS.
///
/// # Errors
///
/// [`GreeterError::NoUsers`] when nobody can log in.
pub fn system() -> Result<Vec<User>, GreeterError> {
    let output = Command::new("getent")
        .arg("passwd")
        .output()
        .map_err(|err| GreeterError::io("listing the users with getent", err))?;
    let login_defs = std::fs::read(LOGIN_DEFS).unwrap_or_default();
    let found = users(
        &String::from_utf8_lossy(&output.stdout),
        &uid_range(&String::from_utf8_lossy(&login_defs)),
    );
    if found.is_empty() {
        return Err(GreeterError::NoUsers);
    }
    Ok(found)
}

/// `UID_MIN..=UID_MAX` of a `login.defs`.
#[must_use]
pub fn uid_range(login_defs: &str) -> RangeInclusive<u32> {
    let value = |name| {
        login_defs.lines().find_map(|line| {
            let mut words = line.split_whitespace();
            (words.next() == Some(name)).then(|| words.next()?.parse().ok())?
        })
    };
    value("UID_MIN").unwrap_or(*UIDS.start())..=value("UID_MAX").unwrap_or(*UIDS.end())
}

/// The users of `passwd` lines who can log in, lowest uid first, each name
/// once.
#[must_use]
pub fn users(passwd: &str, uids: &RangeInclusive<u32>) -> Vec<User> {
    let mut users: Vec<User> = Vec::new();
    for user in passwd.lines().filter_map(|line| parse(line, uids)) {
        if !users.iter().any(|u| u.name == user.name) {
            users.push(user);
        }
    }
    users.sort_by_key(|user| user.uid);
    users
}

fn parse(line: &str, uids: &RangeInclusive<u32>) -> Option<User> {
    let fields: Vec<&str> = line.split(':').collect();
    let &[name, _, uid, _, _, _, shell] = fields.as_slice() else {
        return None;
    };
    let uid = uid.parse().ok()?;
    let program = shell.trim_end().rsplit('/').next()?;
    let login = !name.is_empty() && uids.contains(&uid) && !["nologin", "false"].contains(&program);
    login.then(|| User {
        uid,
        name: name.to_owned(),
    })
}
