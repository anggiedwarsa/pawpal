//! Unit tests for data/inbox.rs.

use super::*;

fn args(a: &[&str]) -> Vec<String> { a.iter().map(|s| s.to_string()).collect() }

/// An empty folder of the test's own.
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pawpal-inbox-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn say_takes_text_a_link_and_urgency_in_any_order() {
    let n = parse_say(&args(&["--say", "Build finished ✅", "--open", "https://ci.example.com/1"]), 5.0).unwrap();
    assert_eq!(n, Notice { text: "Build finished ✅".into(), link: Some("https://ci.example.com/1".into()), at: 5.0, ..Default::default() });
    let n = parse_say(&args(&["--urgent", "--say", "Server down"]), 0.0).unwrap();
    assert!(n.urgent && n.link.is_none());
}

#[test]
fn say_explains_what_is_wrong() {
    assert!(parse_say(&args(&["--say"]), 0.0).unwrap_err().contains("something to say"));
    assert!(parse_say(&args(&["--say", " "]), 0.0).unwrap_err().contains("something to say"));
    assert!(parse_say(&args(&["--say", "x", "--open", "file:///etc"]), 0.0).unwrap_err().contains("web address"));
    assert!(parse_say(&args(&["--say", "x", "--loud"]), 0.0).unwrap_err().contains("--loud"));
}

#[test]
fn notices_are_collected_once_oldest_first() {
    let d = folder("order");
    assert!(collect(&d, 0.0).is_empty(), "no folder yet");
    let n = |text: &str, at| Notice { text: text.into(), at, ..Default::default() };
    leave(&d, &n("second", 1_800_000_002.0)).unwrap();
    leave(&d, &n("first", 1_800_000_001.0)).unwrap();
    leave(&d, &n("third", 1_800_000_002.0)).unwrap();
    let got: Vec<String> = collect(&d, 1_800_000_003.0).into_iter().map(|n| n.text).collect();
    assert_eq!(got, ["first", "second", "third"]);
    assert!(collect(&d, 1_800_000_003.0).is_empty());
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn old_broken_and_unfinished_files_are_not_told() {
    let d = folder("bad");
    leave(&d, &Notice { text: "old".into(), at: 0.0, ..Default::default() }).unwrap();
    std::fs::write(d.join("broken.json"), "{").unwrap();
    std::fs::write(d.join("huge.json"), vec![b' '; MAX_FILE as usize + 1]).unwrap();
    std::fs::write(d.join("half.tmp"), "{").unwrap();
    assert!(collect(&d, MAX_AGE).is_empty());
    let left: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left, ["half.tmp"], "bad files are cleared away, one still being written isn't touched");
    std::fs::remove_dir_all(d).unwrap();
}
