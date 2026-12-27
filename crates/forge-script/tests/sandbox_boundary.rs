#![expect(clippy::panic, reason = "test fixtures")]
use forge_script::{
    ConditionEvaluator, Engine, EngineConfig, MathEvaluator, ScriptError, validate_syntax,
};
use forge_types::{VARIANT_MAX_COLLECTION_LEN, VARIANT_MAX_DEPTH};
use rstest::rstest;

const HANG_GUARD_MS: u64 = 60_000;
const LIMIT_NOT_REACHED_FIRST: u64 = u64::MAX;
const DATA_REFUSAL: &str = "Script data too large";
const UNCAPTURED_VARIABLE: &str = "Variable not found";
const PAST_THE_COLLECTION_LIMIT: usize = VARIANT_MAX_COLLECTION_LEN * 3;
const INSIDE_THE_COLLECTION_LIMIT: usize = 9_000;
const BIG_TEXT_DOUBLINGS: usize = 19;
const ENOUGH_BIG_TEXTS_TO_LEAVE_THE_BUDGET: usize = 1_000;
const FEW_ENOUGH_BIG_TEXTS_TO_STAY_IN_THE_BUDGET: usize = 100;
const ENOUGH_READS_TO_BE_SAMPLED: usize = 5_000;
const OPS_FOR_A_DEEP_WRAP: u64 = 10_000;
const STACK_FOR_A_DEEP_WRAP: usize = 1 << 28;
const EMPTY_FRAME_CALLS: usize = 2_000;
const REPEAT_RUNS: usize = 3;

fn engine() -> Engine {
    Engine::new(forge_script::EngineSetup {
        config: EngineConfig {
            op_limit: LIMIT_NOT_REACHED_FIRST,
            wall_time_ms: HANG_GUARD_MS,
        },
        ..forge_script::EngineSetup::default()
    })
}

fn refusal(script: &str) -> ScriptError {
    engine()
        .eval_script(script)
        .err()
        .unwrap_or_else(|| panic!("the sandbox ran {script:?}"))
}

fn assert_data_refusal(script: &str) {
    match refusal(script) {
        ScriptError::Runtime { reason } => assert!(reason.contains(DATA_REFUSAL), "{reason}"),
        other => panic!("{other:?}"),
    }
}

fn int_result(script: &str) -> i64 {
    engine()
        .eval_script(script)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .as_int()
        .unwrap_or_else(|got| panic!("returned {got}"))
}

fn big_text_setup() -> String {
    format!("let blob = \"x\"; for step in 0..{BIG_TEXT_DOUBLINGS} {{ blob += blob; }} ")
}

#[derive(Clone, Copy, Debug)]
enum Surface {
    Engine,
    Validation,
    Condition,
    Math,
}

fn compile_on(surface: Surface, source: &str) -> Result<(), ScriptError> {
    let setup = || forge_script::EvaluatorSetup {
        config: EngineConfig::default(),
        ..forge_script::EvaluatorSetup::default()
    };
    match surface {
        Surface::Engine => engine().eval_script(source).map(|_| ()),
        Surface::Validation => validate_syntax(source),
        Surface::Condition => ConditionEvaluator::new(setup()).eval(source).map(|_| ()),
        Surface::Math => MathEvaluator::new(setup()).eval(source).map(|_| ()),
    }
}

#[derive(Clone, Copy, Debug)]
enum MapHome {
    TopLevel,
    NestedObject,
    This,
    FunctionLocal,
    ArrayOfMaps,
}

fn indexed_growth_script(home: MapHome, entries: usize) -> String {
    match home {
        MapHome::TopLevel => format!(
            "let m = #{{}}; let i = 0; while i < {entries} {{ m[`k${{i}}`] = i; i += 1; }} m.len()"
        ),
        MapHome::NestedObject => format!(
            "let m = #{{ inner: #{{}} }}; let i = 0; \
             while i < {entries} {{ m.inner[`k${{i}}`] = i; i += 1; }} m.inner.len()"
        ),
        MapHome::This => format!(
            "fn grow(n) {{ let i = 0; while i < n {{ this[`k${{i}}`] = i; i += 1; }} }} \
             let m = #{{}}; m.grow({entries}); m.len()"
        ),
        MapHome::FunctionLocal => format!(
            "fn build(n) {{ let m = #{{}}; let i = 0; \
             while i < n {{ m[`k${{i}}`] = i; i += 1; }} m.len() }} build({entries})"
        ),
        MapHome::ArrayOfMaps => format!(
            "let a = [#{{}}]; let i = 0; \
             while i < {entries} {{ a[0][`k${{i}}`] = i; i += 1; }} a[0].len()"
        ),
    }
}

