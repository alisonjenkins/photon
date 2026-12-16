//! What the spike bin accepts on its command line.

use std::time::Duration;

use photon_iced::launch::{Backend, Launch, LaunchError};

fn parse(args: &[&str]) -> Result<Launch, LaunchError> {
    Launch::parse(args.iter().map(ToString::to_string))
}

#[test]
fn the_spike_refuses_to_start_without_the_in_memory_back_end() {
    let result = parse(&[]);

    assert!(
        result
            .as_ref()
            .is_err_and(|e| e.to_string().contains("--fake")),
        "the spike must not reach a real account, and must name the flag to pass: {result:?}"
    );
}

#[test]
fn a_test_account_restores_its_saved_session() {
    assert_eq!(
        parse(&["--test-account", "--exit-after", "5"]),
        Ok(Launch {
            backend: Backend::TestAccount,
            exit_after: Some(Duration::from_secs(5))
        })
    );
}

#[test]
fn asking_for_both_back_ends_is_refused() {
    let result = parse(&["--fake", "--test-account"]);

    assert!(
        result.as_ref().is_err_and(|e| {
            let text = e.to_string();
            text.contains("--fake") && text.contains("--test-account")
        }),
        "the refusal must name both flags: {result:?}"
    );
}

#[test]
fn the_in_memory_back_end_opens_until_closed() {
    assert_eq!(
        parse(&["--fake"]),
        Ok(Launch {
            backend: Backend::InMemory,
            exit_after: None
        })
    );
}

#[test]
fn exit_after_closes_the_window_after_that_many_seconds() {
    assert_eq!(
        parse(&["--fake", "--exit-after", "3"]),
        Ok(Launch {
            backend: Backend::InMemory,
            exit_after: Some(Duration::from_secs(3))
        })
    );
}

#[test]
fn a_bad_exit_after_names_the_value() {
    let result = parse(&["--fake", "--exit-after", "soon"]);

    assert!(
        result
            .as_ref()
            .is_err_and(|e| e.to_string().contains("soon")),
        "{result:?}"
    );
}

#[test]
fn an_unknown_argument_is_named() {
    let result = parse(&["--fake", "--real"]);

    assert!(
        result
            .as_ref()
            .is_err_and(|e| e.to_string().contains("--real")),
        "{result:?}"
    );
}
