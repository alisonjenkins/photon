//! Resetting the account's identity: the homeserver's question comes first, and the old key
//! backup is deleted only once the new identity is in place.
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use matrix_sdk::Client;
use matrix_sdk::encryption::recovery::RecoveryState;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::identity_reset::{self, PendingReset, ResetStep};
use photon_client::{CorrelationId, RecoveryKey, recovery};
use photon_observability_test::LogCapture;
use serde_json::{Value, json};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, Request, ResponseTemplate};

const UPLOAD: &str = r"^/_matrix/client/.*/keys/device_signing/upload$";
const VERSION: &str = r"^/_matrix/client/.*/room_keys/version";
const ACCOUNT_DATA: &str = r"^/_matrix/client/.*/user/[^/]+/account_data/";

fn missing() -> ResponseTemplate {
    ResponseTemplate::new(404).set_body_json(json!({
        "errcode": "M_NOT_FOUND",
        "error": "not found",
    }))
}

fn empty() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({}))
}

/// The key backups and account data a homeserver keeps.
#[derive(Default)]
struct Stored {
    /// The version and contents of each backup, oldest first.
    backups: Vec<(u32, Value)>,
    made: u32,
    account_data: HashMap<String, Value>,
    /// What the homeserver asks, in place of taking a new identity.
    question: Option<Value>,
}

impl Stored {
    fn versions(&self) -> Vec<u32> {
        self.backups.iter().map(|(version, _)| *version).collect()
    }

    fn backup(&mut self, request: &Request) -> ResponseTemplate {
        match request.method.as_str() {
            "GET" => self.backups.last().map_or_else(missing, |(version, made)| {
                let mut answer = made.clone();
                answer["version"] = json!(version.to_string());
                answer["count"] = json!(0);
                answer["etag"] = json!("0");
                ResponseTemplate::new(200).set_body_json(answer)
            }),
            "DELETE" => {
                self.backups.pop();
                empty()
            }
            _ => {
                self.made += 1;
                let body = request.body_json().expect("a backup");
                self.backups.push((self.made, body));
                let version = self.made.to_string();
                ResponseTemplate::new(200).set_body_json(json!({ "version": version }))
            }
        }
    }

    fn account_data(&mut self, request: &Request) -> ResponseTemplate {
        let path = request.url.path().to_owned();
        if request.method.as_str() == "PUT" {
            let body = request.body_json().expect("account data");
            self.account_data.insert(path, body);
            return empty();
        }
        self.account_data.get(&path).map_or_else(missing, |data| {
            ResponseTemplate::new(200).set_body_json(data)
        })
    }
}

/// An account with an identity and a key backup, on a server that keeps both.
struct Account {
    _server: MatrixMockServer,
    client: Client,
    stored: Arc<Mutex<Stored>>,
    id: CorrelationId,
}

impl Account {
    async fn new() -> Self {
        let server = MatrixMockServer::new().await;
        server.mock_crypto_endpoints_preset().await;
        let stored = Arc::new(Mutex::new(Stored::default()));
        let (backups, data) = (Arc::clone(&stored), Arc::clone(&stored));
        Mock::given(path_regex(VERSION))
            .respond_with(move |request: &Request| backups.lock().expect("stored").backup(request))
            .mount(server.server())
            .await;
        Mock::given(path_regex(ACCOUNT_DATA))
            .respond_with(move |request: &Request| {
                data.lock().expect("stored").account_data(request)
            })
            .mount(server.server())
            .await;
        let question = Arc::clone(&stored);
        let asks = Arc::clone(&stored);
        Mock::given(method("POST"))
            .and(path_regex(UPLOAD))
            .and(move |_: &Request| asks.lock().expect("stored").question.is_some())
            .respond_with(move |_: &Request| {
                let question = question.lock().expect("stored").question.clone();
                ResponseTemplate::new(401).set_body_json(question)
            })
            .with_priority(1)
            .mount(server.server())
            .await;
        let client = server
            .client_builder_for_crypto_end_to_end(
                &matrix_sdk::ruma::owned_user_id!("@alice:example.org"),
                &matrix_sdk::ruma::owned_device_id!("ALICE"),
            )
            .build()
            .await;
        client
            .encryption()
            .bootstrap_cross_signing(None)
            .await
            .expect("an identity");
        let id = CorrelationId::new();
        recovery::setup(&client, &id, None).await.expect("a backup");
        assert_eq!(stored.lock().expect("stored").versions(), [1]);
        Self {
            _server: server,
            client,
            stored,
            id,
        }
    }

    /// Have the homeserver answer the upload of a new identity with this question, or take
    /// the identity for `None`.
    fn asks(&self, question: impl Into<Option<Value>>) {
        self.stored.lock().expect("stored").question = question.into();
    }

    async fn identity(&self) -> Option<String> {
        let own = self.client.user_id().expect("signed in");
        let identity = self.client.encryption().get_user_identity(own).await;
        let identity = identity.expect("the store")?;
        Some(identity.master_key().get_first_key()?.to_base64())
    }

