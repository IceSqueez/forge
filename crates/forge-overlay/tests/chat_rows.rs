#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common::{CHAT_KIND, registry, sub_alert_instance, text, with_kind};

use forge_overlay::config::{
    COMMAND_PREFIX, DEFAULT_ROW_LIMIT, HIDDEN_ACCOUNTS, HIDE_COMMANDS, HIDE_ROWS,
    HIDE_ROWS_AFTER_MAX_SECS, HIDE_ROWS_AFTER_MIN_SECS, HIDE_ROWS_AFTER_SECS, POSITION, ROW_LIMIT,
    ROW_LIMIT_MAX, ROW_LIMIT_MIN, TEXT_SIZE,
};
use forge_overlay::{
    OverlayConfig, OverlayError, config_document, effective_overlay_config, validate_overlay_config,
};
use forge_types::Variant;
use rstest::rstest;
use serde_json::{Value, json};

fn one(key: &str, value: Variant) -> OverlayConfig {
    OverlayConfig::from([(key.to_owned(), value)])
}

fn stored_before_the_row_settings() -> OverlayConfig {
    OverlayConfig::from([
        (POSITION.to_owned(), text("top")),
        (TEXT_SIZE.to_owned(), Variant::Int(20)),
    ])
}

fn page_config(stored: OverlayConfig) -> Value {
    let reg = registry();
    let descriptor = reg
        .get(CHAT_KIND)
        .expect("the chat kind ships in this build");
    let mut instance = sub_alert_instance(CHAT_KIND);
    instance.config = stored;
    let document = config_document(&instance, descriptor).expect("the config document builds");
    let parsed: Value = serde_json::from_str(&document).expect("the document is valid JSON");
    parsed["config"].clone()
}

fn page_number(behavior: &str, name: &str) -> i64 {
    let declaration = format!("var {name} = ");
    let start = behavior
        .find(&declaration)
        .expect("the chat page declares the constant")
        + declaration.len();
    let rest = &behavior[start..];
    let end = rest.find(';').expect("a declaration ends with a semicolon");
    rest[..end]
        .trim()
        .parse()
        .expect("the constant is a whole number")
}

mod legacy_chat {
    use super::*;

    #[rstest]
    #[case::row_limit(ROW_LIMIT, Variant::Int(15))]
    #[case::hide_rows(HIDE_ROWS, Variant::Bool(false))]
    #[case::hide_rows_after(HIDE_ROWS_AFTER_SECS, Variant::Int(30))]
    #[case::hide_commands(HIDE_COMMANDS, Variant::Bool(false))]
    #[case::command_prefix(COMMAND_PREFIX, text("!"))]
    #[case::hidden_accounts(HIDDEN_ACCOUNTS, text(""))]
    fn gets_default_for(#[case] key: &str, #[case] expected: Variant) {
        let effective = with_kind(CHAT_KIND, |descriptor| {
            effective_overlay_config(descriptor, &stored_before_the_row_settings())
        });

        assert_eq!(effective.get(key), Some(&expected));
    }

    #[test]
    fn validates() {
        let refusal = with_kind(CHAT_KIND, |descriptor| {
            validate_overlay_config(descriptor, &stored_before_the_row_settings()).err()
        });

        assert!(refusal.is_none(), "{refusal:?}");
    }
}

#[rstest]
#[case::defaults(OverlayConfig::new(), [json!(15), json!(false), json!(30)])]
#[case::chosen(
    OverlayConfig::from([
        (ROW_LIMIT.to_owned(), Variant::Int(100)),
        (HIDE_ROWS.to_owned(), Variant::Bool(true)),
        (HIDE_ROWS_AFTER_SECS.to_owned(), Variant::Int(1)),
    ]),
    [json!(100), json!(true), json!(1)]
)]
fn config_document_carries_row_settings(
    #[case] stored: OverlayConfig,
    #[case] expected: [Value; 3],
) {
    let config = page_config(stored);

    assert_eq!(
        [
            config[ROW_LIMIT].clone(),
            config[HIDE_ROWS].clone(),
            config[HIDE_ROWS_AFTER_SECS].clone(),
        ],
        expected
    );
}

