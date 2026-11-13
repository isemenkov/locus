//! Who may authenticate: polkit offers `unix-user` and `unix-group`
//! identities; the prompt asks for one user's password.

use std::process::Command;

/// An identity as polkit sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity {
    User(u32),
    Group(u32),
}

/// A user the prompt can authenticate as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub uid: u32,
    pub name: String,
}

/// The account database.
pub trait Accounts {
    /// The name of user `uid`.
    fn user_name(&self, uid: u32) -> Option<String>;
    /// The uid of user `name`.
    fn user_id(&self, name: &str) -> Option<u32>;
    /// The names of group `gid`'s listed members.
    fn group_members(&self, gid: u32) -> Vec<String>;
}

/// The users `identities` stand for, each once, in order, a group as its
/// members; `current` first when it is among them. Unknown accounts are
/// left out.
#[must_use]
pub fn users(identities: &[Identity], current: u32, accounts: &impl Accounts) -> Vec<User> {
    let mut users: Vec<User> = Vec::new();
    let mut add = |user: User| {
        if !users.iter().any(|u| u.uid == user.uid) {
            users.push(user);
        }
    };
    for identity in identities {
        match *identity {
            Identity::User(uid) => {
                if let Some(name) = accounts.user_name(uid) {
                    add(User { uid, name });
                }
            }
            Identity::Group(gid) => {
                for name in accounts.group_members(gid) {
                    if let Some(uid) = accounts.user_id(&name) {
                        add(User { uid, name });
                    }
                }
            }
        }
    }
    if let Some(at) = users.iter().position(|u| u.uid == current) {
        let user = users.remove(at);
        users.insert(0, user);
    }
    users
}

/// `getent` subprocesses: the lookup goes through NSS (LDAP, homed).
#[derive(Clone, Copy, Debug, Default)]
pub struct Getent;

impl Getent {
    fn query(database: &str, key: &str) -> Option<String> {
        let output = Command::new("getent")
            .arg(database)
            .arg(key)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout)
            .ok()?
            .lines()
            .next()
            .map(str::to_owned)
    }
}

impl Accounts for Getent {
    fn user_name(&self, uid: u32) -> Option<String> {
        passwd(&Self::query("passwd", &uid.to_string())?).map(|(name, _)| name)
    }

    fn user_id(&self, name: &str) -> Option<u32> {
        passwd(&Self::query("passwd", name)?).map(|(_, uid)| uid)
    }

    fn group_members(&self, gid: u32) -> Vec<String> {
        Self::query("group", &gid.to_string())
            .map(|line| group_members(&line))
            .unwrap_or_default()
    }
}

/// Name and uid of a `passwd` line.
#[must_use]
pub fn passwd(line: &str) -> Option<(String, u32)> {
    let mut fields = line.split(':');
    let name = fields.next().filter(|n| !n.is_empty())?;
    let uid = fields.nth(1)?.parse().ok()?;
    Some((name.to_owned(), uid))
}

/// The member list of a `group` line.
#[must_use]
pub fn group_members(line: &str) -> Vec<String> {
    line.split(':')
        .nth(3)
        .map(|members| {
            members
                .split(',')
                .filter(|m| !m.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}
