use std::collections::BTreeSet;

use forge_registry::{
    StepExposure, StepNode, StepReach, SubActionCategory, SubActionRegistry, walk_steps,
};
use forge_types::{IntegrationId, SubActionStep};

use crate::documents::closure::ClosureRegistries;
use crate::documents::convert::action_of;
use crate::documents::model::{ClipSourceDocument, PackDocuments};
use crate::pack::import_plan::{ExecutableContent, PackWarning};
use crate::pack::reader::StagedPack;

pub(crate) struct PackReview {
    pub(crate) warnings: Vec<PackWarning>,
    pub(crate) executable: Vec<ExecutableContent>,
}

pub(crate) fn review_pack(staged: &StagedPack, registries: ClosureRegistries<'_>) -> PackReview {
    let manifest = staged.manifest();
    let documents = staged.documents();
    let schema = registries.content_schema(
        documents
            .overlays
            .iter()
            .map(|overlay| (overlay.id.as_str(), overlay.kind_id.as_str())),
    );
    let catalog = registries.catalog(&schema);
    let mut warnings = BTreeSet::new();

    for integration in &manifest.required_integrations {
        if !integration_known(registries, integration) {
            warnings.insert(PackWarning::MissingIntegration {
                integration: integration.clone(),
            });
        }
    }
    let mut unknown_kinds: BTreeSet<String> = manifest.unknown_kinds.iter().cloned().collect();
    for action in &documents.actions {
        let action = action_of(action);
        let listing = catalog.action_references(&action);
        unknown_kinds.extend(listing.unknown_kinds.into_iter().map(|kind| kind.kind_id));
    }
    for trigger in &documents.triggers {
        if registries.triggers.get(&trigger.kind_id).is_none() {
            unknown_kinds.insert(trigger.kind_id.clone());
        }
    }
    warnings.extend(
        unknown_kinds
            .into_iter()
            .map(|kind_id| PackWarning::UnknownKind { kind_id }),
    );
    warnings.extend(
        manifest
            .unresolved_references
            .iter()
            .cloned()
            .map(|reference| PackWarning::UnresolvedReference { reference }),
    );
    warnings.extend(
        manifest
            .external_references
            .iter()
            .cloned()
            .map(|reference| PackWarning::ExternalReference { reference }),
    );
    for clip in &documents.clips {
        if clip.source == ClipSourceDocument::Missing {
            warnings.insert(PackWarning::ClipWithoutSound {
                clip: clip.name.clone(),
            });
        }
    }

    PackReview {
        warnings: warnings.into_iter().collect(),
        executable: executable_content(documents, registries.sub_actions),
    }
}

pub(crate) fn executable_content(
    documents: &PackDocuments,
    registry: &SubActionRegistry,
) -> Vec<ExecutableContent> {
    let mut executable = BTreeSet::new();
    for action in &documents.actions {
        let action = action_of(action);
        collect_executable(&action.name, &action.sub_actions, registry, &mut executable);
    }
    executable.extend(
        documents
            .scripts
            .iter()
            .map(|script| ExecutableContent::Script {
                name: script.name.clone(),
            }),
    );
    for overlay in &documents.overlays {
        executable.extend(
            overlay
                .files
                .iter()
                .map(|file| ExecutableContent::OverlaySource {
                    overlay: overlay.display_name.clone(),
                    file: file.name.clone(),
                }),
        );
    }
    executable.into_iter().collect()
}

fn integration_known(registries: ClosureRegistries<'_>, integration: &IntegrationId) -> bool {
    let owns = |owner: Option<&IntegrationId>| owner == Some(integration);
    registries
        .sub_actions
        .all()
        .any(|runner| owns(registries.sub_actions.owning_integration(runner.id())))
        || registries
            .triggers
            .all()
            .any(|descriptor| owns(registries.triggers.owning_integration(descriptor.id())))
}

fn collect_executable(
    action: &str,
    steps: &[SubActionStep],
    registry: &SubActionRegistry,
    out: &mut BTreeSet<ExecutableContent>,
) {
    walk_steps(steps, registry, StepReach::All, &mut |node| {
        let StepNode::Step(step) = node else {
            return;
        };
        let Some(runner) = registry.get(&step.kind_id) else {
            return;
        };
        let action = action.to_owned();
        let kind_id = step.kind_id.clone();
        let content = match runner.category() {
            SubActionCategory::Http => ExecutableContent::HttpStep { action, kind_id },
            SubActionCategory::Scripts => ExecutableContent::ScriptStep { action, kind_id },
            _ if runner.exposure() == StepExposure::Sensitive => ExecutableContent::SensitiveStep {
                action,
                kind_id,
                label: runner.label().to_owned(),
            },
            _ => return,
        };
        out.insert(content);
    });
}

