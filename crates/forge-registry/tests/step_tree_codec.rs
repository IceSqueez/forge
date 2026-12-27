#![expect(clippy::expect_used, reason = "helpers outside #[test] functions")]

use std::path::PathBuf;

use forge_registry::{
    CASE_CHAIN_KEY, ChainEntry, FormField, StepNode, StepReach, SubActionRegistry,
    UndecodableReason, UndecodableStep, decode_chain, decode_step, encode_chain, encode_step_onto,
    nested_chains, rename_step_kinds, rewrite_steps, walk_steps,
};
use forge_types::{SubActionConfig, SubActionStep, Variant};
use rstest::rstest;

use crate::fakes::{FakeRunner, runner, step};

const BRANCH_KIND: &str = "fake.branch";
const RENAMED_BRANCH_KIND: &str = "fake.branch.renamed";
const SWITCH_KIND: &str = "fake.switch";
const OPTIONAL_KIND: &str = "fake.optional";
const THEN_KEY: &str = "then_chain";
const ELSE_KEY: &str = "else_chain";
const CASES_KEY: &str = "cases";
const DEFAULT_KEY: &str = "default_chain";
const OPTIONAL_BODY_KEY: &str = "body";
const OLD_LEAF: &str = "leaf.old";
const NEW_LEAF: &str = "leaf.new";

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/step_tree")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_default()
}

fn s(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn cfg<const N: usize>(fields: [(&str, Variant); N]) -> SubActionConfig {
    fields
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

fn obj<const N: usize>(fields: [(&str, Variant); N]) -> Variant {
    Variant::Object(cfg(fields))
}

fn entry(kind_id: &str, enabled: bool, config: Variant) -> Variant {
    obj([
        ("kind_id", s(kind_id)),
        ("enabled", Variant::Bool(enabled)),
        ("config", config),
    ])
}

fn leaf(kind_id: &str) -> Variant {
    entry(kind_id, true, obj([]))
}

fn top<const N: usize>(
    kind_id: &str,
    enabled: bool,
    fields: [(&str, Variant); N],
) -> SubActionStep {
    step(kind_id, cfg(fields), enabled)
}

fn registry() -> SubActionRegistry {
    let sub_chain = |key| FormField::SubChain { key, label: key };
    let mut registry = SubActionRegistry::new();
    for nesting in [
        FakeRunner {
            fields: vec![sub_chain(THEN_KEY), sub_chain(ELSE_KEY)],
            ..runner(BRANCH_KIND)
        },
        FakeRunner {
            fields: vec![sub_chain(THEN_KEY)],
            ..runner(RENAMED_BRANCH_KIND)
        },
        FakeRunner {
            fields: vec![
                FormField::CaseList {
                    key: CASES_KEY,
                    label: CASES_KEY,
                },
                sub_chain(DEFAULT_KEY),
            ],
            ..runner(SWITCH_KIND)
        },
        FakeRunner {
            fields: vec![FormField::Optional {
                key: "use_body",
                label: "use_body",
                inner: Box::new(sub_chain(OPTIONAL_BODY_KEY)),
            }],
            ..runner(OPTIONAL_KIND)
        },
    ] {
        registry
            .register(Box::new(nesting))
            .expect("each nesting fake registers under its own id");
    }
    registry
}

fn visited(steps: &[SubActionStep], reach: StepReach) -> Vec<String> {
    let mut order = Vec::new();
    walk_steps(steps, &registry(), reach, &mut |node| {
        order.push(match node {
            StepNode::Step(step) => step.kind_id.clone(),
            StepNode::Undecodable(undecodable) => format!("#{}", undecodable.position),
        });
    });
    order
}

fn rename(kind_id: &mut String, _: &mut SubActionConfig) -> bool {
    let renamed = match kind_id.as_str() {
        BRANCH_KIND => RENAMED_BRANCH_KIND,
        OLD_LEAF => NEW_LEAF,
        _ => return false,
    };
    *kind_id = renamed.to_owned();
    true
}

fn walk_fixture() -> Vec<SubActionStep> {
    let switch = entry(
        SWITCH_KIND,
        true,
        obj([
            (
                CASES_KEY,
                Variant::Array(vec![
                    s("not a case"),
                    obj([(CASE_CHAIN_KEY, Variant::Array(vec![leaf("case.0")]))]),
                    obj([(CASE_CHAIN_KEY, Variant::Array(vec![leaf("case.1")]))]),
                ]),
            ),
            (DEFAULT_KEY, Variant::Array(vec![leaf("default")])),
        ]),
    );
    let disabled_branch = entry(
        BRANCH_KIND,
        false,
        obj([(
            THEN_KEY,
            Variant::Array(vec![leaf("under.disabled"), s("garbage under disabled")]),
        )]),
    );
    vec![
        top(
            BRANCH_KIND,
            true,
            [
                (
                    THEN_KEY,
                    Variant::Array(vec![leaf("then.0"), s("garbage"), switch, disabled_branch]),
                ),
                (ELSE_KEY, Variant::Array(vec![leaf("else.0")])),
            ],
        ),
        top(
            OPTIONAL_KIND,
            false,
            [(OPTIONAL_BODY_KEY, Variant::Array(vec![leaf("optional.0")]))],
        ),
        top("last", true, []),
    ]
}

fn current_of(id: &str) -> Option<String> {
    (id == OLD_LEAF).then(|| NEW_LEAF.to_owned())
}

fn kind() -> (&'static str, Variant) {
    ("kind_id", s(OLD_LEAF))
}

fn undecodable_entry(kind_id: &str) -> Variant {
    obj([
        ("enabled", s("yes")),
        ("kind_id", s(kind_id)),
        ("x_extra", Variant::Int(1)),
    ])
}

fn deep_cases(kind_id: &str) -> Variant {
    obj([(
        "cases",
        Variant::Array(vec![obj([(
            "chain",
            Variant::Array(vec![leaf(kind_id), undecodable_entry(kind_id)]),
        )])]),
    )])
}

mod decode_step {
    use super::*;

    #[rstest]
    #[case::string(s("not a step"), UndecodableReason::NotAnObject)]
    #[case::array(Variant::Array(vec![]), UndecodableReason::NotAnObject)]
    #[case::int(Variant::Int(7), UndecodableReason::NotAnObject)]
    #[case::empty_object(obj([]), UndecodableReason::MissingKind)]
    #[case::fields_without_kind(
        obj([("config", obj([])), ("enabled", Variant::Bool(true))]),
        UndecodableReason::MissingKind
    )]
    #[case::non_string_kind(
        obj([("kind_id", Variant::Int(7))]),
        UndecodableReason::MalformedField("kind_id")
    )]
    #[case::non_bool_enabled(
        obj([kind(), ("enabled", s("yes"))]),
        UndecodableReason::MalformedField("enabled")
    )]
    #[case::non_bool_continue_on_error(
        obj([kind(), ("continue_on_error", Variant::Int(1))]),
        UndecodableReason::MalformedField("continue_on_error")
    )]
    #[case::non_string_condition(
        obj([kind(), ("condition", Variant::Bool(true))]),
        UndecodableReason::MalformedField("condition")
    )]
    #[case::non_string_label(
        obj([kind(), ("label", Variant::Array(vec![]))]),
        UndecodableReason::MalformedField("label")
    )]
    #[case::string_config(
        obj([kind(), ("config", s("not an object"))]),
        UndecodableReason::MalformedField("config")
    )]
    #[case::array_config(
        obj([kind(), ("config", Variant::Array(vec![]))]),
        UndecodableReason::MalformedField("config")
    )]
    fn rejects_malformed_shape_with_its_reason(
        #[case] raw: Variant,
        #[case] reason: UndecodableReason,
    ) {
        assert_eq!(decode_step(&raw), Err(reason));
    }
}

