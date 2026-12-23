//! What the spike bin accepts on its command line.

use std::time::Duration;

use photon_core::outside_keys::CallKey;
use photon_iced::launch::{Backend, Launch, LaunchError};

fn parse(args: &[&str]) -> Result<Launch, LaunchError> {
    Launch::parse(args.iter().map(ToString::to_string))
}

#[test]
fn a_bare_launch_opens_the_real_account() {
    assert_eq!(
        parse(&[]),
        Ok(Launch {
            backend: Backend::Real,
            exit_after: None
        })
    );
}

#[test]
fn exit_after_alone_keeps_the_real_account() {
    assert_eq!(
        parse(&["--exit-after", "2"]),
        Ok(Launch {
            backend: Backend::Real,
            exit_after: Some(Duration::from_secs(2))
        })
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
    let result = parse(&["--fake", "--bogus"]);

    assert!(
        result
            .as_ref()
            .is_err_and(|e| e.to_string().contains("--bogus")),
        "{result:?}"
    );
}

#[test]
fn a_call_key_is_pressed_only_when_it_is_all_that_was_asked() {
    let key = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        photon_iced::launch::call_key(&args)
    };
    assert_eq!(key(&["--toggle-mute"]), Some(CallKey::Mute));
    assert_eq!(key(&["--toggle-deafen"]), Some(CallKey::Deafen));
    assert_eq!(key(&[]), None);
    assert_eq!(key(&["--fake", "--toggle-mute"]), None);
}
