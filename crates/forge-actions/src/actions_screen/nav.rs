use forge_registry::{
    CASE_CHAIN_KEY, CASE_MATCH_KEY, ChainEntry, FormField, SubActionRegistry, UndecodableStep,
    decode_chain, decode_step, encode_step, encode_step_onto,
};
use forge_types::{SubActionConfig, SubActionStep, Variant};

pub(super) const UI_MAX_NESTING_DEPTH: usize = 8;

#[derive(Clone, PartialEq)]
pub(super) struct NavFrame {
    pub(crate) step_index: usize,
    pub(crate) chain_key: String,
    pub(crate) case_index: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ChainItem {
    Step {
        step: SubActionStep,
        stored: Option<Variant>,
    },
    Unreadable(UndecodableStep),
}

impl ChainItem {
    pub(super) fn fresh(step: SubActionStep) -> Self {
        Self::Step { step, stored: None }
    }

    pub(super) fn step(&self) -> Option<&SubActionStep> {
        match self {
            Self::Step { step, .. } => Some(step),
            Self::Unreadable(_) => None,
        }
    }

    pub(super) fn step_mut(&mut self) -> Option<&mut SubActionStep> {
        match self {
            Self::Step { step, .. } => Some(step),
            Self::Unreadable(_) => None,
        }
    }

    fn encode(&self) -> Variant {
        match self {
            Self::Step {
                step,
                stored: Some(stored),
            } => encode_step_onto(step, stored),
            Self::Step { step, stored: None } => encode_step(step),
            Self::Unreadable(unreadable) => unreadable.raw.clone(),
        }
    }
}

pub(super) fn chain_steps(items: &[ChainItem]) -> Vec<SubActionStep> {
    items.iter().filter_map(ChainItem::step).cloned().collect()
}

pub(super) fn steps_before(items: &[ChainItem], index: usize) -> usize {
    items
        .iter()
        .take(index)
        .filter(|item| item.step().is_some())
        .count()
}

fn decode_items(value: Option<&Variant>) -> Vec<ChainItem> {
    let stored = value.and_then(Variant::as_array).unwrap_or_default();
    decode_chain(value)
        .into_entries()
        .into_iter()
        .zip(stored)
        .map(|(entry, raw)| match entry {
            ChainEntry::Step(step) => ChainItem::Step {
                step,
                stored: Some(raw.clone()),
            },
            ChainEntry::Undecodable(unreadable) => ChainItem::Unreadable(unreadable),
        })
        .collect()
}

fn encode_items(items: &[ChainItem]) -> Variant {
    Variant::Array(items.iter().map(ChainItem::encode).collect())
}

fn chain_value_at<'a>(
    config: &'a SubActionConfig,
    chain_key: &str,
    case_index: Option<usize>,
) -> Option<&'a Variant> {
    match case_index {
        None => config.get(chain_key),
        Some(ci) => config
            .get(chain_key)
            .and_then(Variant::as_array)
            .and_then(|cases| cases.get(ci))
            .and_then(Variant::as_object)
            .and_then(|case| case.get(CASE_CHAIN_KEY)),
    }
}

fn chain_slot_mut<'a>(
    config: &'a mut SubActionConfig,
    chain_key: &str,
    case_index: Option<usize>,
) -> Option<&'a mut Variant> {
    let empty = || Variant::Array(Vec::new());
    match case_index {
        None => Some(config.entry(chain_key.to_owned()).or_insert_with(empty)),
        Some(ci) => match config.get_mut(chain_key)? {
            Variant::Array(cases) => match cases.get_mut(ci)? {
                Variant::Object(case) => {
                    Some(case.entry(CASE_CHAIN_KEY.to_owned()).or_insert_with(empty))
                }
                _ => None,
            },
            _ => None,
        },
    }
}

pub(super) fn resolve_chain(root: &[SubActionStep], path: &[NavFrame]) -> Vec<ChainItem> {
    let Some((first, rest)) = path.split_first() else {
        return root.iter().cloned().map(ChainItem::fresh).collect();
    };
    let Some(step) = root.get(first.step_index) else {
        return Vec::new();
    };
    let mut value = chain_value_at(&step.config, &first.chain_key, first.case_index).cloned();
    for frame in rest {
        value = value
            .as_ref()
            .and_then(Variant::as_array)
            .and_then(|entries| entries.get(frame.step_index))
            .and_then(|raw| decode_step(raw).ok())
            .and_then(|step| {
                chain_value_at(&step.config, &frame.chain_key, frame.case_index).cloned()
            });
    }
    decode_items(value.as_ref())
}

