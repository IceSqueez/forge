#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_script::{Engine, EngineConfig, ScriptError};
use forge_types::Variant;
use rstest::rstest;

const WORKER_STACK: usize = 2 << 20;
const HIGHEST_OP_LIMIT: u64 = 10_000_000;
const HANG_GUARD_MS: u64 = 60_000;
const DATA_REFUSAL: &str = "Script data too large";
const BIG_MAP: &str = "let big = #{}; let j = 0; while j < 9000 { big[`k${j}`] = j; j += 1; } ";

fn run_on_worker_stack(script: String) -> Result<Option<Variant>, ScriptError> {
    std::thread::Builder::new()
        .stack_size(WORKER_STACK)
        .spawn(move || {
            Engine::new(forge_script::EngineSetup {
                config: EngineConfig {
                    op_limit: HIGHEST_OP_LIMIT,
                    wall_time_ms: HANG_GUARD_MS,
                },
                ..forge_script::EngineSetup::default()
            })
            .eval_in_scope_as_variant(&script, &mut rhai::Scope::new())
        })
        .expect("a thread")
        .join()
        .expect("the script thread")
}

fn assert_refused_as_data(script: String) {
    let outcome = run_on_worker_stack(script);
    assert!(
        matches!(&outcome, Err(ScriptError::Runtime { reason }) if reason.contains(DATA_REFUSAL)),
        "{outcome:?}"
    );
}

fn wrapped(depth: usize) -> String {
    format!("{}v{}", "[".repeat(depth), "]".repeat(depth))
}

fn map_wrapped(depth: usize) -> String {
    format!("{}v{}", "#{a:".repeat(depth), "}".repeat(depth))
}

#[rstest]
#[case::eight_arrays(wrapped(8))]
#[case::deepest_parsable_arrays(wrapped(15))]
#[case::eight_maps(map_wrapped(8))]
fn dense_wraps_beside_big_map_are_refused_before_stack_runs_out(#[case] wrap: String) {
    assert_refused_as_data(format!("{BIG_MAP}let v = 0; loop {{ v = {wrap}; }} 0"));
}

#[rstest]
#[case::for_loop(format!("let v = 0; for i in 0..100000000 {{ v = {}; }} 0", wrapped(8)))]
#[case::if_expression(format!(
    "let v = 0; loop {{ v = if true {{ {} }} else {{ 0 }}; }} 0",
    wrapped(8)
))]
#[case::switch_expression(format!(
    "let v = 0; loop {{ v = switch 1 {{ 1 => {}, _ => 0 }}; }} 0",
    wrapped(8)
))]
#[case::function_result(format!(
    "fn w(v) {{ {} }} let v = 0; loop {{ v = w(w(w(w(v)))); }} 0",
    wrapped(8)
))]
#[case::constant_in_function(format!(
    "fn w(v) {{ const c = {}; c }} let v = 0; loop {{ v = w(v); }} 0",
    wrapped(8)
))]
#[case::indexed_slot("let v = [0]; loop { v[0] = [[[[[[[[v[0]]]]]]]]]; } 0".to_owned())]
#[case::this("fn w() { loop { this = [[[[[[[[this]]]]]]]]; } } let v = 0; v.w(); 0".to_owned())]
#[case::function_arguments_across_calls(
    "fn r(n, v) { let i = 0; while i < 1000 { v = [v]; i += 1; } \
     if n == 0 { v } else { r(n - 1, v) } } r(60, 0)"
        .to_owned()
)]
fn wraps_hidden_from_plain_assignment_are_refused_before_stack_runs_out(#[case] script: String) {
    assert_refused_as_data(script);
}

#[rstest]
#[case::returned("v")]
#[case::debug_text("v.to_debug()")]
#[case::interpolated("`${v}`")]
#[case::cloned("let c = v; [c, c]")]
#[case::compared("let c = v; c == v")]
fn reading_deep_value_is_refused_at_nesting_limit(#[case] tail: &str) {
    let deep = "let v = 0; let i = 0; while i < 900 { v = [v]; i += 1; } ";
    assert_refused_as_data(format!("{deep}{tail}"));
}
