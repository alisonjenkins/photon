//! What the spike bin accepts on its command line.

use std::time::Duration;

#[cfg(feature = "bin")]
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
            exit_after: None,
            link: None,
        })
    );
}

#[test]
fn exit_after_alone_keeps_the_real_account() {
    assert_eq!(
        parse(&["--exit-after", "2"]),
        Ok(Launch {
            backend: Backend::Real,
            exit_after: Some(Duration::from_secs(2)),
            link: None,
        })
    );
}

#[test]
fn a_test_account_restores_its_saved_session() {
    assert_eq!(
        parse(&["--test-account", "--exit-after", "5"]),
        Ok(Launch {
            backend: Backend::TestAccount,
            exit_after: Some(Duration::from_secs(5)),
            link: None,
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
            exit_after: None,
            link: None,
        })
    );
}

#[test]
fn exit_after_closes_the_window_after_that_many_seconds() {
    assert_eq!(
        parse(&["--fake", "--exit-after", "3"]),
        Ok(Launch {
            backend: Backend::InMemory,
            exit_after: Some(Duration::from_secs(3)),
            link: None,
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

#[cfg(feature = "bin")]
#[test]
fn a_call_key_is_pressed_only_when_it_is_all_that_was_asked() {
    let key = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        photon_iced::launch::call_key(&args)
    };
    assert_eq!(key(&["--toggle-mute"]), Some(CallKey::Mute));
    assert_eq!(key(&["--toggle-deafen"]), Some(CallKey::Deafen));
    assert_eq!(key(&["--save-clip"]), Some(CallKey::SaveClip));
    assert_eq!(key(&[]), None);
    assert_eq!(key(&["--fake", "--toggle-mute"]), None);
}

#[test]
fn a_matrix_link_is_kept_for_the_shell_and_another_is_not_taken() {
    for link in [
        "matrix:r/photon:example.org",
        "MATRIX:roomid/abc:example.org/e/event",
        "https://matrix.to/#/#photon:example.org",
    ] {
        let launch = parse(&[link]).map(|launch| (launch.backend, launch.link));
        assert_eq!(launch, Ok((Backend::Real, Some(link.to_owned()))));
    }
    for other in ["https://example.org", "matrix", "file:///etc/passwd"] {
        assert_eq!(parse(&[other]), Err(LaunchError::Unknown(other.to_owned())));
    }
}