mod form {
    use super::*;

    #[rstest]
    #[case::row_limit_min(ROW_LIMIT, 1)]
    #[case::row_limit_min_plus_one(ROW_LIMIT, 2)]
    #[case::row_limit_max_minus_one(ROW_LIMIT, 99)]
    #[case::row_limit_max(ROW_LIMIT, 100)]
    #[case::hide_after_min(HIDE_ROWS_AFTER_SECS, 1)]
    #[case::hide_after_min_plus_one(HIDE_ROWS_AFTER_SECS, 2)]
    #[case::hide_after_max_minus_one(HIDE_ROWS_AFTER_SECS, 299)]
    #[case::hide_after_max(HIDE_ROWS_AFTER_SECS, 300)]
    fn accepts_in_bounds(#[case] key: &str, #[case] value: i64) {
        let verdict = with_kind(CHAT_KIND, |descriptor| {
            validate_overlay_config(descriptor, &one(key, Variant::Int(value)))
        });

        assert!(verdict.is_ok(), "{verdict:?}");
    }

    #[rstest]
    #[case::row_limit_min_minus_one(ROW_LIMIT, 0, 1, 100)]
    #[case::row_limit_max_plus_one(ROW_LIMIT, 101, 1, 100)]
    #[case::row_limit_i64_min(ROW_LIMIT, i64::MIN, 1, 100)]
    #[case::row_limit_i64_max(ROW_LIMIT, i64::MAX, 1, 100)]
    #[case::hide_after_min_minus_one(HIDE_ROWS_AFTER_SECS, 0, 1, 300)]
    #[case::hide_after_max_plus_one(HIDE_ROWS_AFTER_SECS, 301, 1, 300)]
    #[case::hide_after_i64_min(HIDE_ROWS_AFTER_SECS, i64::MIN, 1, 300)]
    #[case::hide_after_i64_max(HIDE_ROWS_AFTER_SECS, i64::MAX, 1, 300)]
    fn rejects_out_of_bounds(
        #[case] key: &str,
        #[case] value: i64,
        #[case] min: i64,
        #[case] max: i64,
    ) {
        let err = with_kind(CHAT_KIND, |descriptor| {
            validate_overlay_config(descriptor, &one(key, Variant::Int(value)))
                .expect_err("a value outside the supported range must be refused")
        });

        assert!(
            matches!(
                &err,
                OverlayError::OutOfRange { key: k, min: lo, max: hi }
                    if k == key && *lo == min && *hi == max
            ),
            "{err:?}"
        );
    }
}

mod page {
    use super::*;

    #[rstest]
    #[case::default_row_limit("DEFAULT_ROW_LIMIT", DEFAULT_ROW_LIMIT)]
    #[case::row_limit_min("ROW_LIMIT_MIN", ROW_LIMIT_MIN)]
    #[case::row_limit_max("ROW_LIMIT_MAX", ROW_LIMIT_MAX)]
    #[case::hide_after_min("HIDE_AFTER_MIN_SECS", HIDE_ROWS_AFTER_MIN_SECS)]
    #[case::hide_after_max("HIDE_AFTER_MAX_SECS", HIDE_ROWS_AFTER_MAX_SECS)]
    fn declares_config_constant(#[case] name: &str, #[case] declared: i64) {
        let behavior = with_kind(CHAT_KIND, |descriptor| descriptor.page_assets().behavior);

        assert_eq!(page_number(behavior, name), declared);
    }

    #[rstest]
    #[case::row_limit(ROW_LIMIT)]
    #[case::hide_rows(HIDE_ROWS)]
    #[case::hide_rows_after(HIDE_ROWS_AFTER_SECS)]
    fn reads_row_key(#[case] key: &str) {
        let behavior = with_kind(CHAT_KIND, |descriptor| descriptor.page_assets().behavior);

        assert!(behavior.contains(&format!("config.{key}")));
    }
}
