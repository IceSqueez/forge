pub mod webhook {
    pub const WEBHOOK_NAME: &str = "webhook_name";
}

pub(crate) mod posted {
    pub(crate) const MESSAGE_ID: &str = "message_id";
    pub(crate) const EMBED_COUNT: &str = "embed_count";
}

pub(crate) mod failed {
    pub(crate) const REASON: &str = "reason";
    pub(crate) const DETAIL: &str = "detail";
    pub(crate) const STATUS_CODE: &str = "status_code";
}

pub(crate) mod rate_limited {
    pub(crate) const RETRY_AFTER_SECS: &str = "retry_after_secs";
}