fn nested_parens(depth: usize) -> String {
    format!("{}1{}", "(".repeat(depth), ")".repeat(depth))
}

fn oversized_array() -> rhai::Dynamic {
    rhai::Dynamic::from_array(
        (0..PAST_THE_COLLECTION_LIMIT)
            .map(|_| rhai::Dynamic::from_int(1))
            .collect(),
    )
}

#[rstest]
fn dynamic_code_evaluation_is_refused_at_compile_time(
    #[values(
        Surface::Engine,
        Surface::Validation,
        Surface::Condition,
        Surface::Math
    )]
    surface: Surface,
) {
    assert!(matches!(
        compile_on(surface, "eval(\"1\")"),
        Err(ScriptError::Compile { .. })
    ));
}

#[test]
fn module_on_disk_cannot_be_imported() {
    let dir = tempfile::tempdir().expect("a temp dir");
    std::fs::write(dir.path().join("planted.rhai"), "export const secret = 41;")
        .expect("a planted module");
    let script = format!(
        "import \"{}\" as planted; planted::secret + 1",
        dir.path().join("planted").display()
    );

    assert!(engine().eval_script(&script).is_err());
}

#[rstest]
fn no_host_escape_function_exists(
    #[values(
        "open_file(\"/etc/passwd\")",
        "read_string(\"/etc/passwd\")",
        "system(\"id\")",
        "exec(\"id\")",
        "spawn(\"id\")",
        "http_get(\"http://192.0.2.1/\")"
    )]
    script: &str,
) {
    assert!(engine().eval_script(script).is_err());
}

#[test]
fn runaway_recursion_is_runtime_error_not_stack_overflow() {
    assert!(matches!(
        refusal("fn dive(n) { dive(n + 1) } dive(0)"),
        ScriptError::Runtime { .. }
    ));
}

#[test]
fn recursion_inside_call_limit_still_runs() {
    let value = engine()
        .eval_script("fn dive(n) { if n == 0 { 0 } else { dive(n - 1) } } dive(32)")
        .expect("a shallow recursion");

    assert_eq!(value.as_int(), Ok(0));
}

#[rstest]
#[case::string("let s = \"xxxxxxxx\"; loop { s += s; }")]
#[case::array("let a = [0]; loop { a += a; }")]
#[case::map("let m = #{}; let i = 0; loop { m[`k${i}`] = i; i += 1; }")]
fn growing_value_past_its_cap_is_runtime_error(#[case] script: &str) {
    assert!(matches!(refusal(script), ScriptError::Runtime { .. }));
}

#[rstest]
fn nesting_past_expression_depth_is_refused_at_compile_time(
    #[values(Surface::Engine, Surface::Validation)] surface: Surface,
) {
    assert!(matches!(
        compile_on(surface, &nested_parens(200)),
        Err(ScriptError::Compile { .. })
    ));
}

#[test]
fn nesting_inside_expression_depth_runs() {
    assert!(engine().eval_script(&nested_parens(8)).is_ok());
}

#[rstest]
fn indexing_map_past_collection_limit_is_refused_wherever_map_lives(
    #[values(
        MapHome::TopLevel,
        MapHome::NestedObject,
        MapHome::This,
        MapHome::FunctionLocal,
        MapHome::ArrayOfMaps
    )]
    home: MapHome,
) {
    assert_data_refusal(&indexed_growth_script(home, PAST_THE_COLLECTION_LIMIT));
}

