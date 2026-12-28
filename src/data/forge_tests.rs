//! Unit tests for data/forge.rs.

use std::cell::RefCell;

use serde_json::json;

use super::*;

fn item(key: &str) -> Item { Item { key: key.into(), text: key.into(), link: None } }
fn found(keys: &[&str], complete: bool) -> Findings { Findings { items: keys.iter().map(|k| item(k)).collect(), complete } }
fn keys(items: &[Item]) -> Vec<&str> { items.iter().map(|i| i.key.as_str()).collect() }

#[test]
fn a_server_can_be_typed_without_https_but_never_with_http() {
    let url = |s: &str| ForgeAccount::forgejo(s, "t").map(|a| a.url);
    assert_eq!(url(" scm.example.com/ ").as_deref(), Some("https://scm.example.com"));
    assert_eq!(url("https://example.com/git/").as_deref(), Some("https://example.com/git"));
    for bad in ["", "https://", "http://scm.example.com", "ftp://x", "me@scm.example.com", "scm example"] { assert_eq!(url(bad), None, "{bad:?}") }
    assert_eq!(ForgeAccount::forgejo("scm.example.com", "t").unwrap().name(), "scm.example.com");
    assert_eq!(ForgeAccount::github(" abc\n"), ForgeAccount { kind: ForgeKind::GitHub, url: "https://github.com".into(), token: "abc".into() });
    assert_eq!(ForgeAccount::github("t").name(), "GitHub");
}

#[test]
fn a_token_is_never_logged() {
    assert!(!format!("{:?}", ForgeAccount::github("ghp_secret")).contains("secret"));
}

#[test]
fn each_item_is_told_once_until_it_is_dealt_with() {
    let mut s = Seen::default();
    assert!(s.fresh(found(&["a"], true)).is_empty(), "what's waiting at the start isn't news");
    assert_eq!(keys(&s.fresh(found(&["a", "b"], true))), ["b"]);
    assert!(s.fresh(found(&["a", "b"], true)).is_empty());
    assert!(s.fresh(found(&["a"], true)).is_empty());
    assert_eq!(keys(&s.fresh(found(&["a", "b"], true))), ["b"], "asked again after it was dealt with");
    assert!(s.fresh(found(&["a"], false)).is_empty());
    assert!(s.fresh(found(&["a", "b"], true)).is_empty(), "b was only cut off, not dealt with");
}

fn notification(id: &str, reason: &str, title: &str, url: Value) -> Value {
    json!({ "id": id, "reason": reason, "subject": { "title": title, "url": url }, "repository": { "full_name": "me/app" } })
}

#[test]
fn github_notifications_that_need_the_user_are_told() {
    let list = json!([
        notification("1", "review_requested", "Add login", json!("https://api.github.com/repos/me/app/pulls/12")),
        notification("2", "mention", "Crash", json!("https://api.github.com/repos/me/app/issues/3")),
        notification("3", "ci_activity", "CI workflow run failed for main branch", Value::Null),
        notification("4", "ci_activity", "CI workflow run succeeded for main branch", Value::Null),
        notification("5", "subscribed", "Chatter", Value::Null),
        notification("6", "assign", "Docs", json!("https://api.github.com/repos/me/app/issues/9")),
        notification("7", "approval_requested", "Deploy", Value::Null),
        notification("8", "mention", "abc", json!("https://api.github.com/repos/me/app/commits/abc")),
        json!({ "id": "9" }),
    ]);
    let got = github_items(&list);
    let links: Vec<_> = got.iter().map(|i| (i.key.as_str(), i.link.as_deref().unwrap())).collect();
    assert_eq!(
        links,
        [
            ("1:review_requested", "https://github.com/me/app/pull/12"),
            ("2:mention", "https://github.com/me/app/issues/3"),
            ("3:ci_activity", "https://github.com/me/app/actions"),
            ("6:assign", "https://github.com/me/app/issues/9"),
            ("7:approval_requested", "https://github.com/me/app/actions"),
            ("8:mention", "https://github.com/me/app"),
        ]
    );
    assert_eq!(got[0].text, "👀 Review requested: “Add login” (me/app)");
    assert!(github_items(&json!({ "message": "Bad credentials" })).is_empty());
}