#[cfg(test)]
mod tests {
    use forge_types::QueueId;
    use rstest::rstest;

    use super::*;
    use crate::documents::model::{
        ActionDocument, ClipDocument, OverlayDocument, OverlayFileDocument, ScriptDocument,
        TriggerDocument,
    };
    use crate::documents::reference::PackReference;
    use crate::test_support::{
        FixtureRegistries, HTTP_STEP, MODERATION_STEP, OWNED_TRIGGER, PLAIN_STEP, PLAIN_TRIGGER,
        SCRIPT_STEP, STEP_OWNER, TRIGGER_OWNER, UNMARKED_UTIL_STEP, WEBHOOK_STEP, action,
        blank_manifest, clip, no_documents, overlay, script, staged, step, trigger,
    };

    const UNKNOWN_KIND: &str = "fixture.unknown";

    fn action_document(name: &str, steps: Vec<SubActionStep>) -> ActionDocument {
        ActionDocument::of(&action(name, QueueId::new(), steps), Vec::new())
    }

    fn review(manifest: crate::pack::PackManifest, documents: PackDocuments) -> PackReview {
        let registries = FixtureRegistries::new();
        review_pack(&staged(manifest, documents), registries.closure())
    }

    mod warnings {
        use super::*;

        #[test]
        fn reports_only_integration_no_registered_kind_belongs_to() {
            let mut manifest = blank_manifest();
            manifest.required_integrations = vec![
                IntegrationId::new(STEP_OWNER),
                IntegrationId::new(TRIGGER_OWNER),
                IntegrationId::new("absent"),
            ];

            assert_eq!(
                review(manifest, no_documents()).warnings,
                [PackWarning::MissingIntegration {
                    integration: IntegrationId::new("absent")
                }]
            );
        }

        #[test]
        fn reports_each_unknown_kind_once_across_manifest_steps_and_triggers() {
            let mut manifest = blank_manifest();
            manifest.unknown_kinds =
                vec![UNKNOWN_KIND.to_owned(), "fixture.manifest_only".to_owned()];
            let mut documents = no_documents();
            documents.actions.push(action_document(
                "Acts",
                vec![step(UNKNOWN_KIND, &[]), step(PLAIN_STEP, &[])],
            ));
            documents.triggers.push(TriggerDocument::of(&trigger(
                "fixture.unknown_trigger",
                "Trigger",
                false,
            )));
            documents
                .triggers
                .push(TriggerDocument::of(&trigger(OWNED_TRIGGER, "Known", false)));
            documents
                .triggers
                .push(TriggerDocument::of(&trigger(PLAIN_TRIGGER, "Known", false)));

            assert_eq!(
                review(manifest, documents).warnings,
                [
                    "fixture.manifest_only",
                    UNKNOWN_KIND,
                    "fixture.unknown_trigger"
                ]
                .map(|kind_id| PackWarning::UnknownKind {
                    kind_id: kind_id.to_owned()
                })
            );
        }

        fn unresolved(manifest: &mut crate::pack::PackManifest, reference: PackReference) {
            manifest.unresolved_references = vec![reference];
        }

        fn external(manifest: &mut crate::pack::PackManifest, reference: PackReference) {
            manifest.external_references = vec![reference];
        }