#[rstest]
fn map_inside_collection_limit_is_left_alone_wherever_it_lives(
    #[values(
        MapHome::TopLevel,
        MapHome::NestedObject,
        MapHome::This,
        MapHome::FunctionLocal,
        MapHome::ArrayOfMaps
    )]
    home: MapHome,
) {
    assert_eq!(
        int_result(&indexed_growth_script(home, INSIDE_THE_COLLECTION_LIMIT)),
        i64::try_from(INSIDE_THE_COLLECTION_LIMIT).expect("a small count")
    );
}

#[test]
fn growing_map_is_refused_even_when_helpers_do_most_of_reading() {
    let script = format!(
        "fn key(i) {{ let t = 0; let n = 0; while n < 300 {{ t += i; n += 1; }} t }} \
         let m = #{{}}; let i = 0; \
         while i < {PAST_THE_COLLECTION_LIMIT} {{ m[`k${{key(i)}}`] = i; i += 1; }} m.len()"
    );

    assert_data_refusal(&script);
}

#[rstest]
#[case::values("m[`k${i}`] = blob;")]
#[case::keys("m[`${blob}${i}`] = 0;")]
fn big_texts_past_data_budget_are_refused(#[case] body: &str) {
    let setup = big_text_setup();
    let limit = ENOUGH_BIG_TEXTS_TO_LEAVE_THE_BUDGET;
    let script =
        format!("{setup}let m = #{{}}; let i = 0; while i < {limit} {{ {body} i += 1; }} m.len()");

    assert_data_refusal(&script);
}

#[test]
fn big_values_inside_data_budget_are_left_alone() {
    let setup = big_text_setup();
    let limit = FEW_ENOUGH_BIG_TEXTS_TO_STAY_IN_THE_BUDGET;
    let script = format!(
        "{setup}let m = #{{}}; let i = 0; while i < {limit} {{ m[`k${{i}}`] = blob; i += 1; }} \
         let reads = 0; while reads < {ENOUGH_READS_TO_BE_SAMPLED} {{ reads += 1; }} i"
    );

    assert_eq!(
        int_result(&script),
        i64::try_from(limit).expect("a small count")
    );
}

#[rstest]
#[case::array("v = [v];")]
#[case::map("v = #{ inner: v };")]
fn wrapping_value_past_nesting_limit_is_refused(#[case] wrap: &str) {
    let script = format!(
        "let v = 0; let i = 0; while i < {ENOUGH_READS_TO_BE_SAMPLED} {{ {wrap} i += 1; }} i"
    );

    assert_data_refusal(&script);
}

#[rstest]
#[case::array("this = [this];")]
#[case::map("this = #{ inner: this };")]
fn wrapping_this_past_nesting_limit_is_refused_without_any_variable_read(#[case] wrap: &str) {
    let script = format!("fn wrap() {{ loop {{ {wrap} }} }} let v = 0; v.wrap(); v");
    let outcome = std::thread::Builder::new()
        .stack_size(STACK_FOR_A_DEEP_WRAP)
        .spawn(move || {
            Engine::new(forge_script::EngineSetup {
                config: EngineConfig {
                    op_limit: OPS_FOR_A_DEEP_WRAP,
                    wall_time_ms: HANG_GUARD_MS,
                },
                ..forge_script::EngineSetup::default()
            })
            .eval_script(&script)
            .map(|_| ())
        })
        .expect("a thread")
        .join()
        .expect("the script thread");

    assert!(
        matches!(&outcome, Err(ScriptError::Runtime { reason }) if reason.contains(DATA_REFUSAL)),
        "{outcome:?}"
    );
}

#[test]
fn nesting_at_depth_limit_is_left_alone() {
    let script = format!(
        "let v = []; let i = 0; while i < {VARIANT_MAX_DEPTH} {{ v = [v]; i += 1; }} \
         let reads = 0; while reads < {ENOUGH_READS_TO_BE_SAMPLED} {{ reads += 1; }} i"
    );

    assert_eq!(int_result(&script), i64::from(VARIANT_MAX_DEPTH));
}

#[test]
fn bound_constant_past_every_limit_is_not_refused() {
    let mut scope = rhai::Scope::new();
    scope.push_constant_dynamic("bound", oversized_array());
    let body = format!(
        "let total = 0; let i = 0; \
         while i < {ENOUGH_READS_TO_BE_SAMPLED} {{ total += bound[0]; i += 1; }} total"
    );

    let total = engine()
        .eval_in_scope(&body, &mut scope)
        .expect("a constant is read, never grown")
        .as_int();

    assert_eq!(
        total,
        Ok(i64::try_from(ENOUGH_READS_TO_BE_SAMPLED).expect("a small count"))
    );
}