fn issue(number: u64, title: &str) -> Value {
    json!({ "number": number, "title": title, "html_url": format!("https://scm.example.com/team/app/pulls/{number}"), "updated_at": "2026-12-01T00:00:00Z",
            "repository": { "full_name": "team/app" } })
}

/// A pretend Forgejo with one review, that one also a mention, and pull request 7 whose commit is in `state`.
fn server<'a>(asked: &'a RefCell<Vec<String>>, state: &'a RefCell<&'static str>) -> impl Fn(&str) -> Result<Value, Failure> + 'a {
    move |path| {
        asked.borrow_mut().push(path.to_string());
        Ok(match path {
            p if p.contains("review_requested") => json!([issue(5, "Fix login")]),
            p if p.contains("assigned") => json!([issue(6, "Docs")]),
            p if p.contains("mentioned") => json!([issue(5, "Fix login")]),
            p if p.contains("created") => json!([issue(7, "Mine")]),
            "/repos/team/app/pulls/7" => json!({ "head": { "sha": "abc" } }),
            "/repos/team/app/commits/abc/status" => json!({ "state": *state.borrow() }),
            _ => return Err(Failure::Status(404)),
        })
    }
}

#[test]
fn forgejo_reviews_mentions_and_failed_checks_are_found() {
    let (asked, state) = (RefCell::new(vec![]), RefCell::new("failure"));
    let f = forgejo(&server(&asked, &state), &mut Checks::default()).unwrap();
    assert!(f.complete);
    assert_eq!(
        keys(&f.items),
        ["review:https://scm.example.com/team/app/pulls/5", "assigned:https://scm.example.com/team/app/pulls/6", "checks:abc"],
        "a review that's also a mention is said once"
    );
    assert_eq!(f.items[2].text, "❌ Checks failed: “Mine” (team/app)");
    assert_eq!(f.items[2].link.as_deref(), Some("https://scm.example.com/team/app/pulls/7"));
}

#[test]
fn finished_checks_are_not_asked_about_again() {
    let (asked, state) = (RefCell::new(vec![]), RefCell::new("pending"));
    let mut checks = Checks::default();
    let mut round = || {
        asked.borrow_mut().clear();
        let f = forgejo(&server(&asked, &state), &mut checks).unwrap();
        (asked.borrow().len(), f.items.iter().any(|i| i.key == "checks:abc"))
    };
    assert_eq!(round(), (6, false), "four searches, the pull request and its checks");
    assert_eq!(round(), (5, false), "still running: only the checks again");
    *state.borrow_mut() = "failure";
    assert_eq!(round(), (5, true));
    assert_eq!(round(), (4, true), "failed: remembered without asking");
}

#[test]
fn without_permission_to_read_checks_the_rest_still_works() {
    let ask = |path: &str| if path.starts_with("/repos/issues/search") { Ok(json!([issue(5, "Fix login")])) } else { Err(Failure::Status(403)) };
    let f = forgejo(&ask, &mut Checks::default()).unwrap();
    assert_eq!((f.items.len(), f.complete), (1, false));
    assert_eq!(forgejo(&|_| Err(Failure::Status(401)), &mut Checks::default()), Err(Failure::Status(401)));
}

#[test]
#[ignore = "asks the real servers, for checking by hand"]
fn real_servers_turn_down_a_wrong_token() {
    for a in [ForgeAccount::github("wrong"), ForgeAccount::forgejo("codeberg.org", "wrong").unwrap()] {
        let r = check(&a, &mut Checks::default());
        assert!(r.as_ref().is_err_and(|e| e.is_refusal()), "{}: {r:?}", a.name());
    }
}

#[test]
fn odd_answers_are_skipped() {
    assert!(forgejo_items(&json!([{ "title": "no page" }, { "html_url": "javascript:x" }]), Why::Mentioned).is_empty());
    let mine = json!([{ "title": "no number" }, issue(8, "No commit")]);
    let ask = |_: &str| Ok(json!({}));
    assert_eq!(failed_checks(&ask, &mine, &mut Checks::default()), Ok(vec![]));
    assert!(!is_whole(&json!({ "message": "x" })) && !is_whole(&json!(vec![0; 20])) && is_whole(&json!([])));
}
