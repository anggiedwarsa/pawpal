//! News from GitHub and Forgejo (or Gitea) servers: reviews asked of the user, mentions, assignments and
//! failed checks (on Forgejo, passed ones too). GitHub's notifications say why they were sent; Forgejo's don't, so there the pull requests
//! and issues waiting for the user are looked up instead.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::web::{self, Failure};
use crate::domain::{shorten, web_link};

/// How often each account is checked (seconds).
pub const REFRESH_EVERY: f64 = 5.0 * 60.0;
/// Items asked for at a time.
const PAGE: usize = 30;
/// The user's newest open pull requests on Forgejo whose checks are followed.
const CHECKED: usize = 3;
const MAX_TITLE: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    GitHub,
    Forgejo,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ForgeAccount {
    pub kind: ForgeKind,
    /// The server's address without a trailing slash, such as `https://codeberg.org`.
    pub url: String,
    pub token: String,
}

/// Leaves the token out, so it can't end up in a log.
impl std::fmt::Debug for ForgeAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "ForgeAccount({:?}, {})", self.kind, self.url) }
}

impl ForgeAccount {
    pub fn github(token: &str) -> ForgeAccount { ForgeAccount { kind: ForgeKind::GitHub, url: "https://github.com".into(), token: token.trim().into() } }

    /// None when `server` isn't an https address (`scm.example.com` will do).
    pub fn forgejo(server: &str, token: &str) -> Option<ForgeAccount> {
        let s = server.trim();
        let host = s.strip_prefix("https://").unwrap_or(s).trim_end_matches('/');
        if host.is_empty() || host.contains("://") || host.contains(['@', '?', '#']) { return None }
        Some(ForgeAccount { kind: ForgeKind::Forgejo, url: web_link(&format!("https://{host}"))?, token: token.trim().into() })
    }

    /// What it's called in menus: "GitHub", or the server ("scm.example.com").
    pub fn name(&self) -> String {
        match self.kind {
            ForgeKind::GitHub => "GitHub".into(),
            ForgeKind::Forgejo => self.url.trim_start_matches("https://").into(),
        }
    }
}

/// Something to tell the user.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Tells it apart from the others.
    pub key: String,
    pub text: String,
    pub link: Option<String>,
    /// It needs something from the user, unlike checks that passed.
    pub waiting: bool,
}

/// What one check of an account found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Findings {
    pub items: Vec<Item>,
    /// Nothing was cut off or unreadable, so whatever isn't here is dealt with.
    pub complete: bool,
}

/// Which items are known already, so each is told once. One that was dealt with and comes back is news again.
#[derive(Default)]
pub struct Seen(Option<HashSet<String>>);

impl Seen {
    /// The items that are new since the last check; on the first one, what's there is only remembered.
    pub fn fresh(&mut self, f: Findings) -> Vec<Item> {
        let keys: HashSet<String> = f.items.iter().map(|i| i.key.clone()).collect();
        let Some(known) = &mut self.0 else {
            self.0 = Some(keys);
            return vec![];
        };
        let new = f.items.into_iter().filter(|i| !known.contains(&i.key)).collect();
        if f.complete { *known = keys } else { known.extend(keys) }
        new
    }
}

/// What's known about the checks of the user's pull requests on Forgejo, so that ones already finished
/// aren't asked about again.
#[derive(Clone, Default)]
pub struct Checks {
    /// The latest commit of each pull request, by its page and when it last changed.
    heads: HashMap<String, (String, String)>,
    /// How the checks of each commit ended, for those that didn't fail.
    done: HashMap<String, Outcome>,
    /// When the newest pull request seen so far was made.
    newest: String,
}

/// How a commit's checks ended.
#[derive(Clone, Copy, PartialEq)]
enum Outcome {
    Failed,
    Passed,
    /// Nothing to tell: they passed with a warning, or before PawPal followed the pull request.
    Quiet,
}

/// Asks the server what's waiting. Slow (several requests), so call it off the main thread.
pub fn check(a: &ForgeAccount, checks: &mut Checks) -> Result<Findings, Failure> {
    let auth = match a.kind {
        ForgeKind::GitHub => format!("Authorization: Bearer {}", a.token),
        ForgeKind::Forgejo => format!("Authorization: token {}", a.token),
    };
    let ask = |path: &str| {
        let base = match a.kind {
            ForgeKind::GitHub => "https://api.github.com".to_string(),
            ForgeKind::Forgejo => format!("{}/api/v1", a.url),
        };
        let text = web::get_private(&format!("{base}{path}"), &[&auth, "Accept: application/json"])?;
        // A sign-in page or the like, rather than the server's API.
        serde_json::from_str::<Value>(&text).map_err(|_| Failure::Status(404))
    };
    match a.kind {
        ForgeKind::GitHub => {
            let list = ask(&format!("/notifications?per_page={PAGE}"))?;
            Ok(Findings { complete: is_whole(&list), items: github_items(&list) })
        }
        ForgeKind::Forgejo => forgejo(&ask, checks),
    }
}

/// Whether a list came back short of a full page (servers may be set to smaller pages than asked for).
fn is_whole(list: &Value) -> bool { list.as_array().is_some_and(|l| l.len() < PAGE.min(20)) }

fn title(v: &Value) -> String { shorten(v.as_str().unwrap_or("Untitled"), MAX_TITLE) }

/// GitHub's unread notifications that ask something of the user.
fn github_items(list: &Value) -> Vec<Item> {
    list.as_array().into_iter().flatten().filter_map(github_item).collect()
}

