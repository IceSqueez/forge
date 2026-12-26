use forge_registry::SubActionRegistry;
use forge_types::SubActionStep;

pub(super) fn sends_order_sensitive_overlay(
    steps: &[SubActionStep],
    registry: &SubActionRegistry,
    order_sensitive: &dyn Fn(&str) -> bool,
) -> bool {
    forge_overlay_delivery::overlay_send_targets(steps, registry)
        .iter()
        .filter_map(forge_overlay_delivery::OverlaySendTarget::overlay)
        .any(order_sensitive)
}

#[cfg(test)]
mod tests {
    use forge_registry::{
        FormField, RegistryError, RunContext, StepCatalogEntry, SubActionCategory, SubActionRunner,
    };
    use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant};

    use super::*;

    const BRANCH_KIND: &str = "test.branch";
    const THEN_CHAIN_KEY: &str = "then";
    const ORDERED: &str = "chat-wall";
    const UNORDERED: &str = "alert-box";

    struct Branch;

    impl StepCatalogEntry for Branch {
        fn category(&self) -> SubActionCategory {
            SubActionCategory::Logic
        }
        fn label(&self) -> &str {
            BRANCH_KIND
        }
        fn summary(&self) -> &str {
            BRANCH_KIND
        }
        fn search_text(&self) -> &str {
            BRANCH_KIND
        }
        fn icon_name(&self) -> &str {
            "bolt"
        }
    }

    #[async_trait::async_trait]
    impl SubActionRunner for Branch {
        fn id(&self) -> &str {
            BRANCH_KIND
        }

        fn default_config(&self) -> SubActionConfig {
            SubActionConfig::new()
        }

        fn config_fields(&self) -> Vec<FormField> {
            vec![FormField::SubChain {
                key: THEN_CHAIN_KEY,
                label: THEN_CHAIN_KEY,
            }]
        }

        fn validate_config(&self, _: &SubActionConfig) -> Result<(), RegistryError> {
            Ok(())
        }

        async fn execute(
            &self,
            _: &SubActionConfig,
            _: &RunContext<'_>,
        ) -> (SubActionTelemetry, Option<ArgStack>) {
            unreachable!("the overlay analysis never runs a step")
        }
    }

    fn registry() -> SubActionRegistry {
        let mut reg = SubActionRegistry::new();
        reg.register(Box::new(Branch))
            .expect("the branching stub registers");
        reg
    }

    fn step(kind_id: &str, config: SubActionConfig, enabled: bool) -> SubActionStep {
        SubActionStep {
            kind_id: kind_id.to_owned(),
            config,
            enabled,
            continue_on_error: false,
            condition: None,
            label: None,
        }
    }

    fn send(identity: &str) -> SubActionStep {
        step(
            forge_overlay::OVERLAY_SEND_KIND_ID,
            SubActionConfig::from([(
                forge_overlay::OVERLAY_TARGET_KEY.to_owned(),
                Variant::String(identity.to_owned()),
            )]),
            true,
        )
    }

    fn branch(body: Vec<SubActionStep>) -> SubActionStep {
        step(
            BRANCH_KIND,
            SubActionConfig::from([(
                THEN_CHAIN_KEY.to_owned(),
                Variant::Array(body.iter().map(forge_registry::encode_step).collect()),
            )]),
            true,
        )
    }

    #[test]
    fn only_a_resolved_order_sensitive_target_raises_the_warning() {
        for (steps, expected, label) in [
            (
                vec![send(ORDERED)],
                true,
                "a step sending to an overlay whose delivery order matters",
            ),
            (
                vec![send(UNORDERED)],
                false,
                "a step sending to an overlay whose delivery order does not matter",
            ),
            (
                vec![branch(vec![send(ORDERED)])],
                true,
                "an ordered overlay inside a branch this screen encoded itself",
            ),
            (
                vec![send("%overlay_target%")],
                false,
                "an overlay named by a variable no stored identity matches",
            ),
        ] {
            assert_eq!(
                sends_order_sensitive_overlay(&steps, &registry(), &|id| id == ORDERED),
                expected,
                "{label}"
            );
        }
    }
}
