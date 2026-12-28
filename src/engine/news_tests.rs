//! Unit tests for engine/news.rs.

use super::*;

fn notice(text: &str) -> Notice { Notice { text: text.into(), ..Default::default() } }

fn said(news: &mut News, mood: Mood) -> Option<String> { news.next(0.0, mood).map(|n| n.0) }

#[test]
fn news_is_told_in_order_one_at_a_time() {
    let mut n = News::default();
    n.add(notice("one"));
    n.add(notice("two"));
    assert_eq!(said(&mut n, Mood::Free).as_deref(), Some("one"));
    assert_eq!(said(&mut n, Mood::Free).as_deref(), Some("two"));
    assert_eq!(said(&mut n, Mood::Free), None);
}

#[test]
fn clicking_opens_only_web_links() {
    let mut n = News::default();
    n.add(Notice { link: Some("https://example.com".into()), ..notice("Build failed") });
    assert_eq!(n.next(0.0, Mood::Free), Some(("Build failed Click me to open it 🔗".into(), Some(ClickAction::Open("https://example.com".into())))));
    n.add(Notice { link: Some("/Applications/Calculator.app".into()), ..notice("Sneaky") });
    assert_eq!(n.next(0.0, Mood::Free), Some(("Sneaky".into(), None)));
}

#[test]
fn only_urgent_news_interrupts_and_nothing_shows_while_sharing() {
    let mut n = News::default();
    n.add(notice("later"));
    n.add(Notice { urgent: true, ..notice("now") });
    assert_eq!(said(&mut n, Mood::Private), None);
    assert_eq!(said(&mut n, Mood::Busy).as_deref(), Some("now"), "urgent news jumps the queue");
    assert_eq!(said(&mut n, Mood::Busy), None);
    assert_eq!(said(&mut n, Mood::Free).as_deref(), Some("later"), "the rest waited");
}

#[test]
fn a_pile_is_summed_up_but_stays_in_the_menu() {
    let mut n = News::default();
    for i in 0..5 { n.add(notice(&format!("news {i}"))) }
    assert_eq!(said(&mut n, Mood::Busy), None);
    assert!(said(&mut n, Mood::Free).unwrap().starts_with("📬 5 updates"));
    assert_eq!(said(&mut n, Mood::Free), None, "summed up once");
    assert_eq!(n.recent.iter().map(|r| r.text.as_str()).next(), Some("news 4"), "newest first");
    assert_eq!(n.recent.len(), 5);
}

#[test]
fn stale_news_repeats_and_blanks_are_dropped() {
    let mut n = News::default();
    n.add(Notice { until: Some(100.0), ..notice("Rain soon") });
    assert_eq!(n.next(100.0, Mood::Free), None, "it's raining already");
    n.add(notice("same"));
    n.add(notice("same"));
    n.add(notice("  \n "));
    assert_eq!(said(&mut n, Mood::Free).as_deref(), Some("same"));
    assert_eq!(said(&mut n, Mood::Free), None);
}

#[test]
fn a_flood_keeps_only_the_latest() {
    let mut n = News::default();
    for i in 0..(MAX_WAITING + 20) { n.add(notice(&format!("news {i}"))) }
    assert_eq!((n.waiting.len(), n.recent.len()), (MAX_WAITING, MAX_RECENT));
    assert_eq!(n.waiting.back().map(|w| w.text.clone()), Some(format!("news {}", MAX_WAITING + 19)));
}
