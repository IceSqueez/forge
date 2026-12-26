use forge_types::{MessageArg, MessageRef, SubActionOutcome, UserText};

pub fn message_of(text: &UserText) -> &MessageRef {
    match text {
        UserText::Message(message) => message,
        UserText::Verbatim(verbatim) => panic!("expected a coded message, got {verbatim:?}"),
    }
}

pub fn failure_message(outcome: &SubActionOutcome) -> &MessageRef {
    match outcome {
        SubActionOutcome::Failed(text) => message_of(text),
        other => panic!("expected Failed, got {other:?}"),
    }
}

pub fn code_of(message: &MessageRef) -> String {
    message.code().to_string()
}

pub fn detail_of(message: &MessageRef) -> Option<&str> {
    message.detail().map(|detail| detail.as_str())
}

pub fn verbatim_arg<'a>(message: &'a MessageRef, name: &str) -> Option<&'a str> {
    match message.arg(name) {
        Some(MessageArg::Verbatim(text)) => Some(text.as_str()),
        _ => None,
    }
}

pub fn rejected_field(text: &UserText) -> Option<&str> {
    let UserText::Message(message) = text else {
        return None;
    };
    match message.arg("field") {
        Some(MessageArg::StepFields { keys, .. }) if keys.len() == 1 => Some(keys[0].as_str()),
        _ => None,
    }
}

pub fn nested_problem(text: &UserText) -> Option<&MessageRef> {
    let UserText::Message(message) = text else {
        return None;
    };
    match message.arg("problem") {
        Some(MessageArg::Message(problem)) => Some(problem),
        _ => None,
    }
}

pub fn is_field_problem(text: &UserText, key: &str, code: &str) -> bool {
    rejected_field(text) == Some(key)
        && nested_problem(text).is_some_and(|problem| problem.code().to_string() == code)
}
