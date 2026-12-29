//! Unit tests for data/plugins.rs.

use super::*;

/// A new plugin folder of the test's own with these files.
fn plugin(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pawpal-plugins-{}", std::process::id())).join(name).join("mine");
    let _ = std::fs::remove_dir_all(&d);
    for (f, text) in files {
        let f = d.join(f);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, text).unwrap();
    }
    d
}

/// Reads a manifest with this text, from a folder of its own since tests run side by side.
fn manifest(json: &str) -> Result<Plugin, String> {
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Plugin::load(&plugin(&format!("manifest-{n}"), &[(MANIFEST, json)]))
}

#[test]
fn a_plugin_says_its_name_command_and_how_often() {
    let p = manifest(r#"{ "name": " My\n Tasks ", "run": ["python3", "tasks.py", "two words", ""] }"#).unwrap();
    assert_eq!((p.name.as_str(), p.every()), ("My Tasks", 300.0));
    assert_eq!(p.command(), r#"python3 tasks.py "two words" """#);
    let every = |n: &str| manifest(&format!(r#"{{ "name": "x", "run": ["a"], "every": {n} }}"#)).unwrap().every();
    assert_eq!((every("10"), every("0"), every("-5"), every("1e9")), (600.0, 60.0, 60.0, 86400.0));
}

#[test]
fn a_manifest_that_is_not_what_it_seems_is_refused() {
    let wrong = |json: &str, why: &str| { let e = manifest(json).unwrap_err(); assert!(e.contains(why), "{json}: {e}") };
    wrong("{", "plugin.json");
    wrong(r#"{ "run": ["a"] }"#, "name");
    wrong(r#"{ "name": " ", "run": ["a"] }"#, "name");
    wrong(r#"{ "name": "x", "run": [] }"#, "empty");
    wrong(r#"{ "name": "x", "run": "rm -rf ~" }"#, "plugin.json");
    for path in ["/bin/sh", "../other/run", "./run", "sub/run", "C:run", r"..\\run", ""] { wrong(&format!(r#"{{ "name": "x", "run": ["{path}"] }}"#), "not a path") }
    wrong("{ \"name\": \"x\", \"run\": [\"python3\", \"\u{202E}yp.evil\"] }", "invisible");
    wrong(r#"{ "name": "x", "run": ["sh", "a\nb"] }"#, "invisible");
    assert!(Plugin::load(&plugin("none", &[("readme", "")])).unwrap_err().contains("no plugin.json"));
}

#[test]
fn plugins_are_found_by_their_folder() {
    let good = r#"{ "name": "Good", "run": ["a"] }"#;
    let d = plugin("scan", &[("b/plugin.json", good), ("a/other", ""), (".hidden/plugin.json", good), ("plugin.json", good)]);
    let found: Vec<_> = scan(&d).into_iter().map(|(id, p)| (id, p.is_ok())).collect();
    assert_eq!(found, [("a".to_string(), false), ("b".to_string(), true)]);
    assert!(scan(&d.join("missing")).is_empty());
}

#[test]
fn any_change_to_the_files_changes_the_fingerprint() {
    let files = [(MANIFEST, "{}"), ("run.sh", "echo"), ("lib/a", "ab"), ("lib/b", "c")];
    let d = plugin("print", &files);
    let first = fingerprint(&d).unwrap();
    assert_eq!(first.len(), 64);
    let write = |f: &str, text: &str| { std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap(); std::fs::write(d.join(f), text).unwrap() };
    for (f, text) in [("data/token", "secret"), (".DS_Store", "x")] { write(f, text) }
    assert_eq!(fingerprint(&d).unwrap(), first, "what it remembers and what file browsers leave don't count");
    (write("lib/a", "a"), write("lib/b", "bc"));
    assert_ne!(fingerprint(&d).unwrap(), first, "text moved to the next file");
    (write("lib/a", "ab"), write("lib/b", "c"));
    assert_eq!(fingerprint(&d).unwrap(), first, "put back as it was");
    write("json.py", "import os");
    assert_ne!(fingerprint(&d).unwrap(), first, "a file was added");
    std::fs::remove_file(d.join("json.py")).unwrap();
    write("lib/data/x", "");
    assert_ne!(fingerprint(&d).unwrap(), first, "only the data folder at the top is left out");
    assert!(fingerprint(&d.join("missing")).is_err());
}

#[test]
fn a_huge_folder_is_refused() {
    let d = plugin("huge", &[("big", "")]);
    std::fs::File::create(d.join("big")).unwrap().set_len(MAX_SIZE + 1).unwrap();
    assert!(fingerprint(&d).unwrap_err().contains("too big"));
    std::fs::remove_file(d.join("big")).unwrap();
    for i in 0..=MAX_FILES { std::fs::write(d.join(i.to_string()), "").unwrap() }
    assert!(fingerprint(&d).unwrap_err().contains("too many"));
}

#[test]
fn output_is_only_ever_text_and_web_links() {
    let read = |json: &str| read_output("Mine", Path::new("/plugins/mine"), json.as_bytes());
    let out = read(
        r#"{ "news": [
            { "id": "a", "text": "Hello\u001b[31m\nthere \u202egnp.exe", "link": "https://example.com/1" },
            { "id": 7, "text": "Seven", "link": "file:///Applications/Calculator.app" },
            { "text": "No id", "link": "javascript:alert(1)" },
            { "id": "empty", "text": " " }, 5 ],
          "tasks": [
            { "id": "t", "title": "Ship it", "due": "2026-12-01T09:00:00Z", "link": "https://example.com/t" },
            { "id": 8, "title": "Some time", "due": "2026-12-01", "link": "--args" }, {} ] }"#,
    )
    .unwrap();
    let news: Vec<_> = out.news.items.iter().map(|i| (i.key.as_str(), i.text.as_str(), i.link.as_deref())).collect();
    assert_eq!(news, [("a", "Mine: Hello [31m there gnp.exe", Some("https://example.com/1")), ("7", "Mine: Seven", None), ("No id", "Mine: No id", None)]);
    assert!(out.news.complete);
    let task = |id: &str, title: &str, due, link: Option<&str>| Task { id: id.into(), title: title.into(), due, link: link.map(String::from) };
    assert_eq!(out.tasks, [task("plugin:mine:t", "Ship it", Some(1_796_115_600.0), Some("https://example.com/t")), task("plugin:mine:8", "Some time", None, None)]);
    assert_eq!(read("{}"), Some(Output { news: Findings { items: vec![], complete: true }, tasks: vec![] }));
    for bad in ["", "hello", "[]", "{} {}"] { assert_eq!(read(bad), None, "{bad:?}") }
    let many = serde_json::json!({ "news": (0..60).map(|i| serde_json::json!({ "id": i, "text": "x" })).collect::<Vec<_>>() }).to_string();
    let out = read(&many).unwrap();
    assert_eq!((out.news.items.len(), out.news.complete), (MAX_ITEMS, false));
}

#[test]
#[ignore = "runs the plugin in the folder PAWPAL_PLUGIN, for checking one by hand"]
fn a_real_plugin_runs_and_leaves_its_files_alone() {
    let d = PathBuf::from(std::env::var_os("PAWPAL_PLUGIN").expect("PAWPAL_PLUGIN is a plugin's folder"));
    let before = fingerprint(&d).unwrap();
    println!("{} → {:#?}", Plugin::load(&d).unwrap().command(), run(&d, &before, TIME_LIMIT));
    assert_eq!(fingerprint(&d).unwrap(), before);
}

/// Running real programs, with the shell every Unix has.
#[cfg(unix)]
mod running {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A plugin that runs `script`, with an argument full of things a shell would act on.
    fn script(name: &str, script: &str) -> PathBuf {
        plugin(name, &[(MANIFEST, r#"{ "name": "Mine", "run": ["sh", "run.sh", "$(touch hacked); `touch hacked` && x"] }"#), ("run.sh", script)])
    }
    fn run_now(d: &Path, limit: u64) -> Result<Output, Trouble> { run(d, &fingerprint(d).unwrap(), Duration::from_secs(limit)) }
    fn failure(d: &Path, limit: u64) -> String {
        match run_now(d, limit) { Err(Trouble::Failed(why)) => why, other => panic!("{other:?}") }
    }

    #[test]
    fn it_runs_in_its_folder_without_a_shell_or_secrets() {
        std::env::set_var("PAWPAL_TEST_SECRET", "hunter2");
        let d = script("runs", r#"printf '{"news":[{"id":"1","text":"%s|%s|%s"}]}' "$1" "${PAWPAL_TEST_SECRET:-none}" "$(basename "$PWD")""#);
        let out = run_now(&d, 20).unwrap();
        assert_eq!(out.news.items[0].text, "Mine: $(touch hacked); `touch hacked` && x|none|mine");
        assert!(!d.join("hacked").exists(), "the argument was passed on as it is");
    }

    #[test]
    fn a_program_in_the_folder_can_be_run_by_its_name() {
        let d = plugin("own", &[(MANIFEST, r#"{ "name": "Own", "run": ["go"] }"#), ("go", "#!/bin/sh\necho '{}'\n")]);
        std::fs::set_permissions(d.join("go"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(run_now(&d, 20).is_ok());
    }

    #[test]
    fn it_is_not_run_once_its_files_changed() {
        let d = script("changed", "touch data/ran; echo '{}'");
        std::fs::create_dir(d.join(DATA)).unwrap();
        let approved = fingerprint(&d).unwrap();
        std::fs::write(d.join("run.sh"), "touch data/ran; echo '{ }'").unwrap();
        assert_eq!(run(&d, &approved, Duration::from_secs(20)), Err(Trouble::Changed));
        assert!(!d.join("data/ran").exists());
    }

    #[test]
    fn links_and_files_others_can_change_are_refused() {
        let d = script("links", "echo '{}'");
        std::os::unix::fs::symlink("/etc/hosts", d.join("lib")).unwrap();
        assert!(fingerprint(&d).unwrap_err().contains("lib is a link"));
        std::fs::remove_file(d.join("lib")).unwrap();
        std::fs::set_permissions(d.join("run.sh"), std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(fingerprint(&d).unwrap_err().contains("can change run.sh"));
        std::fs::set_permissions(d.join("run.sh"), std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(fingerprint(&d).unwrap_err().contains("can change its folder"));
    }

    #[test]
    fn what_goes_wrong_is_explained() {
        assert_eq!(failure(&script("fails", "echo first >&2; echo 'No token yet' >&2; echo >&2; exit 3"), 20), "No token yet");
        assert_eq!(failure(&script("silent", "exit 1"), 20), "it stopped with an error");
        assert!(failure(&script("chatty", "echo hello"), 20).contains("JSON"));
        assert!(failure(&script("flood", "while :; do echo xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx; done"), 20).contains("too much"));
        let missing = plugin("missing", &[(MANIFEST, r#"{ "name": "x", "run": ["pawpal-no-such-program"] }"#)]);
        assert!(failure(&missing, 20).contains("couldn't be started"));
    }

    #[test]
    fn one_that_hangs_is_stopped_with_all_it_started() {
        let d = script("hangs", "mkdir -p data; (sleep 3; touch data/still-running) & sleep 30");
        let began = std::time::Instant::now();
        assert!(failure(&d, 1).contains("longer than 1 seconds"));
        assert!(began.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(3000));
        assert!(!d.join("data/still-running").exists());
    }
}
