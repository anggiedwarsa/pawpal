//! Unit tests for data/web.rs.

use super::*;

#[test]
fn a_token_cannot_break_out_of_its_header() {
    assert_eq!(config("https://a.com/?q=\"x\"", &["Accept: x"]), "url = \"https://a.com/?q=\\\"x\\\"\"\nheader = \"Accept: x\"\n");
    let c = config("https://a.com", &["Authorization: token a\\\"\nurl = \"https://evil.com"]);
    assert_eq!(c.lines().count(), 2, "still one address and one header: {c}");
    assert!(c.ends_with("token a\\\\\\\"url = \\\"https://evil.com\"\n"));
}

#[test]
fn the_status_is_told_from_the_body() {
    assert_eq!(split_status("{\"a\":1}\n\n200"), Ok("{\"a\":1}\n".into()));
    assert_eq!(split_status("\n204"), Ok(String::new()));
    assert_eq!(split_status("{\"message\":\"Bad credentials\"}\n401"), Err(Failure::Status(401)));
    assert_eq!(split_status("\n000"), Err(Failure::Status(0)));
    assert_eq!(split_status(""), Err(Failure::Offline));
    assert!(Failure::Status(401).is_refusal() && Failure::Status(403).is_refusal());
    assert!(!Failure::Status(500).is_refusal() && !Failure::Offline.is_refusal());
}

#[test]
fn text_is_encoded_for_an_address() {
    assert_eq!(encode("São Paulo"), "S%C3%A3o%20Paulo");
    assert_eq!(encode("a-b_c.d~1&x=/"), "a-b_c.d~1%26x%3D%2F");
}

/// A server on this computer that answers one request with `answer`, and gives back what it was asked.
fn serve_once(answer: &'static str) -> (String, std::thread::JoinHandle<String>) {
    use std::io::{BufRead, BufReader};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/x", server.local_addr().unwrap());
    let asked = std::thread::spawn(move || {
        let (mut s, _) = server.accept().unwrap();
        let mut asked = String::new();
        let mut r = BufReader::new(s.try_clone().unwrap());
        while !asked.ends_with("\r\n\r\n") { if r.read_line(&mut asked).unwrap() == 0 { break } }
        s.write_all(answer.as_bytes()).unwrap();
        asked
    });
    (url, asked)
}

#[test]
fn pages_are_fetched_with_their_headers() {
    let (url, asked) = serve_once("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
    assert_eq!(get(&url, &["X-Test: \"quoted\""]).as_deref(), Some("hello"));
    assert!(asked.join().unwrap().contains("X-Test: \"quoted\"\r\n"));
    let (url, asked) = serve_once("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    assert_eq!(fetch(&url, &[], &[]), Err(Failure::Status(404)));
    asked.join().unwrap();
}

#[test]
fn tokens_are_never_sent_without_encryption() {
    // Nothing accepts on this port: the request must be refused before connecting.
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let url = format!("http://{}/", server.local_addr().unwrap());
    assert_eq!(get_private(&url, &["Authorization: token secret"]), Err(Failure::Offline));
    assert!(server.accept().is_err(), "no connection was made");
}
