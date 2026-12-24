//! What a failed sign-in tells the user.

use std::time::Duration;

use photon_api::session::SessionFailure;

fn too_many(wait: Option<Duration>) -> String {
    SessionFailure::TooManyAttempts {
        homeserver: "example.org".to_owned(),
        wait,
    }
    .to_string()
}

#[test]
fn a_wait_is_told_in_words_and_never_too_short() {
    for (wait, words) in [
        (None, "wait a while before"),
        (Some(Duration::from_millis(200)), "wait 1 second before"),
        (Some(Duration::from_secs(59)), "wait 59 seconds before"),
        (Some(Duration::from_millis(59_500)), "wait 1 minute before"),
        (Some(Duration::from_secs(61)), "wait 2 minutes before"),
        (Some(Duration::from_mins(5)), "wait 5 minutes before"),
    ] {
        let told = too_many(wait);
        assert!(told.contains(words), "{wait:?}: {told}");
    }
}

#[test]
fn a_failure_of_the_homeserver_names_it() {
    let homeserver = || "example.org".to_owned();
    for failure in [
        SessionFailure::AccountLocked {
            homeserver: homeserver(),
        },
        SessionFailure::NoConnection {
            homeserver: homeserver(),
        },
        SessionFailure::PasswordNotOffered {
            homeserver: homeserver(),
        },
        SessionFailure::ServerTrouble {
            homeserver: homeserver(),
        },
        SessionFailure::Slow {
            homeserver: homeserver(),
        },
        SessionFailure::SsoNotOffered {
            homeserver: homeserver(),
        },
    ] {
        assert!(failure.to_string().contains("example.org"), "{failure}");
    }
}
