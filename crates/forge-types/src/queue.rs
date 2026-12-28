use crate::ids::{DEFAULT_QUEUE_ID, QueueId};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    pub id: QueueId,
    pub name: String,
    pub description: String,
    pub concurrency: NonZeroU32,
}

impl Queue {
    pub fn is_serial(&self) -> bool {
        self.concurrency == NonZeroU32::MIN
    }

    pub fn is_default(&self) -> bool {
        self.id == DEFAULT_QUEUE_ID
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn queue_json(concurrency: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "id": QueueId::new(),
            "name": "q",
            "description": "",
            "concurrency": concurrency,
        })
    }

    #[rstest]
    #[case::serial(1)]
    #[case::two_slots(2)]
    #[case::largest(u32::MAX)]
    fn stored_queue_keeps_any_positive_concurrency(#[case] concurrency: u32) {
        let queue: Queue = serde_json::from_value(queue_json(concurrency.into())).unwrap();
        assert_eq!(queue.concurrency.get(), concurrency);
    }

    fn queue(id: QueueId, concurrency: u32) -> Queue {
        Queue {
            id,
            name: "q".to_owned(),
            description: String::new(),
            concurrency: NonZeroU32::new(concurrency).unwrap(),
        }
    }

    #[rstest]
    #[case::single_slot(1, true)]
    #[case::two_slots(2, false)]
    fn is_serial_only_with_single_slot(#[case] concurrency: u32, #[case] expected: bool) {
        assert_eq!(queue(QueueId::new(), concurrency).is_serial(), expected);
    }

    #[rstest]
    #[case::default_id(DEFAULT_QUEUE_ID, true)]
    #[case::fresh_id(QueueId::new(), false)]
    fn is_default_only_for_default_queue_id(#[case] id: QueueId, #[case] expected: bool) {
        assert_eq!(queue(id, 1).is_default(), expected);
    }

    #[test]
    fn stored_queue_with_no_slots_is_refused() {
        let error = serde_json::from_value::<Queue>(queue_json(0.into())).unwrap_err();
        assert!(
            error.to_string().contains("nonzero"),
            "unexpected refusal: {error}"
        );
    }
}
