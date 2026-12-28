//! Unit tests for domain/event.rs.

use super::*;

#[test]
fn only_web_addresses_can_be_opened() {
    assert_eq!(web_link(" https://example.com/a?b=c ").as_deref(), Some("https://example.com/a?b=c"));
    assert_eq!(web_link("http://localhost:3000").as_deref(), Some("http://localhost:3000"));
    for bad in ["", "https://", "file:///etc/passwd", "/Applications/Calculator.app", "-a Calculator", "javascript:alert(1)", "https://a.com/x y", "https://a.com/\u{7}"] {
        assert_eq!(web_link(bad), None, "{bad:?}");
    }
}

#[test]
fn text_is_shortened_onto_one_line() {
    assert_eq!(shorten("  Build\n finished ", 40), "Build finished");
    assert_eq!(shorten("abcdef", 6), "abcdef");
    assert_eq!(shorten("abcdefg", 6), "abcde…");
    assert_eq!(shorten("ééééééé", 6), "ééééé…", "counted in characters, not bytes");
}