pub(super) fn set_chain(
    root: &mut Vec<SubActionStep>,
    path: &[NavFrame],
    new_chain: &[ChainItem],
) -> bool {
    let Some((first, rest)) = path.split_first() else {
        if new_chain.iter().any(|item| item.step().is_none()) {
            return false;
        }
        *root = chain_steps(new_chain);
        return true;
    };
    let Some(step) = root.get_mut(first.step_index) else {
        return false;
    };
    let Some(slot) = chain_slot_mut(&mut step.config, &first.chain_key, first.case_index) else {
        return false;
    };
    write_nested(slot, rest, new_chain)
}

pub(super) fn owner_kinds(root: &[SubActionStep], path: &[NavFrame]) -> Option<Vec<String>> {
    let Some((first, rest)) = path.split_first() else {
        return Some(Vec::new());
    };
    let step = root.get(first.step_index)?;
    let mut kinds = vec![step.kind_id.clone()];
    let mut value = chain_value_at(&step.config, &first.chain_key, first.case_index).cloned();
    for frame in rest {
        let raw = value.as_ref()?.as_array()?.get(frame.step_index)?;
        let owner = decode_step(raw).ok()?;
        kinds.push(owner.kind_id.clone());
        value = chain_value_at(&owner.config, &frame.chain_key, frame.case_index).cloned();
    }
    Some(kinds)
}

pub(super) fn insert_item(
    root: &mut Vec<SubActionStep>,
    path: &[NavFrame],
    owners: &[String],
    index: usize,
    item: &ChainItem,
) -> bool {
    if owner_kinds(root, path).as_deref() != Some(owners) {
        return false;
    }
    let mut chain = resolve_chain(root, path);
    chain.insert(index.min(chain.len()), item.clone());
    set_chain(root, path, &chain)
}

fn write_nested(slot: &mut Variant, path: &[NavFrame], new_chain: &[ChainItem]) -> bool {
    let Some((frame, rest)) = path.split_first() else {
        *slot = encode_items(new_chain);
        return true;
    };
    let Variant::Array(entries) = slot else {
        return false;
    };
    let Some(raw) = entries.get_mut(frame.step_index) else {
        return false;
    };
    let Ok(mut step) = decode_step(raw) else {
        return false;
    };
    let Some(child) = chain_slot_mut(&mut step.config, &frame.chain_key, frame.case_index) else {
        return false;
    };
    if !write_nested(child, rest, new_chain) {
        return false;
    }
    *raw = encode_step_onto(&step, raw);
    true
}

pub(super) fn branch_step_count(
    step: &SubActionStep,
    chain_key: &str,
    case_index: Option<usize>,
) -> usize {
    decode_chain(chain_value_at(&step.config, chain_key, case_index))
        .entries()
        .len()
}

pub(super) fn case_list_keys(
    step: &SubActionStep,
    registry: &SubActionRegistry,
) -> Vec<&'static str> {
    fn push_case_list(field: &FormField, keys: &mut Vec<&'static str>) {
        match field {
            FormField::CaseList { key, .. } => keys.push(key),
            FormField::Optional { inner, .. } => push_case_list(inner, keys),
            _ => {}
        }
    }
    let mut keys = Vec::new();
    if let Some(runner) = registry.get(&step.kind_id) {
        for field in runner.config_fields() {
            push_case_list(&field, &mut keys);
        }
    }
    keys
}

fn case_at<'a>(
    step: &'a SubActionStep,
    cases_key: &str,
    case_index: usize,
) -> Option<&'a SubActionConfig> {
    step.config
        .get(cases_key)
        .and_then(Variant::as_array)
        .and_then(|cases| cases.get(case_index))
        .and_then(Variant::as_object)
}

