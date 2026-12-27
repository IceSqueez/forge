use std::time::Duration;

use crate::probe::PROBE_TIMEOUT;
use crate::supervisor::{
    CONNECT_TIMEOUT, EXPRESSION_POLL_INTERVAL, EXPRESSION_POLL_TIMEOUT, HANDSHAKE_REPLY_TIMEOUT,
    RECONNECT_BASE_DELAY, RECONNECT_MAX_DELAY, REQUEST_SWEEP_INTERVAL, TOKEN_APPROVAL_TIMEOUT,
};
use crate::vts::request::REQUEST_TIMEOUT;

#[derive(Clone, Copy, Debug)]
pub struct VTubeTiming {
    pub reconnect_base_delay: Duration,
    pub reconnect_max_delay: Duration,
    pub connect_timeout: Duration,
    pub probe_timeout: Duration,
    pub request_timeout: Duration,
    pub request_sweep_interval: Duration,
    pub handshake_reply_timeout: Duration,
    pub token_approval_timeout: Duration,
    pub expression_poll_interval: Duration,
    pub expression_poll_timeout: Duration,
}

impl Default for VTubeTiming {
    fn default() -> Self {
        Self {
            reconnect_base_delay: RECONNECT_BASE_DELAY,
            reconnect_max_delay: RECONNECT_MAX_DELAY,
            connect_timeout: CONNECT_TIMEOUT,
            probe_timeout: PROBE_TIMEOUT,
            request_timeout: REQUEST_TIMEOUT,
            request_sweep_interval: REQUEST_SWEEP_INTERVAL,
            handshake_reply_timeout: HANDSHAKE_REPLY_TIMEOUT,
            token_approval_timeout: TOKEN_APPROVAL_TIMEOUT,
            expression_poll_interval: EXPRESSION_POLL_INTERVAL,
            expression_poll_timeout: EXPRESSION_POLL_TIMEOUT,
        }
    }
}

impl VTubeTiming {
    pub(crate) fn unresponsive_threshold(&self) -> Duration {
        self.request_timeout
            .saturating_add(self.request_sweep_interval)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod unresponsive_threshold {
        use super::*;

        #[rstest]
        #[case::adds_one_sweep(
            Duration::from_millis(100),
            Duration::from_millis(7),
            Duration::from_millis(107)
        )]
        #[case::saturates_at_max(Duration::MAX, Duration::from_secs(1), Duration::MAX)]
        fn is_request_timeout_plus_sweep(
            #[case] request_timeout: Duration,
            #[case] sweep: Duration,
            #[case] expected: Duration,
        ) {
            let timing = VTubeTiming {
                request_timeout,
                request_sweep_interval: sweep,
                ..VTubeTiming::default()
            };

            assert_eq!(timing.unresponsive_threshold(), expected);
        }
    }
}