    async fn start(&self, wants: &ResetStep) -> PendingReset {
        let (step, pending) = identity_reset::start(&self.client, &self.id)
            .await
            .expect("started");
        assert_eq!(step, *wants);
        pending.expect("a reset to go on with")
    }

    fn backups(&self) -> Vec<u32> {
        self.stored.lock().expect("stored").versions()
    }
}

fn password_question() -> Value {
    json!({
        "flows": [{ "stages": ["m.login.password"] }],
        "params": {},
        "session": "abc",
    })
}

fn wrong_password() -> Value {
    let mut question = password_question();
    question["errcode"] = json!("M_FORBIDDEN");
    question["error"] = json!("Invalid password");
    question
}

fn website_question() -> Value {
    json!({
        "flows": [{ "stages": ["m.oauth"] }],
        "params": { "m.oauth": { "url": "https://account.example.org/reset" } },
        "session": "abc",
    })
}

#[tokio::test]
async fn the_password_resets_the_identity_and_only_then_is_the_backup_renewed() {
    let capture = LogCapture::new();
    capture.install_global();
    let account = Account::new().await;
    let before = account.identity().await;
    account.asks(password_question());
    let pending = account.start(&ResetStep::NeedsPassword).await;
    account.asks(None);
    assert_eq!(account.identity().await, before, "nothing changed yet");

    account.asks(wrong_password());
    let step = pending.finish(Some("not-hunter2")).await.expect("answered");
    assert_eq!(step, ResetStep::WrongPassword);
    account.asks(None);
    assert_eq!(account.identity().await, before);
    assert_eq!(account.backups(), [1], "the old backup is still there");

    let step = pending.finish(Some("hunter2")).await.expect("answered");
    assert_eq!(step, ResetStep::Done);
    assert_ne!(account.identity().await, before);
    let own = account.client.encryption().get_own_device().await;
    let own = own.expect("the store").expect("this session");
    assert!(own.is_verified_with_cross_signing());

    let key = identity_reset::renew_recovery(&account.client, &account.id)
        .await
        .expect("a new key");
    assert_eq!(account.backups(), [2], "one new backup, the old one gone");
    let recovery = account.client.encryption().recovery();
    assert_eq!(recovery.state(), RecoveryState::Enabled);
    recovery::restore(&account.client, &account.id, &key)
        .await
        .expect("the new key works");

    for event in capture.events() {
        let line = format!("{:?}", event.fields);
        assert!(!line.contains("hunter2") && !line.contains(key.expose()));
    }
    for span in capture.spans() {
        assert!(!format!("{:?}", span.fields).contains("hunter2"));
    }
}

#[tokio::test]
async fn approving_on_the_website_ends_the_wait() {
    let account = Account::new().await;
    let before = account.identity().await;
    account.asks(website_question());
    let page = "https://account.example.org/reset".to_owned();
    let pending = account.start(&ResetStep::OnWebsite(page)).await;
    let approve = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        account.asks(None);
    };
    let (step, ()) = tokio::join!(pending.finish(None), approve);
    assert_eq!(step.expect("answered"), ResetStep::Done);
    assert_ne!(account.identity().await, before);
}

#[tokio::test]
async fn giving_up_keeps_the_identity_and_the_backup() {
    let account = Account::new().await;
    let before = account.identity().await;
    account.asks(website_question());
    let page = "https://account.example.org/reset".to_owned();
    let pending = account.start(&ResetStep::OnWebsite(page)).await;
    let give_up = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        pending.cancel().await;
    };
    let (step, ()) = tokio::join!(pending.finish(None), give_up);
    assert_eq!(step.expect("answered"), ResetStep::NotApproved);
    assert_eq!(account.identity().await, before);
    assert_eq!(account.backups(), [1]);
}

#[tokio::test]
async fn a_proof_photon_cannot_give_ends_it_before_anything_changes() {
    let account = Account::new().await;
    let before = account.identity().await;
    let mut question = password_question();
    question["flows"] = json!([{ "stages": ["m.login.email.identity"] }]);
    account.asks(question);
    let (step, pending) = identity_reset::start(&account.client, &account.id)
        .await
        .expect("answered");
    assert_eq!(step, ResetStep::NotOffered);
    assert!(pending.is_none());
    assert_eq!(account.identity().await, before);
}

#[tokio::test]
async fn an_approval_page_that_is_not_a_web_page_is_never_handed_on() {
    let account = Account::new().await;
    let mut question = website_question();
    question["params"]["m.oauth"]["url"] = json!("file:///etc/passwd");
    account.asks(question);
    let (step, pending) = identity_reset::start(&account.client, &account.id)
        .await
        .expect("answered");
    assert_eq!(step, ResetStep::NotOffered);
    assert!(pending.is_none());
}

#[tokio::test]
async fn a_homeserver_that_asks_nothing_resets_at_once() {
    let account = Account::new().await;
    let before = account.identity().await;
    let (step, pending) = identity_reset::start(&account.client, &account.id)
        .await
        .expect("answered");
    assert_eq!(step, ResetStep::Done);
    assert!(pending.is_none());
    assert_ne!(account.identity().await, before);
    let _: RecoveryKey = identity_reset::renew_recovery(&account.client, &account.id)
        .await
        .expect("a new key");
}
