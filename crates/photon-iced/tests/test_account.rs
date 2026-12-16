//! The test-account back-end opens only with the test passphrase. Building its core is left to
//! the isolated harness: it opens the data and config directories of whoever runs it.
#![cfg(feature = "test-account")]

use photon_iced::test_account::{PASSPHRASE_ENV, TestAccountError, passphrase};

#[test]
fn without_the_passphrase_the_test_account_does_not_start() {
    for missing in [None, Some(String::new())] {
        let result = passphrase(missing.clone());

        assert!(
            matches!(result, Err(TestAccountError::NoPassphrase)),
            "{missing:?} must be refused, got {result:?}"
        );
    }
}

#[test]
fn the_refusal_names_the_variable_to_set() {
    let text = TestAccountError::NoPassphrase.to_string();

    assert!(text.contains(PASSPHRASE_ENV), "{text}");
}

#[test]
fn a_set_passphrase_is_used() {
    let result = passphrase(Some("test passphrase".to_owned()));

    assert!(
        result.as_deref().is_ok_and(|p| p == "test passphrase"),
        "{result:?}"
    );
}
