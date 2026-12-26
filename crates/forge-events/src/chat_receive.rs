use serde::{Deserialize, Serialize};

use crate::TypedEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatReceiveHealth {
    Healthy,
    Unhealthy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatReceiveHealthChanged {
    pub health: ChatReceiveHealth,
}

impl TypedEvent for ChatReceiveHealthChanged {
    const KIND: &'static str = "chat.receive.health";
}
