use crate::documents::closure::ClosureRegistries;
use crate::pack::ExecutableContent;
use crate::pack::import_review::executable_content;
use crate::setup::documents::SetupDocuments;

pub fn setup_executable_content(
    documents: &SetupDocuments,
    registries: ClosureRegistries<'_>,
) -> Vec<ExecutableContent> {
    executable_content(&documents.configuration, registries.sub_actions)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_speech_types::{AssignmentStrategy, IgnoreProfile};
    use forge_storage::TtsPipelineSettings;
    use forge_types::{QueueId, Variant};

    use super::*;
    use crate::documents::model::ActionDocument;
    use crate::setup::documents::{SETUP_DOCUMENTS_VERSION, TtsDocument, VoicesDocument};
    use crate::test_support::{FixtureRegistries, HTTP_STEP, action, no_documents, step};

    fn setup_with(configuration: crate::documents::model::PackDocuments) -> SetupDocuments {
        SetupDocuments {
            version: SETUP_DOCUMENTS_VERSION,
            configuration,
            global_values: BTreeMap::from([("greeting".to_owned(), Variant::Int(1))]),
            clip_hotkeys: Vec::new(),
            tts: TtsDocument {
                pipeline: TtsPipelineSettings::default(),
                filter_rules: Vec::new(),
            },
            voices: VoicesDocument {
                aliases: Vec::new(),
                strategy: AssignmentStrategy::default(),
                ignore_profile: IgnoreProfile::default(),
            },
            settings: BTreeMap::from([("ui.language".to_owned(), "uk".to_owned())]),
        }
    }

    mod setup_executable_content {
        use super::*;

        #[test]
        fn lists_configuration_executables() {
            let mut configuration = no_documents();
            configuration.actions.push(ActionDocument::of(
                &action("Greet", QueueId::new(), vec![step(HTTP_STEP, &[])]),
                Vec::new(),
            ));
            let registries = FixtureRegistries::new();

            let executable =
                setup_executable_content(&setup_with(configuration), registries.closure());

            assert_eq!(
                executable,
                [ExecutableContent::HttpStep {
                    action: "Greet".to_owned(),
                    kind_id: HTTP_STEP.to_owned()
                }]
            );
        }
    }
}
