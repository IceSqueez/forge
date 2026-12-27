use forge_components::{TrArgs, tr, tr_lookup};
use forge_platform_core::{CollectionFailure, OptionHint};

pub fn option_failure_message(failure: &CollectionFailure) -> String {
    match failure {
        CollectionFailure::NotConnected => tr!("integration_qa_field_unavailable"),
        CollectionFailure::Unauthorized => tr!("integration_qa_options_unauthorized"),
        CollectionFailure::RateLimited => tr!("integration_qa_options_rate_limited"),
        CollectionFailure::InvalidInput { .. } => tr!("integration_qa_options_rejected"),
        CollectionFailure::Transport => tr!("integration_qa_options_transport"),
        CollectionFailure::NotOwned
        | CollectionFailure::CapacityReached
        | CollectionFailure::NotEligible
        | CollectionFailure::Unsupported => tr!("integration_qa_options_not_listable"),
    }
}

pub fn option_hint_text(hint: &OptionHint) -> String {
    let args = hint.args.iter().fold(TrArgs::new(), |args, (name, value)| {
        args.set(name, value.as_str())
    });
    tr_lookup(hint.key, Some(&args))
}

#[cfg(test)]
mod tests {
    use forge_storage::Language;
    use rstest::rstest;

    use super::*;
    use crate::test_support::{install_language, message_in};

    fn plain(text: String) -> String {
        text.replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    mod option_failure_message {
        use super::*;

        #[rstest]
        #[case::not_connected(CollectionFailure::NotConnected, "integration_qa_field_unavailable")]
        #[case::unauthorized(
            CollectionFailure::Unauthorized,
            "integration_qa_options_unauthorized"
        )]
        #[case::rate_limited(CollectionFailure::RateLimited, "integration_qa_options_rate_limited")]
        #[case::invalid_input(
            CollectionFailure::InvalidInput {
                field: Some("scene".to_owned()),
                message: forge_types::MessageRef::new(forge_types::MessageCode::from_static(
                    "obs",
                    "scene_not_in_obs",
                )),
            },
            "integration_qa_options_rejected"
        )]
        #[case::transport(CollectionFailure::Transport, "integration_qa_options_transport")]
        #[case::not_owned(CollectionFailure::NotOwned, "integration_qa_options_not_listable")]
        #[case::capacity_reached(
            CollectionFailure::CapacityReached,
            "integration_qa_options_not_listable"
        )]
        #[case::not_eligible(CollectionFailure::NotEligible, "integration_qa_options_not_listable")]
        fn shows_forge_message_of_failure_kind(
            #[case] failure: CollectionFailure,
            #[case] key: &str,
        ) {
            install_language(Language::Uk);
            let expected = message_in(Language::Uk, key);
            assert_ne!(expected, key, "uk {key} is missing");

            assert_eq!(option_failure_message(&failure), expected);
        }
    }

    mod option_hint_text {
        use super::*;

        #[rstest]
        #[case::with_argument(
            OptionHint::new("option_hint_current_scene").arg("scene", "Main"),
            "Зараз: Main (В ЕФІРІ)"
        )]
        #[case::live(OptionHint::new("option_hint_live"), "в ефірі")]
        #[case::hidden(OptionHint::new("option_hint_hidden"), "приховане")]
        fn resolves_through_ui_bundle(#[case] hint: OptionHint, #[case] expected: &str) {
            install_language(Language::Uk);

            assert_eq!(plain(option_hint_text(&hint)), expected);
        }
    }
}
