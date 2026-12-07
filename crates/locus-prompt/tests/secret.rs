use locus_prompt::secret::{CAPACITY, Secret};

#[test]
fn edits_wipe_what_they_remove() {
    let mut s = Secret::new();
    assert!(s.is_empty());
    assert!(s.push_str("pä"));
    assert!(s.push_str("ss"));
    assert_eq!(s.expose(), "päss".as_bytes());
    assert!(s.pop());
    assert!(s.pop());
    assert_eq!(s.expose(), "pä".as_bytes());
    assert!(s.storage()[3..].iter().all(|&b| b == 0));
    assert!(s.pop());
    assert_eq!(s.expose(), b"p");
    assert!(s.storage()[1..].iter().all(|&b| b == 0), "both bytes of ä");
    s.push_str("word");
    s.clear();
    assert!(s.is_empty());
    assert!(s.storage().iter().all(|&b| b == 0));
    assert!(!s.pop());
}

#[test]
fn the_buffer_never_grows_and_extra_input_is_ignored() {
    let mut s = Secret::new();
    let before = s.storage().as_ptr();
    let chunk = "x".repeat(100);
    let mut pushed = 0;
    while s.push_str(&chunk) {
        pushed += 100;
    }
    assert_eq!(pushed, CAPACITY / 100 * 100);
    assert!(!s.push_str(&"y".repeat(CAPACITY)));
    assert!(s.push_str(&"z".repeat(CAPACITY - pushed)));
    assert_eq!(s.expose().len(), CAPACITY);
    assert!(!s.push_str("a"));
    assert_eq!(s.storage().len(), CAPACITY);
    assert_eq!(s.storage().as_ptr(), before);
    assert_eq!(format!("{s:?}"), "Secret(..)");
}
