use std::collections::HashMap;

use locus_polkit::identity::{Accounts, Identity, User, group_members, passwd, users};

struct Fake {
    users: Vec<(u32, &'static str)>,
    groups: HashMap<u32, Vec<&'static str>>,
}

impl Accounts for Fake {
    fn user_name(&self, uid: u32) -> Option<String> {
        self.users
            .iter()
            .find(|(u, _)| *u == uid)
            .map(|(_, n)| (*n).to_owned())
    }

    fn user_id(&self, name: &str) -> Option<u32> {
        self.users.iter().find(|(_, n)| *n == name).map(|(u, _)| *u)
    }

    fn group_members(&self, gid: u32) -> Vec<String> {
        self.groups
            .get(&gid)
            .map(|m| m.iter().map(|s| (*s).to_owned()).collect())
            .unwrap_or_default()
    }
}

fn fake() -> Fake {
    Fake {
        users: vec![(0, "root"), (1000, "ann"), (1001, "bob")],
        groups: HashMap::from([(998, vec!["bob", "ann", "ghost"])]),
    }
}

fn user(uid: u32, name: &str) -> User {
    User {
        uid,
        name: name.to_owned(),
    }
}

#[test]
fn the_current_user_comes_first_and_groups_expand() {
    let got = users(&[Identity::User(0), Identity::Group(998)], 1000, &fake());
    assert_eq!(got, [user(1000, "ann"), user(0, "root"), user(1001, "bob")]);
    let got = users(&[Identity::User(0)], 1000, &fake());
    assert_eq!(got, [user(0, "root")]);
}

#[test]
fn unknown_and_repeated_accounts_are_left_out() {
    let got = users(
        &[
            Identity::User(5),
            Identity::User(1001),
            Identity::Group(998),
            Identity::Group(7),
        ],
        42,
        &fake(),
    );
    assert_eq!(got, [user(1001, "bob"), user(1000, "ann")]);
    assert_eq!(users(&[], 1000, &fake()), []);
    assert_eq!(users(&[Identity::User(9)], 9, &fake()), []);
}

#[test]
fn getent_lines_parse() {
    assert_eq!(
        passwd("ann:x:1000:1000:Ann:/home/ann:/bin/zsh"),
        Some(("ann".to_owned(), 1000))
    );
    assert_eq!(passwd("ann:x:bad"), None);
    assert_eq!(passwd(":x:1:1::/:"), None);
    assert_eq!(group_members("wheel:x:998:ann,bob"), ["ann", "bob"]);
    assert_eq!(group_members("wheel:x:998:"), Vec::<String>::new());
    assert_eq!(group_members("wheel"), Vec::<String>::new());
}
