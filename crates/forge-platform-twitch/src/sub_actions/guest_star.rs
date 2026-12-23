use crate::error::TwitchError;
use forge_registry::{TextEditor, TextField};

use crate::account::identity::{SelfIdentity, resolve_user_id};
use crate::helix::HelixTransport;
use crate::vocabulary::config_keys;

const SESSION_ID_TEMPLATE: &str = "%guest_star.session_id%";

pub(crate) const SESSION_ID: TextField = TextField {
    key: config_keys::SESSION_ID,
    label: "Session ID",
    editor: TextEditor::Line {
        placeholder: SESSION_ID_TEMPLATE,
    },
    default: SESSION_ID_TEMPLATE,
    required: true,
};

pub(crate) const GUEST_LOGIN: TextField = TextField {
    key: config_keys::TARGET_USER_LOGIN,
    label: "Guest Login",
    editor: TextEditor::Line {
        placeholder: "%user_login%",
    },
    default: "",
    required: true,
};

pub(crate) const SLOT_ID: TextField = TextField {
    key: config_keys::SLOT_ID,
    label: "Slot ID",
    editor: TextEditor::Line { placeholder: "1" },
    default: "",
    required: true,
};

pub(crate) struct GuestStarContext {
    pub(crate) self_id: String,
    pub(crate) guest_id: String,
}

impl GuestStarContext {
    pub(crate) async fn resolve(
        transport: &dyn HelixTransport,
        identity: &SelfIdentity,
        target_login: &str,
    ) -> Result<Self, TwitchError> {
        let self_id = identity.user_id().await?;
        let guest_id = resolve_user_id(transport, target_login).await?;
        Ok(Self { self_id, guest_id })
    }
}