#[test]
fn bound_mutable_value_past_limit_is_refused() {
    let mut scope = rhai::Scope::new();
    scope.push_dynamic("bound", oversized_array());
    let body =
        format!("let i = 0; while i < {ENOUGH_READS_TO_BE_SAMPLED} {{ bound[0] = i; i += 1; }} i");

    let refused = engine().eval_in_scope(&body, &mut scope);

    assert!(
        matches!(&refused, Err(ScriptError::Runtime { reason }) if reason.contains(DATA_REFUSAL)),
        "{refused:?}"
    );
}

#[rstest]
#[case::map_at_collection_limit(
    format!(
        "let m = #{{}}; let i = 0; \
         while i < {VARIANT_MAX_COLLECTION_LEN} {{ m[`k${{i}}`] = i; i += 1; }} \
         let reads = 0; while reads < {ENOUGH_READS_TO_BE_SAMPLED} {{ reads += 1; }} m.len()"
    ),
    VARIANT_MAX_COLLECTION_LEN
)]
#[case::reentrant_pointer(
    format!(
        "let m = #{{ n: 0 }}; let bump = |d| {{ this.n += d; }}; let i = 0; \
         while i < {ENOUGH_READS_TO_BE_SAMPLED} {{ m.call(bump, 1); i += 1; }} m.n"
    ),
    ENOUGH_READS_TO_BE_SAMPLED
)]
#[case::empty_frames(
    format!("fn one() {{ 1 }} let i = 0; while i < {EMPTY_FRAME_CALLS} {{ i += one(); }} i"),
    EMPTY_FRAME_CALLS
)]
fn sampling_never_refuses_legitimate_script_however_often_it_runs(
    #[case] script: String,
    #[case] count: usize,
) {
    let engine = engine();
    let values: Vec<_> = (0..REPEAT_RUNS)
        .map(|_| {
            engine
                .eval_script(&script)
                .ok()
                .and_then(|v| v.as_int().ok())
        })
        .collect();

    assert_eq!(values, vec![i64::try_from(count).ok(); REPEAT_RUNS]);
}

#[rstest]
#[case::read("let a = 1; let f = || a; f.call()")]
#[case::write("let n = 0; let f = || n += 1; f.call(); n")]
#[case::through_map("let m = #{}; let f = || m.len(); f.call()")]
fn closure_cannot_reach_variable_it_would_capture(#[case] script: &str) {
    match refusal(script) {
        ScriptError::Runtime { reason } => {
            assert!(reason.contains(UNCAPTURED_VARIABLE), "{reason}")
        }
        other => panic!("{other:?}"),
    }
}

#[rstest]
#[case::anonymous("let f = |x| x + 1; f.call(1)")]
#[case::named("fn up(x) { x + 1 } Fn(\"up\").call(1)")]
fn function_pointer_that_captures_nothing_still_runs(#[case] script: &str) {
    assert_eq!(int_result(script), 2);
}

#[rstest]
fn currying_is_refused_at_compile_time(
    #[values(
        "fn g(x, y) { x } Fn(\"g\").curry(1)",
        "fn g(x, y) { x } curry(Fn(\"g\"), 1)"
    )]
    source: &str,
    #[values(
        Surface::Engine,
        Surface::Validation,
        Surface::Condition,
        Surface::Math
    )]
    surface: Surface,
) {
    assert!(matches!(
        compile_on(surface, source),
        Err(ScriptError::Compile { .. })
    ));
}

#[rstest]
#[case::literal_name("fn g(x, y) { x } Fn(\"curry\").call(Fn(\"g\"), 1)")]
#[case::built_name("fn g(x, y) { x } let name = \"cur\" + \"ry\"; Fn(name).call(Fn(\"g\"), 1)")]
fn currying_cannot_be_reached_through_function_pointer_by_name(#[case] source: &str) {
    assert!(matches!(refusal(source), ScriptError::Compile { .. }));
}
