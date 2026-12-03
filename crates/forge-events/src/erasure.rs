use forge_types::PlatformId;
use serde::{Deserialize, Serialize};

use crate::TypedEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformDataErased {
    pub platform_id: PlatformId,
}

impl TypedEvent for PlatformDataErased {
    const KIND: &'static str = "platform.data.erased";
}