mod decode_chain {
    use super::*;

    #[test]
    fn keeps_each_undecodable_entry_verbatim_at_its_stored_position() {
        let missing_kind = obj([("config", obj([]))]);
        let chain = Variant::Array(vec![
            leaf(OLD_LEAF),
            s("not a step"),
            leaf(NEW_LEAF),
            missing_kind.clone(),
        ]);

        let decoded = decode_chain(Some(&chain));

        assert_eq!(
            decoded.entries(),
            [
                ChainEntry::Step(top(OLD_LEAF, true, [])),
                ChainEntry::Undecodable(UndecodableStep {
                    position: 1,
                    reason: UndecodableReason::NotAnObject,
                    raw: s("not a step"),
                }),
                ChainEntry::Step(top(NEW_LEAF, true, [])),
                ChainEntry::Undecodable(UndecodableStep {
                    position: 3,
                    reason: UndecodableReason::MissingKind,
                    raw: missing_kind,
                }),
            ]
        );
    }
}

mod encode_chain {
    use super::*;

    #[rstest]
    #[case::nested_chains("nested_chains.json", "nested_chains.resaved.json")]
    #[case::canonical_chains("canonical_chains.json", "canonical_chains.json")]
    #[case::malformed_mixed("malformed_mixed.json", "malformed_mixed.json")]
    fn stored_chains_re_encode_to_golden_bytes(#[case] stored: &str, #[case] golden: &str) {
        let chains: Vec<Variant> =
            serde_json::from_str(&fixture(stored)).expect("the fixture holds variant chains");

        let resaved: Vec<Variant> = chains
            .iter()
            .map(|chain| encode_chain(decode_chain(Some(chain)).entries()))
            .collect();

        assert_eq!(
            format!("{}\n", serde_json::to_string_pretty(&resaved).unwrap()),
            fixture(golden)
        );
    }
}

