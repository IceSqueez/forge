use serde::{Deserialize, Serialize};

use crate::message::code::MessageCode;
use crate::message::reference::MessageRef;
use crate::message::verbatim::VerbatimText;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserText {
    Message(MessageRef),
    Verbatim(VerbatimText),
}

impl UserText {
    pub fn code_or_text(&self) -> String {
        match self {
            Self::Message(message) => message.code().to_string(),
            Self::Verbatim(text) => text.as_str().to_owned(),
        }
    }
}

impl From<MessageCode> for UserText {
    fn from(code: MessageCode) -> Self {
        Self::Message(MessageRef::new(code))
    }
}

impl From<MessageRef> for UserText {
    fn from(message: MessageRef) -> Self {
        Self::Message(message)
    }
}

impl From<VerbatimText> for UserText {
    fn from(text: VerbatimText) -> Self {
        Self::Verbatim(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::arg::MessageArg;

    mod code_or_text {
        use super::*;

        #[test]
        fn names_code_of_coded_text() {
            let code = MessageCode::from_static("test", "greeting");
            let coded = UserText::from(
                MessageRef::new(code.clone()).with_arg("name", VerbatimText::new("Ada")),
            );

            assert_eq!(coded.code_or_text(), code.to_string());
        }

        #[test]
        fn returns_verbatim_text_unchanged() {
            assert_eq!(
                UserText::from(VerbatimText::new("raw text")).code_or_text(),
                "raw text"
            );
        }
    }

    mod message_arg_from {
        use super::*;

        #[test]
        fn keeps_coded_form() {
            let code = MessageCode::from_static("test", "greeting");
            let coded = MessageRef::new(code).with_arg("name", VerbatimText::new("Ada"));

            assert_eq!(
                MessageArg::from(UserText::from(coded.clone())),
                MessageArg::Message(Box::new(coded))
            );
        }

        #[test]
        fn keeps_verbatim_form() {
            assert_eq!(
                MessageArg::from(UserText::from(VerbatimText::new("raw"))),
                MessageArg::Verbatim(VerbatimText::new("raw"))
            );
        }
    }
}
