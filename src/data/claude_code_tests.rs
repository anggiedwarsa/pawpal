//! Unit tests for data/claude_code.rs. They only touch files of their own, never the user's Claude Code settings.

use super::*;

const EXE: &str = "/Applications/PawPal.app/Contents/MacOS/PawPal";

fn hook(kind: &str) -> Option<Notice> {
    let input = json!({ "hook_event_name": "Notification", "cwd": "/Users/me/dock_pet/", "message": "…", "notification_type": kind }).to_string();
    read_hook(input.as_bytes(), 100.0)
}

#[test]
fn a_question_is_urgent_and_goes_stale_but_being_done_can_wait() {
    let n = hook("permission_prompt").unwrap();
    assert_eq!((n.text.as_str(), n.urgent, n.until), ("🤖 Claude needs your OK in dock_pet", true, Some(700.0)));
    assert!(hook("agent_needs_input").unwrap().urgent && hook("elicitation_dialog").unwrap().urgent);
    let n = hook("idle_prompt").unwrap();
    assert_eq!((n.text.as_str(), n.urgent, n.until), ("🤖 Claude's done in dock_pet. Your turn!", false, None));
    assert_eq!(hook("auth_success"), None);
}

#[test]
fn odd_hook_input_says_nothing() {
    assert_eq!(read_hook("not json".as_bytes(), 0.0), None);
    assert_eq!(read_hook("{}".as_bytes(), 0.0), None);
    let n = read_hook(r#"{"notification_type":"idle_prompt"}"#.as_bytes(), 0.0).unwrap();
    assert_eq!(n.text, "🤖 Claude's done. Your turn!");
    let n = read_hook(r#"{"notification_type":"idle_prompt","cwd":"C:\\work\\site"}"#.as_bytes(), 0.0).unwrap();
    assert_eq!(n.text, "🤖 Claude's done in site. Your turn!");
}

#[test]
fn connecting_and_disconnecting_leaves_everything_else_alone() {
    let before = json!({
        "model": "opus",
        "hooks": {
            "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }],
            "Notification": [{ "matcher": "", "hooks": [{ "type": "command", "command": "my-own-alert" }] }]
        },
        "env": { "A": "1" }
    });
    let on = with_hook(before.clone(), Some(EXE)).unwrap();
    assert_eq!(on["hooks"]["Notification"].as_array().unwrap().len(), 2);
    assert_eq!(on["hooks"]["Notification"][0], before["hooks"]["Notification"][0]);
    assert_eq!(on.as_object().unwrap().keys().collect::<Vec<_>>(), ["model", "hooks", "env"], "in the order the user had them");
    assert_eq!(with_hook(on.clone(), Some(EXE)).unwrap(), on, "connecting twice adds it once");
    assert_eq!(with_hook(on, None).unwrap(), before);
}

#[test]
fn a_hook_of_the_users_in_the_same_group_survives() {
    let mixed = json!({ "hooks": { "Notification": [{ "hooks": [{ "command": format!("'/old/PawPal' {FLAG}") }, { "command": "mine" }] }] } });
    assert_eq!(with_hook(mixed, None).unwrap(), json!({ "hooks": { "Notification": [{ "hooks": [{ "command": "mine" }] }] } }));
}

#[test]
fn empty_settings_go_back_to_empty() {
    let on = with_hook(json!({}), Some(EXE)).unwrap();
    assert!(is_ours(&on["hooks"]["Notification"][0]["hooks"][0]));
    assert_eq!(with_hook(on, None).unwrap(), json!({}));
    assert_eq!(with_hook(json!({}), None).unwrap(), json!({}));
}

#[test]
fn unexpected_settings_are_refused() {
    for odd in [json!([]), json!({ "hooks": [] }), json!({ "hooks": { "Notification": {} } })] { assert!(with_hook(odd, Some(EXE)).is_err()) }
}

#[test]
fn the_file_is_backed_up_and_broken_ones_are_untouched() {
    let dir = std::env::temp_dir().join(format!("pawpal-claude-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("settings.json");
    assert!(!is_connected(&file));
    connect(&file, Some(EXE)).unwrap();
    assert!(is_connected(&file), "made from scratch");
    let original = "{\n  \"model\": \"opus\"\n}\n";
    std::fs::write(&file, original).unwrap();
    connect(&file, Some("/Users/o'neil/PawPal")).unwrap();
    assert!(is_connected(&file));
    if cfg!(unix) { assert!(std::fs::read_to_string(&file).unwrap().contains(r"'/Users/o'\\''neil/PawPal' --claude-hook"), "quoted for the shell") }
    assert_eq!(std::fs::read_to_string(dir.join("settings.json.before-pawpal")).unwrap(), original);
    connect(&file, None).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    std::fs::write(&file, "{ // a comment\n}").unwrap();
    assert!(connect(&file, Some(EXE)).unwrap_err().contains("left alone"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ // a comment\n}");
    std::fs::remove_dir_all(dir).unwrap();
}