        #[rstest]
        #[case::unresolved_reference(
            unresolved,
            |reference| PackWarning::UnresolvedReference { reference }
        )]
        #[case::external_reference(
            external,
            |reference| PackWarning::ExternalReference { reference }
        )]
        fn reports_manifest_reference(
            #[case] record: fn(&mut crate::pack::PackManifest, PackReference),
            #[case] expected: fn(PackReference) -> PackWarning,
        ) {
            let reference = PackReference {
                namespace: "scene".to_owned(),
                value: "Live".to_owned(),
            };
            let mut manifest = blank_manifest();
            record(&mut manifest, reference.clone());

            assert_eq!(
                review(manifest, no_documents()).warnings,
                [expected(reference)]
            );
        }

        #[test]
        fn reports_clip_without_sound() {
            let mut documents = no_documents();
            documents.clips.push(ClipDocument::of(
                &clip("Silent"),
                ClipSourceDocument::Missing,
            ));
            documents.clips.push(ClipDocument::of(
                &clip("Sounding"),
                ClipSourceDocument::Media {
                    media_id: "blob".to_owned(),
                },
            ));

            assert_eq!(
                review(blank_manifest(), documents).warnings,
                [PackWarning::ClipWithoutSound {
                    clip: "Silent".to_owned()
                }]
            );
        }
    }

    mod executable {
        use super::*;

        fn with_steps(documents: &mut PackDocuments, steps: Vec<SubActionStep>) {
            documents.actions.push(action_document("Acts", steps));
        }

        fn script_document(documents: &mut PackDocuments) {
            documents.scripts.push(ScriptDocument::of(&script("greet")));
        }

        fn http_step(documents: &mut PackDocuments) {
            with_steps(documents, vec![step(HTTP_STEP, &[])]);
        }

        fn disabled_http_step(documents: &mut PackDocuments) {
            let disabled = SubActionStep {
                enabled: false,
                ..step(HTTP_STEP, &[])
            };
            with_steps(documents, vec![disabled]);
        }

        fn script_step(documents: &mut PackDocuments) {
            with_steps(documents, vec![step(SCRIPT_STEP, &[])]);
        }

        fn overlay_source(documents: &mut PackDocuments) {
            documents.overlays.push(OverlayDocument::of(
                &overlay("pack-overlay", "Alert box"),
                vec![OverlayFileDocument {
                    name: "custom.css".to_owned(),
                    file: "overlays/custom.css".to_owned(),
                }],
            ));
        }

        #[rstest]
        #[case::script(
            script_document,
            ExecutableContent::Script { name: "greet".to_owned() }
        )]
        #[case::http_step(
            http_step,
            ExecutableContent::HttpStep { action: "Acts".to_owned(), kind_id: HTTP_STEP.to_owned() }
        )]
        #[case::disabled_http_step(
            disabled_http_step,
            ExecutableContent::HttpStep { action: "Acts".to_owned(), kind_id: HTTP_STEP.to_owned() }
        )]
        #[case::script_step(
            script_step,
            ExecutableContent::ScriptStep { action: "Acts".to_owned(), kind_id: SCRIPT_STEP.to_owned() }
        )]
        #[case::overlay_source(
            overlay_source,
            ExecutableContent::OverlaySource {
                overlay: "Alert box".to_owned(),
                file: "custom.css".to_owned()
            }
        )]
        fn lists_runnable_content(
            #[case] carry: fn(&mut PackDocuments),
            #[case] expected: ExecutableContent,
        ) {
            let mut documents = no_documents();
            carry(&mut documents);

            assert_eq!(review(blank_manifest(), documents).executable, [expected]);
        }

        #[test]
        fn excludes_contained_and_unknown_steps() {
            let mut documents = no_documents();
            with_steps(
                &mut documents,
                vec![step(PLAIN_STEP, &[]), step(UNKNOWN_KIND, &[])],
            );

            assert_eq!(review(blank_manifest(), documents).executable, []);
        }

        #[test]
        fn lists_only_sensitive_steps_by_label() {
            let mut documents = no_documents();
            with_steps(
                &mut documents,
                vec![
                    step(MODERATION_STEP, &[]),
                    step(WEBHOOK_STEP, &[]),
                    step(UNMARKED_UTIL_STEP, &[]),
                    step(PLAIN_STEP, &[]),
                ],
            );

            assert_eq!(
                review(blank_manifest(), documents).executable,
                [MODERATION_STEP, UNMARKED_UTIL_STEP, WEBHOOK_STEP].map(|kind_id| {
                    ExecutableContent::SensitiveStep {
                        action: "Acts".to_owned(),
                        kind_id: kind_id.to_owned(),
                        label: kind_id.to_owned(),
                    }
                })
            );
        }
    }

    mod review_pack {
        use super::*;

        #[test]
        fn returns_nothing_when_pack_clean() {
            let review = review(blank_manifest(), no_documents());

            assert_eq!((review.warnings, review.executable), (vec![], vec![]));
        }
    }
}