mod walk_steps {
    use super::*;

    #[test]
    fn visits_parents_before_children_in_field_and_case_order() {
        assert_eq!(
            visited(&walk_fixture(), StepReach::All),
            [
                BRANCH_KIND,
                "then.0",
                "#1",
                SWITCH_KIND,
                "case.0",
                "case.1",
                "default",
                BRANCH_KIND,
                "under.disabled",
                "#1",
                "else.0",
                OPTIONAL_KIND,
                "optional.0",
                "last",
            ]
        );
    }

    #[test]
    fn enabled_reach_skips_each_disabled_step_with_its_whole_subtree() {
        assert_eq!(
            visited(&walk_fixture(), StepReach::Enabled),
            [
                BRANCH_KIND,
                "then.0",
                "#1",
                SWITCH_KIND,
                "case.0",
                "case.1",
                "default",
                "else.0",
                "last",
            ]
        );
    }
}

mod nested_chains {
    use super::*;

    #[test]
    fn reach_chain_behind_optional_field() {
        let step = top(
            OPTIONAL_KIND,
            true,
            [(OPTIONAL_BODY_KEY, Variant::Array(vec![leaf(OLD_LEAF)]))],
        );

        let chains = nested_chains(&step, &registry());

        let kinds: Vec<Vec<&str>> = chains
            .iter()
            .map(|chain| chain.steps().map(|step| step.kind_id.as_str()).collect())
            .collect();
        assert_eq!(kinds, [[OLD_LEAF]]);
    }
}

mod rewrite_steps {
    use super::*;

    fn branch_tree(branch: &str, leaf_kind: &str) -> Vec<SubActionStep> {
        vec![top(
            branch,
            true,
            [(
                THEN_KEY,
                Variant::Array(vec![
                    entry(leaf_kind, false, obj([])),
                    entry(
                        branch,
                        true,
                        obj([(THEN_KEY, Variant::Array(vec![leaf(leaf_kind)]))]),
                    ),
                ]),
            )],
        )]
    }

    #[test]
    fn renames_kinds_at_every_depth_descending_through_new_id() {
        let mut steps = branch_tree(BRANCH_KIND, OLD_LEAF);

        rewrite_steps(&mut steps, &registry(), &mut rename);

        assert_eq!(steps, branch_tree(RENAMED_BRANCH_KIND, NEW_LEAF));
    }

    #[test]
    fn reports_change_when_edit_renames_kind() {
        let mut steps = branch_tree(BRANCH_KIND, OLD_LEAF);

        assert!(rewrite_steps(&mut steps, &registry(), &mut rename));
    }

    #[test]
    fn keeps_bare_entry_bare() {
        let bare = |kind_id: &str| Variant::Array(vec![obj([("kind_id", s(kind_id))])]);
        let mut steps = vec![top(SWITCH_KIND, true, [(DEFAULT_KEY, bare(OLD_LEAF))])];

        rewrite_steps(&mut steps, &registry(), &mut rename);

        assert_eq!(
            steps,
            [top(SWITCH_KIND, true, [(DEFAULT_KEY, bare(NEW_LEAF))])]
        );
    }

    #[test]
    fn leaves_undecodable_entries_untouched() {
        let undecodable = Variant::Array(vec![
            obj([("kind_id", Variant::Int(7))]),
            obj([("enabled", s("yes")), ("kind_id", s(OLD_LEAF))]),
        ]);
        let original = vec![top(SWITCH_KIND, true, [(DEFAULT_KEY, undecodable)])];
        let mut steps = original.clone();

        rewrite_steps(&mut steps, &registry(), &mut rename);

        assert_eq!(steps, original);
    }

    #[test]
    fn edits_only_kind_and_config_of_nested_entry() {
        let stored = |kind_id: &str, config: Variant| {
            obj([
                ("condition", s("%armed%")),
                ("config", config),
                ("continue_on_error", Variant::Bool(true)),
                ("enabled", Variant::Bool(false)),
                ("kind_id", s(kind_id)),
                ("label", s("мітка")),
                ("note", s("unknown key")),
            ])
        };
        let mut steps = vec![top(
            BRANCH_KIND,
            true,
            [(
                ELSE_KEY,
                Variant::Array(vec![stored(OLD_LEAF, obj([("level", s("info"))]))]),
            )],
        )];

        rewrite_steps(&mut steps, &registry(), &mut |kind_id, config| {
            if kind_id != OLD_LEAF {
                return false;
            }
            *kind_id = NEW_LEAF.to_owned();
            config.insert("level".to_owned(), s("warn"));
            true
        });

        assert_eq!(
            steps,
            [top(
                BRANCH_KIND,
                true,
                [(
                    ELSE_KEY,
                    Variant::Array(vec![stored(NEW_LEAF, obj([("level", s("warn"))]))]),
                )],
            )]
        );
    }

