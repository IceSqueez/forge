use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{Mutex, mpsc, oneshot};

use crate::error::VTubeError;
use crate::vts::protocol::new_request;

pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) struct PendingRequest {
    pub(crate) request_id: String,
    pub(crate) payload: String,
    pub(crate) respond_to: oneshot::Sender<Value>,
}

pub(crate) type ReqTxSlot = Arc<Mutex<mpsc::UnboundedSender<PendingRequest>>>;

pub(crate) async fn round_trip(
    req_tx: &mpsc::UnboundedSender<PendingRequest>,
    msg_type: &str,
    data: Value,
    limit: Duration,
) -> Result<Value, VTubeError> {
    let req = new_request(msg_type, data);
    let request_id = req.request_id.clone();
    let payload = serde_json::to_string(&req).map_err(VTubeError::Json)?;
    let (respond_to, rx) = oneshot::channel();
    req_tx
        .send(PendingRequest {
            request_id,
            payload,
            respond_to,
        })
        .map_err(|_| VTubeError::NotConnected)?;
    tokio::time::timeout(limit, rx)
        .await
        .map_err(|_| VTubeError::Timeout)?
        .map_err(|_| VTubeError::NotConnected)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    mod round_trip {
        use super::*;

        const LIMIT: Duration = Duration::from_secs(5);

        async fn answered_round_trip() -> (Value, String, Value) {
            let (req_tx, mut req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let peer = tokio::spawn(async move {
                let req = req_rx.recv().await.unwrap();
                let sent: Value = serde_json::from_str(&req.payload).unwrap();
                req.respond_to.send(json!({ "ok": 1 })).unwrap();
                (req.request_id, sent)
            });
            let reply = round_trip(
                &req_tx,
                "HotkeyTriggerRequest",
                json!({ "hotkeyID": "hk" }),
                LIMIT,
            )
            .await
            .unwrap();
            let (request_id, sent) = peer.await.unwrap();
            (reply, request_id, sent)
        }

        #[tokio::test]
        async fn returns_reply() {
            let (reply, _, _) = answered_round_trip().await;

            assert_eq!(reply, json!({ "ok": 1 }));
        }

        #[tokio::test]
        async fn sends_request_envelope() {
            let (_, request_id, sent) = answered_round_trip().await;

            assert_eq!(
                (&sent["requestID"], &sent["messageType"], &sent["data"]),
                (
                    &json!(request_id),
                    &json!("HotkeyTriggerRequest"),
                    &json!({ "hotkeyID": "hk" })
                )
            );
        }

        #[tokio::test]
        async fn returns_not_connected_when_channel_closed() {
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            drop(req_rx);

            let result = round_trip(&req_tx, "APIStateRequest", json!({}), LIMIT).await;

            assert!(matches!(result, Err(VTubeError::NotConnected)));
        }

        #[tokio::test]
        async fn returns_not_connected_when_reply_dropped() {
            let (req_tx, mut req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            tokio::spawn(async move {
                drop(req_rx.recv().await);
            });

            let result = round_trip(&req_tx, "APIStateRequest", json!({}), LIMIT).await;

            assert!(matches!(result, Err(VTubeError::NotConnected)));
        }

        #[tokio::test(start_paused = true)]
        async fn times_out_past_limit() {
            let (req_tx, _req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let started = tokio::time::Instant::now();

            let result = round_trip(&req_tx, "APIStateRequest", json!({}), LIMIT).await;

            assert!(matches!(result, Err(VTubeError::Timeout)) && started.elapsed() >= LIMIT);
        }
    }
}