pub(super) fn case_match_display(
    step: &SubActionStep,
    cases_key: &str,
    case_index: usize,
) -> Option<String> {
    match case_at(step, cases_key, case_index)?.get(CASE_MATCH_KEY) {
        Some(Variant::Array(_)) => None,
        Some(other) => Some(forge_form_kit::editable_line(other)),
        None => Some(String::new()),
    }
}

pub(super) fn case_match_is_multi(
    step: &SubActionStep,
    cases_key: &str,
    case_index: usize,
) -> bool {
    case_at(step, cases_key, case_index)
        .and_then(|case| case.get(CASE_MATCH_KEY))
        .is_some_and(|m| matches!(m, Variant::Array(_)))
}

pub(super) fn case_count(step: &SubActionStep, cases_key: &str) -> usize {
    step.config
        .get(cases_key)
        .and_then(Variant::as_array)
        .map(<[Variant]>::len)
        .unwrap_or(0)
}

pub(super) fn append_empty_case(config: &mut SubActionConfig, cases_key: &str) {
    let mut cases = match config.get(cases_key) {
        Some(Variant::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let mut case = SubActionConfig::new();
    case.insert(CASE_MATCH_KEY.to_owned(), Variant::String(String::new()));
    case.insert(CASE_CHAIN_KEY.to_owned(), Variant::Array(Vec::new()));
    cases.push(Variant::Object(case));
    config.insert(cases_key.to_owned(), Variant::Array(cases));
}

pub(super) fn remove_case(config: &mut SubActionConfig, cases_key: &str, case_index: usize) {
    if let Some(Variant::Array(items)) = config.get(cases_key) {
        let mut cases = items.clone();
        if case_index < cases.len() {
            cases.remove(case_index);
            config.insert(cases_key.to_owned(), Variant::Array(cases));
        }
    }
}

pub(super) fn move_case(
    config: &mut SubActionConfig,
    cases_key: &str,
    case_index: usize,
    up: bool,
) {
    if let Some(Variant::Array(items)) = config.get(cases_key) {
        let mut cases = items.clone();
        let target = if up {
            case_index.checked_sub(1)
        } else {
            case_index.checked_add(1).filter(|&t| t < cases.len())
        };
        if let Some(t) = target
            && case_index < cases.len()
        {
            cases.swap(case_index, t);
            config.insert(cases_key.to_owned(), Variant::Array(cases));
        }
    }
}

pub(super) fn set_case_match(
    config: &mut SubActionConfig,
    cases_key: &str,
    case_index: usize,
    value: &str,
) {
    if let Some(Variant::Array(items)) = config.get(cases_key) {
        let mut cases = items.clone();
        if let Some(Variant::Object(case)) = cases.get_mut(case_index) {
            case.insert(CASE_MATCH_KEY.to_owned(), Variant::String(value.to_owned()));
            config.insert(cases_key.to_owned(), Variant::Array(cases));
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{SubActionConfig, SubActionStep, Variant};

    use forge_registry::{FormField, SubActionRegistry, UndecodableReason, UndecodableStep};

    use crate::test_support::StubStep;

    use super::{
        ChainItem, NavFrame, append_empty_case, branch_step_count, case_count, case_list_keys,
        case_match_display, case_match_is_multi, chain_steps, move_case, remove_case,
        resolve_chain, set_case_match, set_chain,
    };

    const LOG: &str = "core.log";
    const BRANCH: &str = "core.if";
    const THEN: &str = "then";
    const SWITCH: &str = "fake.switch";
    const OPTIONAL_CASES_KEY: &str = "branches";

    fn step(kind_id: &str) -> SubActionStep {
        SubActionStep {
            kind_id: kind_id.to_owned(),
            config: SubActionConfig::new(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }
    }

    fn switch_with_two_cases() -> SubActionStep {
        let mut switch = step("core.switch");
        append_empty_case(&mut switch.config, "cases");
        append_empty_case(&mut switch.config, "cases");
        switch
    }

    fn frame(step_index: usize, chain_key: &str, case_index: Option<usize>) -> NavFrame {
        NavFrame {
            step_index,
            chain_key: chain_key.to_owned(),
            case_index,
        }
    }

    fn edited_items() -> Vec<ChainItem> {
        edited_chain().into_iter().map(ChainItem::fresh).collect()
    }

    fn edited_chain() -> Vec<SubActionStep> {
        vec![
            SubActionStep {
                config: SubActionConfig::from([(
                    "text".to_owned(),
                    Variant::String("hi".to_owned()),
                )]),
                enabled: false,
                continue_on_error: true,
                condition: Some("%user% == \"bob\"".to_owned()),
                label: Some("greet".to_owned()),
                ..step("core.chat_send")
            },
            step("core.delay"),
        ]
    }

    fn s(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn obj<const N: usize>(fields: [(&str, Variant); N]) -> Variant {
        Variant::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    }

    fn with(entry: Variant, key: &str, value: Variant) -> Variant {
        match entry {
            Variant::Object(mut fields) => {
                fields.insert(key.to_owned(), value);
                Variant::Object(fields)
            }
            other => other,
        }
    }

    fn readable(text: &str) -> Variant {
        obj([
            ("kind_id", s(LOG)),
            ("config", obj([("text", s(text))])),
            ("enabled", Variant::Bool(true)),
            ("continue_on_error", Variant::Bool(false)),
            ("x_extra", s("kept")),
        ])
    }

    fn not_an_object() -> Variant {
        s("not a step")
    }

    fn kindless() -> Variant {
        obj([("config", obj([])), ("x_extra", s("kept"))])
    }

    fn stored_branch(body: Vec<Variant>) -> Variant {
        obj([
            ("kind_id", s(BRANCH)),
            ("config", obj([(THEN, Variant::Array(body))])),
            ("enabled", Variant::Bool(true)),
            ("continue_on_error", Variant::Bool(false)),
            ("x_extra", s("kept")),
        ])
    }

    fn branch_holding(body: Vec<Variant>) -> SubActionStep {
        SubActionStep {
            config: SubActionConfig::from([(THEN.to_owned(), Variant::Array(body))]),
            ..step(BRANCH)
        }
    }

    fn mixed_chain() -> Vec<Variant> {
        vec![not_an_object(), readable("a"), kindless(), readable("b")]
    }

    type Edit = fn(&mut Vec<ChainItem>);

    fn toggle_second() -> Edit {
        |items| {
            if let Some(step) = items[1].step_mut() {
                step.enabled = false;
            }
        }
    }

    fn edit_last() -> Edit {
        |items| {
            if let Some(step) = items[3].step_mut() {
                step.config.insert("text".to_owned(), s("edited"));
                step.label = Some("renamed".to_owned());
            }
        }
    }

    fn move_last_up(items: &mut Vec<ChainItem>) {
        let moved = items.remove(3);
        items.insert(2, moved);
    }

    fn remove_second(items: &mut Vec<ChainItem>) {
        items.remove(1);
    }

    fn toggled_mixed_chain() -> Vec<Variant> {
        vec![
            not_an_object(),
            with(readable("a"), "enabled", Variant::Bool(false)),
            kindless(),
            readable("b"),
        ]
    }

    fn edited_mixed_chain() -> Vec<Variant> {
        vec![
            not_an_object(),
            readable("a"),
            kindless(),
            with(readable("edited"), "label", s("renamed")),
        ]
    }

    fn moved_mixed_chain() -> Vec<Variant> {
        vec![not_an_object(), readable("a"), readable("b"), kindless()]
    }

    fn removed_mixed_chain() -> Vec<Variant> {
        vec![not_an_object(), kindless(), readable("b")]
    }

    fn apply(root: &mut Vec<SubActionStep>, path: &[NavFrame], edit: Edit) -> bool {
        let mut items = resolve_chain(root, path);
        edit(&mut items);
        set_chain(root, path, &items)
    }

    mod set_chain {
        use rstest::rstest;

        use super::*;

        #[test]
        fn nested_path_round_trips_every_step_field() {
            let mut nested_if = step("core.if");
            nested_if
                .config
                .insert("then".to_owned(), Variant::Array(Vec::new()));
            let mut root = vec![step("core.log"), switch_with_two_cases()];
            assert!(set_chain(
                &mut root,
                &[frame(1, "cases", Some(1))],
                &[ChainItem::fresh(nested_if)]
            ));
            let path = [frame(1, "cases", Some(1)), frame(0, "then", None)];

            assert!(set_chain(&mut root, &path, &edited_items()));

            assert_eq!(chain_steps(&resolve_chain(&root, &path)), edited_chain());
        }

        #[test]
        fn leaves_sibling_case_empty() {
            let mut root = vec![switch_with_two_cases()];

            assert!(set_chain(
                &mut root,
                &[frame(0, "cases", Some(1))],
                &edited_items()
            ));

            assert_eq!(
                chain_steps(&resolve_chain(&root, &[frame(0, "cases", Some(0))])),
                Vec::new()
            );
        }

        #[test]
        fn refuses_path_through_missing_step() {
            let mut root = vec![step("core.log")];

            let written = set_chain(&mut root, &[frame(3, "then", None)], &edited_items());

            assert_eq!((written, root), (false, vec![step("core.log")]));
        }

        #[rstest]
        #[case::toggle(toggle_second(), toggled_mixed_chain())]
        #[case::edit(edit_last(), edited_mixed_chain())]
        #[case::move_up_past_unreadable(move_last_up as Edit, moved_mixed_chain())]
        #[case::remove(remove_second as Edit, removed_mixed_chain())]
        fn keeps_unreadable_entries_one_level_deep(
            #[case] edit: Edit,
            #[case] expected: Vec<Variant>,
        ) {
            let mut root = vec![branch_holding(mixed_chain())];

            let written = apply(&mut root, &[frame(0, THEN, None)], edit);

            assert_eq!(
                (written, root[0].config.get(THEN)),
                (true, Some(&Variant::Array(expected)))
            );
        }

        #[rstest]
        #[case::toggle(toggle_second(), toggled_mixed_chain())]
        #[case::edit(edit_last(), edited_mixed_chain())]
        #[case::move_up_past_unreadable(move_last_up as Edit, moved_mixed_chain())]
        #[case::remove(remove_second as Edit, removed_mixed_chain())]
        fn keeps_unreadable_entries_two_levels_deep(
            #[case] edit: Edit,
            #[case] expected: Vec<Variant>,
        ) {
            let outer =
                |inner: Vec<Variant>| vec![not_an_object(), stored_branch(inner), kindless()];
            let mut root = vec![branch_holding(outer(mixed_chain()))];
            let path = [frame(0, THEN, None), frame(1, THEN, None)];

            let written = apply(&mut root, &path, edit);

            assert_eq!(
                (written, root[0].config.get(THEN)),
                (true, Some(&Variant::Array(outer(expected))))
            );
        }

        #[test]
        fn unedited_save_keeps_stored_entries_verbatim() {
            let stored = vec![
                not_an_object(),
                stored_branch(mixed_chain()),
                obj([("kind_id", s(LOG)), ("x_extra", s("kept"))]),
            ];
            let mut root = vec![branch_holding(stored.clone())];

            let written = apply(&mut root, &[frame(0, THEN, None)], |_| {});

            assert_eq!(
                (written, root[0].config.get(THEN)),
                (true, Some(&Variant::Array(stored)))
            );
        }

        #[test]
        fn refuses_path_through_unreadable_entry() {
            let original = vec![branch_holding(vec![not_an_object(), readable("a")])];
            let mut root = original.clone();
            let path = [frame(0, THEN, None), frame(0, THEN, None)];

            let written = set_chain(&mut root, &path, &edited_items());

            assert_eq!((written, root), (false, original));
        }

        #[test]
        fn root_refuses_unreadable_entry() {
            let mut root = vec![step(LOG)];
            let unreadable = ChainItem::Unreadable(UndecodableStep {
                position: 0,
                reason: UndecodableReason::NotAnObject,
                raw: not_an_object(),
            });

            let written = set_chain(
                &mut root,
                &[],
                &[ChainItem::fresh(step(BRANCH)), unreadable],
            );

            assert_eq!((written, root), (false, vec![step(LOG)]));
        }
    }

    #[test]
    fn resolve_chain_returns_empty_through_unreadable_entry() {
        let root = vec![branch_holding(vec![not_an_object(), readable("a")])];

        let resolved = resolve_chain(&root, &[frame(0, THEN, None), frame(0, THEN, None)]);

        assert!(resolved.is_empty());
    }

    mod branch_step_count {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::sub_chain(0, THEN, None)]
        #[case::case_chain(1, "cases", Some(0))]
        fn counts_unreadable_entries_like_resolved_chain(
            #[case] step_index: usize,
            #[case] key: &str,
            #[case] case_index: Option<usize>,
        ) {
            let mut switch = switch_with_two_cases();
            switch.config.insert(
                "cases".to_owned(),
                Variant::Array(vec![obj([
                    ("match", s("x")),
                    ("chain", Variant::Array(mixed_chain())),
                ])]),
            );
            let root = vec![branch_holding(mixed_chain()), switch];
            let resolved = resolve_chain(&root, &[frame(step_index, key, case_index)]).len();

            assert_eq!(
                (
                    branch_step_count(&root[step_index], key, case_index),
                    resolved
                ),
                (4, 4)
            );
        }

        #[rstest]
        #[case::missing_sub_chain(step("core.if"), THEN, None)]
        #[case::case_index_past_end(switch_with_two_cases(), CASES, Some(5))]
        fn returns_zero_for_missing_chain(
            #[case] owner: SubActionStep,
            #[case] key: &str,
            #[case] case_index: Option<usize>,
        ) {
            assert_eq!(branch_step_count(&owner, key, case_index), 0);
        }
    }

    mod case_list_keys {
        use super::*;

        fn registry() -> SubActionRegistry {
            let mut registry = SubActionRegistry::new();
            registry
                .register(Box::new(StubStep::declaring(
                    SWITCH,
                    vec![
                        FormField::SubChain {
                            key: THEN,
                            label: THEN,
                        },
                        FormField::Optional {
                            key: "use_branches",
                            label: "use_branches",
                            inner: Box::new(FormField::CaseList {
                                key: OPTIONAL_CASES_KEY,
                                label: OPTIONAL_CASES_KEY,
                            }),
                        },
                    ],
                )))
                .expect("the switch stub registers");
            registry
        }

        #[test]
        fn reads_case_list_behind_optional_field() {
            assert_eq!(
                case_list_keys(&step(SWITCH), &registry()),
                vec![OPTIONAL_CASES_KEY]
            );
        }

        #[test]
        fn returns_empty_for_kind_without_cases() {
            assert!(case_list_keys(&step(LOG), &registry()).is_empty());
        }
    }

    const CASES: &str = "cases";

    fn named_case(name: &str) -> Variant {
        obj([
            ("match", s(name)),
            ("chain", Variant::Array(vec![s(&format!("{name}-body"))])),
        ])
    }

    fn cases_config(names: &[&str]) -> SubActionConfig {
        SubActionConfig::from([(
            CASES.to_owned(),
            Variant::Array(names.iter().map(|name| named_case(name)).collect()),
        )])
    }

    fn switch_with_mixed_cases() -> SubActionStep {
        let mut switch = step("core.switch");
        switch.config.insert(
            CASES.to_owned(),
            Variant::Array(vec![
                obj([("match", s("one"))]),
                obj([("match", Variant::Array(vec![s("a"), s("b")]))]),
                obj([("match", Variant::Int(7))]),
                obj([("chain", Variant::Array(Vec::new()))]),
                s("not a case"),
            ]),
        );
        switch
    }

    #[rstest::rstest]
    #[case::text_match(0, Some("one"))]
    #[case::multi_value_match(1, None)]
    #[case::int_match(2, Some("7"))]
    #[case::no_match(3, Some(""))]
    #[case::non_case(4, None)]
    #[case::index_past_end(5, None)]
    fn case_match_display_shows_single_match_text(
        #[case] index: usize,
        #[case] display: Option<&str>,
    ) {
        assert_eq!(
            case_match_display(&switch_with_mixed_cases(), CASES, index).as_deref(),
            display
        );
    }

    #[rstest::rstest]
    #[case::text_match(0, false)]
    #[case::multi_value_match(1, true)]
    #[case::int_match(2, false)]
    #[case::no_match(3, false)]
    #[case::non_case(4, false)]
    #[case::index_past_end(5, false)]
    fn case_match_is_multi_detects_value_list(#[case] index: usize, #[case] multi: bool) {
        assert_eq!(
            case_match_is_multi(&switch_with_mixed_cases(), CASES, index),
            multi
        );
    }

    #[rstest::rstest]
    #[case::missing_key(SubActionConfig::new(), 0)]
    #[case::non_list(SubActionConfig::from([(CASES.to_owned(), s("not a list"))]), 0)]
    #[case::two_cases(cases_config(&["a", "b"]), 2)]
    fn case_count_counts_only_list_entries(
        #[case] config: SubActionConfig,
        #[case] expected: usize,
    ) {
        let switch = SubActionStep {
            config,
            ..step("core.switch")
        };

        assert_eq!(case_count(&switch, CASES), expected);
    }

    #[test]
    fn append_empty_case_replaces_non_list_value() {
        let mut config = SubActionConfig::from([(CASES.to_owned(), s("legacy"))]);

        append_empty_case(&mut config, CASES);

        assert_eq!(
            config.get(CASES),
            Some(&Variant::Array(vec![obj([
                ("match", s("")),
                ("chain", Variant::Array(Vec::new())),
            ])]))
        );
    }

    mod remove_case {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::first(0, vec!["b", "c"])]
        #[case::last(2, vec!["a", "b"])]
        fn drops_only_that_case(#[case] index: usize, #[case] expected: Vec<&str>) {
            let mut config = cases_config(&["a", "b", "c"]);

            remove_case(&mut config, CASES, index);

            assert_eq!(config, cases_config(&expected));
        }

        #[test]
        fn ignores_index_past_end() {
            let mut config = cases_config(&["a", "b", "c"]);

            remove_case(&mut config, CASES, 3);

            assert_eq!(config, cases_config(&["a", "b", "c"]));
        }
    }

    mod move_case {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::middle_up(1, true, ["b", "a", "c"])]
        #[case::middle_down(1, false, ["a", "c", "b"])]
        #[case::last_up(2, true, ["a", "c", "b"])]
        #[case::first_down(0, false, ["b", "a", "c"])]
        fn swaps_with_neighbour(
            #[case] index: usize,
            #[case] up: bool,
            #[case] expected: [&str; 3],
        ) {
            let mut config = cases_config(&["a", "b", "c"]);

            move_case(&mut config, CASES, index, up);

            assert_eq!(config, cases_config(&expected));
        }

        #[rstest]
        #[case::first_up(0, true)]
        #[case::last_down(2, false)]
        #[case::past_end_up(3, true)]
        #[case::past_end_down(3, false)]
        #[case::max_index(usize::MAX, false)]
        fn stays_put_at_edge(#[case] index: usize, #[case] up: bool) {
            let mut config = cases_config(&["a", "b", "c"]);

            move_case(&mut config, CASES, index, up);

            assert_eq!(config, cases_config(&["a", "b", "c"]));
        }
    }

    mod set_case_match {
        use rstest::rstest;

        use super::*;

        #[test]
        fn replaces_multi_value_keeping_chain() {
            let body = Variant::Array(vec![s("kept")]);
            let mut config = SubActionConfig::from([(
                CASES.to_owned(),
                Variant::Array(vec![
                    named_case("a"),
                    obj([
                        ("match", Variant::Array(vec![s("x"), s("y")])),
                        ("chain", body.clone()),
                    ]),
                ]),
            )]);

            set_case_match(&mut config, CASES, 1, "typed");

            assert_eq!(
                config.get(CASES),
                Some(&Variant::Array(vec![
                    named_case("a"),
                    obj([("match", s("typed")), ("chain", body)]),
                ]))
            );
        }

        #[rstest]
        #[case::index_past_end(1, Variant::Array(vec![named_case("a")]))]
        #[case::non_case(0, Variant::Array(vec![s("not a case")]))]
        #[case::non_list(0, s("not a list"))]
        fn leaves_config_when_case_missing(#[case] index: usize, #[case] cases: Variant) {
            let mut config = SubActionConfig::from([(CASES.to_owned(), cases)]);
            let before = config.clone();

            set_case_match(&mut config, CASES, index, "typed");

            assert_eq!(config, before);
        }
    }
}
