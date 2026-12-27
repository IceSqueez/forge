use super::*;
use crate::actions_screen::sub_action_modal::SubFormTarget;
use forge_registry::{ScopeLevel, ScopedVariable, variables_in_scope};

impl ActionEditor {
    pub(super) fn step_scope(&self, target: SubFormTarget) -> Vec<ScopedVariable> {
        let Some(detail) = &self.detail else {
            return Vec::new();
        };
        scope_at(
            detail,
            &self.nav_path,
            target,
            &self.deps.sub_action_registry,
            &self.deps.trigger_registry,
        )
    }
}

fn scope_at(
    detail: &ActionDetail,
    nav_path: &[nav::NavFrame],
    target: SubFormTarget,
    sub_registry: &SubActionRegistry,
    trigger_registry: &TriggerRegistry,
) -> Vec<ScopedVariable> {
    let root = &detail.action.sub_actions;
    let items: Vec<Vec<nav::ChainItem>> = (0..=nav_path.len())
        .map(|depth| nav::resolve_chain(root, &nav_path[..depth]))
        .collect();
    let edited = match target {
        SubFormTarget::Edit(index) => index,
        SubFormTarget::Add => items.last().map_or(0, Vec::len),
    };
    let chains: Vec<Vec<SubActionStep>> =
        items.iter().map(|chain| nav::chain_steps(chain)).collect();
    let levels: Vec<ScopeLevel<'_>> = items
        .iter()
        .zip(&chains)
        .enumerate()
        .map(|(depth, (raw, chain))| ScopeLevel {
            chain,
            step_index: nav::steps_before(
                raw,
                nav_path.get(depth).map_or(edited, |frame| frame.step_index),
            ),
        })
        .collect();
    variables_in_scope(
        &detail.action,
        &levels,
        &detail.trigger_instances,
        sub_registry,
        trigger_registry,
    )
}

#[cfg(test)]
mod tests {
    use forge_registry::{CASE_CHAIN_KEY, FormField, ProducedVariable, SubActionIo};
    use forge_types::{SubActionConfig, Variant, VariantKind};
    use rstest::rstest;

    use super::*;
    use crate::test_support::{StubStep, action_running};

    const TEXT: &str = "test.text";
    const BRANCH: &str = "test.branch";
    const SWITCH: &str = "test.switch";
    const INTO_KEY: &str = "into_var";
    const THEN_KEY: &str = "then";
    const CASES_KEY: &str = "cases";

    fn sub_registry() -> SubActionRegistry {
        let mut reg = SubActionRegistry::new();
        for fake in [
            StubStep::declaring(TEXT, Vec::new()).producing(SubActionIo {
                produces: vec![ProducedVariable {
                    output_name_key: INTO_KEY.to_owned(),
                    kind: Some(VariantKind::String),
                    label: "Output".to_owned(),
                }],
                ..SubActionIo::default()
            }),
            StubStep::declaring(
                BRANCH,
                vec![FormField::SubChain {
                    key: THEN_KEY,
                    label: THEN_KEY,
                }],
            ),
            StubStep::declaring(
                SWITCH,
                vec![FormField::CaseList {
                    key: CASES_KEY,
                    label: CASES_KEY,
                }],
            ),
        ] {
            reg.register(Box::new(fake)).unwrap();
        }
        reg
    }

    fn text(into: &str) -> SubActionStep {
        SubActionStep {
            config: SubActionConfig::from([(
                INTO_KEY.to_owned(),
                Variant::String(into.to_owned()),
            )]),
            ..crate::test_support::toggled_step(TEXT, true)
        }
    }

    fn holding(kind_id: &str, key: &str, value: Variant) -> SubActionStep {
        SubActionStep {
            config: SubActionConfig::from([(key.to_owned(), value)]),
            ..crate::test_support::toggled_step(kind_id, true)
        }
    }

    fn case(body: &[SubActionStep]) -> Variant {
        Variant::Object(SubActionConfig::from([
            ("match".to_owned(), Variant::String("x".to_owned())),
            (
                CASE_CHAIN_KEY.to_owned(),
                Variant::Array(body.iter().map(forge_registry::encode_step).collect()),
            ),
        ]))
    }

    fn frame(step_index: usize, chain_key: &str, case_index: Option<usize>) -> nav::NavFrame {
        nav::NavFrame {
            step_index,
            chain_key: chain_key.to_owned(),
            case_index,
        }
    }

