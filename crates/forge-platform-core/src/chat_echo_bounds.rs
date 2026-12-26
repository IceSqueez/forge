use std::time::Duration;

use forge_net::{CallClass, GatewayTimings};

const GATEWAY_SEND_CALL_CEILING: Duration = GatewayTimings::DEFAULT
    .max_throttle_wait
    .saturating_add(CallClass::Interactive.total_budget());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatEchoBounds {
    pub echo_bound: Duration,
    pub send_call_ceiling: Duration,
}

impl ChatEchoBounds {
    pub const fn over_gateway(echo_bound: Duration) -> Self {
        Self {
            echo_bound,
            send_call_ceiling: GATEWAY_SEND_CALL_CEILING,
        }
    }
}
