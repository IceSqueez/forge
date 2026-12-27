use forge_types::MessageCode;

use crate::vocabulary::INTEGRATION_ID;

pub(crate) const EDIT_MESSAGE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_edit_message");
pub(crate) const EMBED: MessageCode = MessageCode::from_static(INTEGRATION_ID, "label_embed");
pub(crate) const ERROR: MessageCode = MessageCode::from_static(INTEGRATION_ID, "label_error");
pub(crate) const OK: MessageCode = MessageCode::from_static(INTEGRATION_ID, "label_ok");
pub(crate) const POST_EMBED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_post_embed");
pub(crate) const POST_TEXT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_post_text");
pub(crate) const READY: MessageCode = MessageCode::from_static(INTEGRATION_ID, "label_ready");
pub(crate) const RECENT_POSTS: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_recent_posts");
pub(crate) const TEST_WEBHOOK: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_test_webhook");
pub(crate) const NEVER_SENT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_never_sent");
pub(crate) const NO_CHANNEL_BOUND: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_no_channel_bound");
pub(crate) const BIND_CHANNEL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_bind_channel");
pub(crate) const CHANNEL_BINDINGS: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_channel_bindings");
pub(crate) const BINDINGS_EMPTY: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_bindings_empty");
pub(crate) const DELETE_WEBHOOK_BODY: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_delete_webhook_body");
pub(crate) const DELETE_WEBHOOK_TITLE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_delete_webhook_title");
pub(crate) const EDIT_BINDING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_edit_binding");
pub(crate) const NAME: MessageCode = MessageCode::from_static(INTEGRATION_ID, "label_name");
pub(crate) const NAME_LOCKED: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_name_locked");
pub(crate) const TEST_POST: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_test_post");
pub(crate) const TEST_POSTING: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_test_posting");
pub(crate) const WEBHOOK_STORAGE_NOTE: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_webhook_storage_note");
pub(crate) const WEBHOOK_URL: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_webhook_url");
pub(crate) const WEBHOOK_URL_HINT: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_webhook_url_hint");
