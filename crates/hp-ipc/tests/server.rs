//! What a client hears from the server side of a connection.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use std::sync::Arc;
use std::time::Duration;

use hp_ipc::server::{HELLO, Notices, Service, serve};
use hp_ipc::{IpcError, RpcClient, RpcError, RpcRequest};
use serde_json::{Value, json};
use tokio_util::task::TaskTracker;

const LONGEST: usize = 1 << 10;
const SOON: Duration = Duration::from_secs(5);

/// Answers with as many letters as it is asked for.
struct Letters;

#[allow(
    clippy::unused_async_trait_impl,
    reason = "a service of a test knows everything at once"
)]
impl Service for Letters {
    const LONGEST_FRAME: usize = LONGEST;

    fn hello(&self, _: Value) -> Result<Value, RpcError> {
        Ok(json!({}))
    }

    async fn handle(&self, request: RpcRequest) -> Result<Value, RpcError> {
        let count = request.params.as_u64().unwrap();
        Ok(json!("a".repeat(count.try_into().unwrap())))
    }

    fn greeted(&self, client: &Notices) {
        assert!(!client.tell("news", json!("a".repeat(LONGEST))));
        assert!(client.tell("news", json!("short")));
    }
}

#[tokio::test]
async fn an_answer_too_long_for_a_frame_is_an_error_and_not_silence() {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    tokio::spawn(serve(theirs, Arc::new(Letters), TaskTracker::new()));
    let (client, mut told) = RpcClient::with_notices(ours, LONGEST);
    client.call(HELLO, json!({}), SOON).await.unwrap();
    let refused = client.call("letters", json!(LONGEST), SOON).await;
    assert!(
        matches!(&refused, Err(IpcError::Rpc(error)) if error.code == RpcError::INTERNAL_ERROR),
        "{refused:?}"
    );
    // The connection goes on, and what did not fit into a notice does not end it either.
    let short = client.call("letters", json!(3), SOON).await.unwrap();
    assert_eq!(short, json!("aaa"));
    assert_eq!(told.recv().await.unwrap().params, json!("short"));
}