fn github_item(n: &Value) -> Option<Item> {
    let (reason, subject) = (n["reason"].as_str()?, &n["subject"]);
    let (repo, title) = (n["repository"]["full_name"].as_str()?, title(&subject["title"]));
    let text = match reason {
        "review_requested" => format!("👀 Review requested: “{title}” ({repo})"),
        "mention" | "team_mention" => format!("💬 You were mentioned in “{title}” ({repo})"),
        "assign" => format!("📌 “{title}” was assigned to you ({repo})"),
        "approval_requested" => format!("🚦 A deployment needs your approval: “{title}” ({repo})"),
        // Finished runs are all sent this way; only the title says how it went.
        "ci_activity" if title.to_lowercase().contains("fail") => format!("❌ {title} ({repo})"),
        _ => return None,
    };
    let home = format!("https://github.com/{repo}");
    let link = match subject["url"].as_str().and_then(|u| u.strip_prefix("https://api.github.com/repos/")) {
        Some(path) if path.contains("/pulls/") || path.contains("/issues/") => format!("https://github.com/{}", path.replace("/pulls/", "/pull/")),
        _ if matches!(reason, "ci_activity" | "approval_requested") => format!("{home}/actions"),
        _ => home,
    };
    Some(Item { key: format!("{}:{reason}", n["id"].as_str()?), text, link: web_link(&link), waiting: true })
}

/// Why something on Forgejo is waiting for the user.
#[derive(Clone, Copy)]
enum Why {
    Review,
    Assigned,
    Mentioned,
}

fn forgejo(ask: &dyn Fn(&str) -> Result<Value, Failure>, checks: &mut Checks) -> Result<Findings, Failure> {
    let mut found = Findings { complete: true, ..Default::default() };
    for (why, filter) in [(Why::Review, "type=pulls&review_requested=true"), (Why::Assigned, "assigned=true"), (Why::Mentioned, "mentioned=true")] {
        let list = ask(&format!("/repos/issues/search?state=open&limit={PAGE}&{filter}"))?;
        found.complete &= is_whole(&list);
        for i in forgejo_items(&list, why) {
            // Asked to review and mentioned in the same one: said once, for the first reason.
            if !found.items.iter().any(|o| o.link.is_some() && o.link == i.link) { found.items.push(i) }
        }
    }
    let mine = ask(&format!("/repos/issues/search?state=open&limit={CHECKED}&type=pulls&created=true"))?;
    // Reading checks takes a permission the rest doesn't, so without it they're just left out.
    match finished_checks(ask, &mine, checks) {
        Ok(finished) => found.items.extend(finished),
        Err(_) => found.complete = false,
    }
    Ok(found)
}

fn forgejo_items(list: &Value, why: Why) -> Vec<Item> {
    let item = |i: &Value| {
        let link = web_link(i["html_url"].as_str()?)?;
        let (title, repo) = (title(&i["title"]), i["repository"]["full_name"].as_str().unwrap_or("?"));
        let (key, text) = match why {
            Why::Review => ("review", format!("👀 Review requested: “{title}” ({repo})")),
            Why::Assigned => ("assigned", format!("📌 “{title}” was assigned to you ({repo})")),
            Why::Mentioned => ("mentioned", format!("💬 You were mentioned in “{title}” ({repo})")),
        };
        Some(Item { key: format!("{key}:{link}"), text, link: Some(link), waiting: true })
    };
    list.as_array().into_iter().flatten().filter_map(item).collect()
}

/// The pull requests in `mine` whose latest commit passed or failed its checks.
fn finished_checks(ask: &dyn Fn(&str) -> Result<Value, Failure>, mine: &Value, checks: &mut Checks) -> Result<Vec<Item>, Failure> {
    let mut out = Vec::new();
    let (mut heads, mut done, mut newest) = (HashMap::new(), HashMap::new(), checks.newest.clone());
    for pr in mine.as_array().into_iter().flatten().take(CHECKED) {
        let (Some(repo), Some(number), Some(page)) = (pr["repository"]["full_name"].as_str(), pr["number"].as_u64(), pr["html_url"].as_str()) else { continue };
        let changed = pr["updated_at"].as_str().unwrap_or("").to_string();
        let created = pr["created_at"].as_str().unwrap_or("");
        // An older one that's only followed now because a newer one was closed.
        let moved_up = !checks.heads.contains_key(page) && created <= checks.newest.as_str();
        if created > newest.as_str() { newest = created.to_string() }
        let sha = match checks.heads.get(page).filter(|(at, _)| *at == changed) {
            Some((_, sha)) => sha.clone(),
            None => ask(&format!("/repos/{repo}/pulls/{number}"))?["head"]["sha"].as_str().unwrap_or("").to_string(),
        };
        if sha.is_empty() { continue }
        heads.insert(page.to_string(), (changed, sha.clone()));
        let outcome = match checks.done.get(&sha) {
            Some(&outcome) => outcome,
            None => match ask(&format!("/repos/{repo}/commits/{sha}/status"))?["state"].as_str() {
                Some("failure" | "error") => Outcome::Failed,
                Some("success") if !moved_up => Outcome::Passed,
                Some("success" | "warning") => Outcome::Quiet,
                // Still running, or no checks (yet).
                _ => continue,
            },
        };
        // Failed ones are asked about again, since they may be re-run on the same commit.
        if outcome != Outcome::Failed { done.insert(sha.clone(), outcome); }
        let (key, what) = match outcome {
            Outcome::Failed => ("checks", "❌ Checks failed"),
            Outcome::Passed => ("passed", "✅ Checks passed"),
            Outcome::Quiet => continue,
        };
        out.push(Item { key: format!("{key}:{sha}"), text: format!("{what}: “{}” ({repo})", title(&pr["title"])), link: web_link(page), waiting: outcome == Outcome::Failed });
    }
    *checks = Checks { heads, done, newest };
    Ok(out)
}

#[cfg(test)]
#[path = "forge_tests.rs"]
mod tests;
