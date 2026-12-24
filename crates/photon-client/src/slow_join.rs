//! Joining a room whose homeserver takes its time.
//!
//! A homeserver answers a join only once it is in the room, which can take minutes for a big
//! one, while the SDK gives up on a request after half a minute. The homeserver goes on
//! joining all the same, and asking again waits for the join already under way.

use std::future::Future;

use matrix_sdk::{Error, HttpError};

/// How often to ask before giving up, which is five minutes of waiting.
const TRIES: u8 = 10;

/// Run `join`, and again whenever the homeserver has not answered in time.
///
/// # Errors
/// What the homeserver answered, or that it did not answer the last time either.
pub async fn wait_for_join<T, F>(join: impl Fn() -> F) -> Result<T, Error>
where
    F: Future<Output = Result<T, Error>>,
{
    for _ in 1..TRIES {
        match join().await {
            Err(error) if ran_out_of_time(&error) => {
                tracing::info!("the homeserver is still joining the room; waiting on");
            }
            answer => return answer,
        }
    }
    join().await
}

/// Whether the homeserver took the request and did not answer in time. A homeserver that could
/// not be reached joins nothing.
fn ran_out_of_time(error: &Error) -> bool {
    let Error::Http(error) = error else {
        return false;
    };
    let HttpError::Reqwest(error) = &**error else {
        return false;
    };
    #[cfg(not(target_arch = "wasm32"))]
    if error.is_connect() {
        return false;
    }
    error.is_timeout()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::Client;
    use matrix_sdk::config::RequestConfig;
    use matrix_sdk::ruma::room_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, MockBuilder, ResponseTemplate};

    use super::*;

    async fn impatient(server: &MatrixMockServer) -> Client {
        let config = RequestConfig::new().timeout(Duration::from_millis(300));
        server
            .client_builder()
            .on_builder(|builder| builder.request_config(config))
            .build()
            .await
    }

    fn a_join() -> MockBuilder {
        Mock::given(method("POST")).and(path_regex("/join$"))
    }

    fn answer() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({"room_id": "!big:example.org"}))
    }

    #[tokio::test]
    async fn a_join_the_homeserver_is_slow_to_answer_is_waited_for() {
        let server = MatrixMockServer::new().await;
        let client = impatient(&server).await;
        a_join()
            .respond_with(answer().set_delay(Duration::from_secs(5)))
            .up_to_n_times(2)
            .expect(2)
            .mount(server.server())
            .await;
        a_join()
            .respond_with(answer())
            .expect(1)
            .mount(server.server())
            .await;

        let room = wait_for_join(|| client.join_room_by_id(room_id!("!big:example.org"))).await;
        assert_eq!(room.unwrap().room_id(), "!big:example.org");
    }

    #[tokio::test]
    async fn a_refusal_is_not_asked_again() {
        let server = MatrixMockServer::new().await;
        let client = impatient(&server).await;
        let refusal = json!({"errcode": "M_FORBIDDEN", "error": "no"});
        a_join()
            .respond_with(ResponseTemplate::new(403).set_body_json(refusal))
            .expect(1)
            .mount(server.server())
            .await;

        let room = wait_for_join(|| client.join_room_by_id(room_id!("!big:example.org"))).await;
        assert!(room.is_err());
    }
}