    fn detail(steps: Vec<SubActionStep>) -> ActionDetail {
        ActionDetail {
            action: action_running("scope", steps),
            trigger_instances: Vec::new(),
            sub_action_avg_ms: Vec::new(),
            last_step_outcomes: Vec::new(),
        }
    }

    fn names_at(
        steps: Vec<SubActionStep>,
        nav_path: &[nav::NavFrame],
        target: SubFormTarget,
    ) -> Vec<String> {
        scope_at(
            &detail(steps),
            nav_path,
            target,
            &sub_registry(),
            &TriggerRegistry::new(),
        )
        .into_iter()
        .map(|variable| variable.name)
        .collect()
    }

    fn branch_root() -> Vec<SubActionStep> {
        vec![
            text("before"),
            holding(
                BRANCH,
                THEN_KEY,
                Variant::Array(
                    [text("inner_a"), text("inner_b"), text("inner_c")]
                        .iter()
                        .map(forge_registry::encode_step)
                        .collect(),
                ),
            ),
        ]
    }

    fn inside_branch() -> Vec<nav::NavFrame> {
        vec![frame(1, THEN_KEY, None)]
    }

    #[rstest]
    #[case::root_edit(Vec::new(), SubFormTarget::Edit(1), vec!["before"])]
    #[case::root_add(
        Vec::new(),
        SubFormTarget::Add,
        vec!["before", "inner_a", "inner_b", "inner_c"]
    )]
    #[case::first_step_in_branch(inside_branch(), SubFormTarget::Edit(0), vec!["before"])]
    #[case::later_step_in_branch(
        inside_branch(),
        SubFormTarget::Edit(1),
        vec!["before", "inner_a"]
    )]
    #[case::add_in_branch(
        inside_branch(),
        SubFormTarget::Add,
        vec!["before", "inner_a", "inner_b", "inner_c"]
    )]
    fn scope_reads_edited_index_in_innermost_chain(
        #[case] nav_path: Vec<nav::NavFrame>,
        #[case] target: SubFormTarget,
        #[case] expected: Vec<&str>,
    ) {
        assert_eq!(names_at(branch_root(), &nav_path, target), expected);
    }

    #[test]
    fn scope_in_case_holds_only_own_case_earlier_steps() {
        let root = vec![
            text("before"),
            holding(
                SWITCH,
                CASES_KEY,
                Variant::Array(vec![
                    case(&[text("other_case")]),
                    case(&[text("this_a"), text("this_b")]),
                ]),
            ),
        ];

        let names = names_at(root, &[frame(1, CASES_KEY, Some(1))], SubFormTarget::Add);

        assert_eq!(names, vec!["before", "this_a", "this_b"]);
    }

    fn unreadable() -> Variant {
        Variant::String("not a step".to_owned())
    }

    fn root_with_unreadable_entries() -> Vec<SubActionStep> {
        let nested = holding(
            BRANCH,
            THEN_KEY,
            Variant::Array(vec![forge_registry::encode_step(&text("deepest"))]),
        );
        vec![
            text("before"),
            holding(
                BRANCH,
                THEN_KEY,
                Variant::Array(vec![
                    forge_registry::encode_step(&text("inner_a")),
                    unreadable(),
                    unreadable(),
                    forge_registry::encode_step(&nested),
                    forge_registry::encode_step(&text("inner_after")),
                ]),
            ),
        ]
    }

    #[rstest]
    #[case::edit_after_unreadable_entries(
        inside_branch(),
        SubFormTarget::Edit(4),
        vec!["before", "inner_a", "deepest"]
    )]
    #[case::enclosing_step_after_unreadable_entries(
        vec![frame(1, THEN_KEY, None), frame(3, THEN_KEY, None)],
        SubFormTarget::Edit(0),
        vec!["before", "inner_a"]
    )]
    #[case::add_at_end(
        inside_branch(),
        SubFormTarget::Add,
        vec!["before", "inner_a", "deepest", "inner_after"]
    )]
    fn scope_skips_unreadable_entries_at_stored_positions(
        #[case] nav_path: Vec<nav::NavFrame>,
        #[case] target: SubFormTarget,
        #[case] expected: Vec<&str>,
    ) {
        assert_eq!(
            names_at(root_with_unreadable_entries(), &nav_path, target),
            expected
        );
    }
}
