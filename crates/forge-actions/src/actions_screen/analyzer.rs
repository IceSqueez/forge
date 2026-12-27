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
    use forge_registry::FormField;
    use forge_types::{SubActionConfig, Variant};
    use rstest::rstest;

    use super::*;
    use crate::test_support::StubStep;

    const BRANCH_KIND: &str = "test.branch";
    const THEN_CHAIN_KEY: &str = "then";
    const ORDERED: &str = "chat-wall";
    const UNORDERED: &str = "alert-box";

    fn registry() -> SubActionRegistry {
        let mut reg = SubActionRegistry::new();
        reg.register(Box::new(StubStep::declaring(
            BRANCH_KIND,
            vec![FormField::SubChain {
                key: THEN_CHAIN_KEY,
                label: THEN_CHAIN_KEY,
            }],
        )))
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

    #[rstest]
    #[case::ordered_target(vec![send(ORDERED)], true)]
    #[case::unordered_target(vec![send(UNORDERED)], false)]
    #[case::ordered_target_in_branch(vec![branch(vec![send(ORDERED)])], true)]
    #[case::unmatched_variable_target(vec![send("%overlay_target%")], false)]
    fn warns_only_for_resolved_order_sensitive_target(
        #[case] steps: Vec<SubActionStep>,
        #[case] expected: bool,
    ) {
        assert_eq!(
            sends_order_sensitive_overlay(&steps, &registry(), &|id| id == ORDERED),
            expected
        );
    }
}
