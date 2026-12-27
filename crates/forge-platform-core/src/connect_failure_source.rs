use forge_types::MessageRef;

pub trait ConnectFailureSource: Send + Sync {
    fn last_connect_failure(&self) -> Option<MessageRef>;
}