    #[test]
    fn reports_no_change_for_noop_edit() {
        let mut steps = walk_fixture();

        assert!(!rewrite_steps(&mut steps, &registry(), &mut |_, _| false));
    }

    #[test]
    fn keeps_tree_for_noop_edit() {
        let original = walk_fixture();
        let mut steps = original.clone();

        rewrite_steps(&mut steps, &registry(), &mut |_, _| false);

        assert_eq!(steps, original);
    }
}

mod encode_step_onto {
    use super::*;

    fn bare() -> Variant {
        obj([("kind_id", s(OLD_LEAF)), ("x_extra", Variant::Int(1))])
    }

    fn annotated() -> Variant {
        obj([
            ("kind_id", s(OLD_LEAF)),
            ("config", obj([])),
            ("enabled", Variant::Bool(true)),
            ("continue_on_error", Variant::Bool(false)),
            ("condition", s("%user% == \"bob\"")),
            ("label", s("greet")),
            ("x_extra", Variant::Int(1)),
        ])
    }

    fn edited(enabled: bool) -> Variant {
        obj([
            ("kind_id", s(OLD_LEAF)),
            ("config", obj([])),
            ("enabled", Variant::Bool(enabled)),
            ("continue_on_error", Variant::Bool(false)),
            ("x_extra", Variant::Int(1)),
        ])
    }

    fn fresh() -> Variant {
        obj([
            ("kind_id", s(OLD_LEAF)),
            ("config", obj([])),
            ("enabled", Variant::Bool(true)),
            ("continue_on_error", Variant::Bool(false)),
        ])
    }

    #[rstest]
    #[case::unchanged_bare_entry_stays_verbatim(true, bare(), bare())]
    #[case::edited_entry_keeps_unknown_keys(false, bare(), edited(false))]
    #[case::annotations_cleared(true, annotated(), edited(true))]
    #[case::stored_value_not_entry_encodes_fresh(true, s("not a step"), fresh())]
    fn writes_step_onto_stored_value(
        #[case] enabled: bool,
        #[case] stored: Variant,
        #[case] expected: Variant,
    ) {
        let edit = step(OLD_LEAF, cfg([]), enabled);

        assert_eq!(encode_step_onto(&edit, &stored), expected);
    }
}

mod rename_step_kinds {
    use super::*;

    #[rstest]
    #[case::top_level_kind(
        (OLD_LEAF, cfg([("message", s("hi"))])),
        (NEW_LEAF, cfg([("message", s("hi"))]))
    )]
    #[case::nested_entries_decodable_or_not(
        (BRANCH_KIND, cfg([(THEN_KEY, deep_cases(OLD_LEAF))])),
        (BRANCH_KIND, cfg([(THEN_KEY, deep_cases(NEW_LEAF))]))
    )]
    fn renames_retired_kind_id_at_every_depth(
        #[case] stored: (&str, SubActionConfig),
        #[case] expected: (&str, SubActionConfig),
    ) {
        let (kind_id, mut config) = stored;
        let mut kind_id = kind_id.to_owned();

        let changed = rename_step_kinds(&mut kind_id, &mut config, &current_of);

        assert_eq!(
            (changed, kind_id.as_str(), config),
            (true, expected.0, expected.1)
        );
    }

    #[rstest]
    #[case::config_text_naming_retired_id(cfg([("message", s(OLD_LEAF))]))]
    #[case::non_string_kind_id(cfg([(
        THEN_KEY,
        Variant::Array(vec![obj([("kind_id", Variant::Int(7))])]),
    )]))]
    #[case::no_retired_id_anywhere(cfg([(THEN_KEY, Variant::Array(vec![leaf(NEW_LEAF)]))]))]
    fn leaves_step_without_retired_kind_id_unchanged(#[case] config: SubActionConfig) {
        let original = config.clone();
        let mut config = config;
        let mut kind_id = BRANCH_KIND.to_owned();

        let changed = rename_step_kinds(&mut kind_id, &mut config, &current_of);

        assert_eq!(
            (changed, kind_id.as_str(), config),
            (false, BRANCH_KIND, original)
        );
    }
}
