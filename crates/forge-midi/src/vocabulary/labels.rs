use forge_types::MessageCode;

use crate::vocabulary::INTEGRATION_ID;

pub(crate) const SEND_CC: MessageCode = MessageCode::from_static(INTEGRATION_ID, "label_send_cc");
pub(crate) const SEND_NOTE_OFF: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_send_note_off");
pub(crate) const SEND_NOTE_ON: MessageCode =
    MessageCode::from_static(INTEGRATION_ID, "label_send_note_on");
pub(crate) const SEND_RAW: MessageCode = MessageCode::from_static(INTEGRATION_ID, "label_send_raw");
