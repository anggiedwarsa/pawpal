//! Unit tests for data/program.rs. What it does with a program that's slow or prints too much is tested with
//! plugins (see `plugins_tests`).

use super::*;

#[test]
#[cfg(unix)]
fn a_program_gets_its_input_and_what_it_prints_is_read() {
    let done = run(Command::new("cat"), Some("Am I free at 3?"), Duration::from_secs(10)).unwrap();
    assert!(done.status.success());
    assert_eq!((done.out.as_slice(), done.err.as_slice()), ("Am I free at 3?".as_bytes(), &[][..]));
    let done = run(Command::new("cat"), None, Duration::from_secs(10)).unwrap();
    assert!(done.out.is_empty(), "it doesn't wait for input there isn't");
}

#[test]
fn a_program_that_is_not_there_says_so() {
    assert!(matches!(run(Command::new("pawpal-no-such-program"), Some("x"), Duration::from_secs(1)), Err(Unfinished::NotStarted(_))));
}
