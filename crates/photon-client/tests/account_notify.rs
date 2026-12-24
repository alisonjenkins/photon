//! The account's push rules: which reach the homeserver, that a change shows before the next
//! sync, and that waiting ends when another client changes them.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use std::time::Duration;

use matrix_sdk::ruma::push::{NewPatternedPushRule, NewPushRule, Ruleset};
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use photon_api::account_notify::{AccountNotify, NotifyChange};
use photon_api::room_notify::NotifyMode;
use photon_client::{
    PasswordCredentials, SignedIn, account_notify, change_account_notify, sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

async fn signed_in(store: &std::path::PathBuf) -> (MatrixMockServer, SignedIn) {
    let server = homeserver::password_homeserver("syt_account_access", "ACCOUNTDEV").await;
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        store,
    )
    .await
    .expect("sign in");
    sync_rules(&server, &session, None).await;
    (server, session)
}

/// The homeserver tells the client the default push rules, and `keyword`'s.
async fn sync_rules(server: &MatrixMockServer, session: &SignedIn, keyword: Option<&str>) {
    let mut rules = Ruleset::server_default(user_id!("@alice:example.org"));
    if let Some(word) = keyword {
        let rule = NewPatternedPushRule::new(word.to_owned(), word.to_owned(), Vec::new());
        rules
            .insert(NewPushRule::Content(rule), None, None)
            .expect("a valid rule");
    }
    server
        .mock_sync()
        .ok_and_run(&session.client, |builder| {
            builder.add_global_account_data(EventFactory::new().push_rules(rules));
        })
        .await;
}

/// Take `times` of `verb` to the push rules whose path ends in `path`.
async fn take(server: &MatrixMockServer, verb: &str, path: &str, times: u64) {
    Mock::given(method(verb))
        .and(path_regex(format!("/pushrules/global/{path}$")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .expect(times)
        .mount(server.server())
        .await;
}

async fn change(session: &SignedIn, change: NotifyChange) {
    change_account_notify(session, change)
        .await
        .expect("the rule is taken");
}

#[tokio::test]
async fn a_default_changes_encrypted_and_other_rooms_alike() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir.path().join("store")).await;
    let before = account_notify(&session, None).await;
    assert_eq!(before.direct, Some(NotifyMode::All));

    take(&server, "PUT", r"underride/\.m\.rule\.message/actions", 1).await;
    take(&server, "PUT", r"underride/\.m\.rule\.encrypted/actions", 1).await;
    take(&server, "PUT", r"underride/.*poll.*/actions", 2).await;
    change(&session, NotifyChange::Groups(NotifyMode::Mentions)).await;
    let after = account_notify(&session, None).await;
    let groups = Some(NotifyMode::Mentions);
    assert_eq!(after, AccountNotify { groups, ..before });
}

#[tokio::test]
async fn mentions_of_everyone_can_be_turned_off() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir.path().join("store")).await;
    let before = account_notify(&session, None).await;
    assert_eq!(before.everyone, Some(true));

    take(&server, "PUT", r"override/\.m\.rule\.is_room_mention/enabled", 1).await;
    change(&session, NotifyChange::Everyone(false)).await;
    let after = account_notify(&session, None).await;
    let everyone = Some(false);
    assert_eq!(after, AccountNotify { everyone, ..before });
}

#[tokio::test]
async fn a_keyword_can_be_removed_before_the_next_sync() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir.path().join("store")).await;
    take(&server, "PUT", "content/lunch", 1).await;
    take(&server, "DELETE", "content/lunch", 1).await;

    change(&session, NotifyChange::AddKeyword("lunch".to_owned())).await;
    assert_eq!(account_notify(&session, None).await.keywords, ["lunch"]);
    change(&session, NotifyChange::RemoveKeyword("lunch".to_owned())).await;
    assert!(account_notify(&session, None).await.keywords.is_empty());
}

#[tokio::test]
async fn a_refused_change_is_an_error_and_changes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    // No rule is mounted, so the homeserver answers 404.
    let (_server, session) = signed_in(&dir.path().join("store")).await;
    let before = account_notify(&session, None).await;
    let add = NotifyChange::AddKeyword("lunch".to_owned());
    assert!(change_account_notify(&session, add).await.is_err());
    assert_eq!(account_notify(&session, None).await, before);
}

#[tokio::test]
async fn a_change_on_another_client_ends_the_wait() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir.path().join("store")).await;
    let known = account_notify(&session, None).await;
    let next = account_notify(&session, Some(known));
    let sync = async {
        // Let the wait start first.
        tokio::time::sleep(Duration::from_millis(100)).await;
        sync_rules(&server, &session, Some("photon")).await;
    };
    let (next, ()) = tokio::join!(tokio::time::timeout(Duration::from_secs(10), next), sync);
    assert_eq!(next.expect("the wait ends").keywords, ["photon"]);
}

#[tokio::test]
async fn a_person_is_muted_by_one_rule_which_is_turned_off_and_on_again() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir.path().join("store")).await;
    assert!(account_notify(&session, None).await.muted.is_empty());
    take(&server, "PUT", "override/@eve:example.org", 1).await;
    take(&server, "PUT", "override/@eve:example.org/enabled", 2).await;

    let eve = |muted| NotifyChange::Person {
        user: "@eve:example.org".to_owned(),
        muted,
    };
    change(&session, eve(true)).await;
    assert_eq!(account_notify(&session, None).await.muted, ["@eve:example.org"]);
    change(&session, eve(false)).await;
    assert!(account_notify(&session, None).await.muted.is_empty());
    change(&session, eve(true)).await;
    assert_eq!(account_notify(&session, None).await.muted, ["@eve:example.org"]);
}
