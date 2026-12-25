use locus_greeter::users::{uid_range, users};

const PASSWD: &str = "\
root:x:0:0:root:/root:/bin/bash
daemon:x:1:1::/:/usr/bin/nologin
zoe:x:1002:1002:Zoe:/home/zoe:/usr/bin/fish
ann:x:1000:1000:Ann,,,:/home/ann:/bin/bash
backup:x:1001:1001::/home/backup:/sbin/nologin
ftp:x:1003:1003::/srv/ftp:/bin/false
plain:x:1004:1004::/home/plain:
nobody:x:65534:65534::/:/usr/bin/nologin
high:x:60001:60001::/home/high:/bin/sh
broken line
bad:x:many:1::/:/bin/sh
ann:x:1000:1000:again from another source:/home/ann:/bin/bash
";

fn names(passwd: &str, login_defs: &str) -> Vec<String> {
    users(passwd, &uid_range(login_defs))
        .into_iter()
        .map(|user| user.name)
        .collect()
}

#[test]
fn people_with_a_shell_lowest_uid_first() {
    assert_eq!(names(PASSWD, ""), ["ann", "zoe", "plain"]);
}

#[test]
fn login_defs_moves_the_range() {
    let defs = "# UID_MIN 5\nUID_MIN\t\t 1002\nUID_MAX 60001\nSYS_UID_MIN 100\n";
    assert_eq!(uid_range(defs), 1002..=60001);
    assert_eq!(names(PASSWD, defs), ["zoe", "plain", "high"]);
    assert_eq!(uid_range("UID_MIN soon"), 1000..=60000);
}

#[test]
fn nobody_to_log_in() {
    assert_eq!(names("", ""), [""; 0]);
    assert_eq!(names("root:x:0:0:root:/root:/bin/bash", ""), [""; 0]);
}
