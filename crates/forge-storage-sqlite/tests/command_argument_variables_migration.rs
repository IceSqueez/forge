#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::BTreeMap;

use forge_storage_sqlite::{MIGRATIONS, apply_migrations, connect};
use forge_types::{SubActionStep, Variant};
use rstest::rstest;
use sqlx::SqlitePool;
use sqlx::sqlite::SqlitePoolOptions;
use tempfile::TempDir;

const VERSION_BEFORE_COMMAND_ARGUMENTS: i64 = 63;
const QUEUE: &str = "01JQUEUEAAAAAAAAAAAAAAAAAA";
const KICK: &str = "kick.chat.command";
const YOUTUBE: &str = "youtube.chat.command";
const TWITCH: &str = "twitch.chat.command";
const LOG: &str = "core.log.write";
const RUN: &str = "core.action.run";
const MESSAGE: &str = "message";
const ARRAY_SOURCE: &str = "array_source";

const FIRST: &str = "01JACTIONAAAAAAAAAAAAAAAA1";
const SECOND: &str = "01JACTIONAAAAAAAAAAAAAAAA2";
const THIRD: &str = "01JACTIONAAAAAAAAAAAAAAAA3";

fn step(kind_id: &str, key: &str, value: &str) -> SubActionStep {
    SubActionStep {
        kind_id: kind_id.to_owned(),
        config: BTreeMap::from([(key.to_owned(), Variant::String(value.to_owned()))]),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn logging(text: &str) -> SubActionStep {
    step(LOG, MESSAGE, text)
}

fn calling(action: &str) -> SubActionStep {
    step(RUN, "action_id", action)
}

fn nested_in_a_branch(inner: &SubActionStep) -> SubActionStep {
    let encoded = Variant::Object(BTreeMap::from([
        ("kind_id".to_owned(), Variant::String(inner.kind_id.clone())),
        ("config".to_owned(), Variant::Object(inner.config.clone())),
        ("enabled".to_owned(), Variant::Bool(true)),
    ]));
    SubActionStep {
        config: BTreeMap::from([("then_chain".to_owned(), Variant::Array(vec![encoded]))]),
        ..step("core.flow.branch", MESSAGE, "")
    }
}

struct Seeded {
    pool: SqlitePool,
    _dir: TempDir,
    actions: usize,
    overrides: String,
}

impl Seeded {
    async fn empty() -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let url = common::database_url(&dir);
        let pool = connect(&url).await.expect("a database");
        Self::prepared(pool, dir).await
    }

    async fn prepared(pool: SqlitePool, dir: TempDir) -> Self {
        MIGRATIONS
            .run_to(VERSION_BEFORE_COMMAND_ARGUMENTS, &pool)
            .await
            .expect("the schema before the command variables");
        sqlx::query("INSERT INTO queues (id, name, description, blocking, concurrency) VALUES (?, 'q', '', 1, 1)")
            .bind(QUEUE)
            .execute(&pool)
            .await
            .expect("a stored queue");
        Self {
            pool,
            _dir: dir,
            actions: 0,
            overrides: "{}".to_owned(),
        }
    }

    async fn action(&mut self, id: &str, triggers: &[&str], steps: &[SubActionStep]) {
        self.actions += 1;
        sqlx::query("INSERT INTO actions (id, name, queue_id, sub_actions) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(format!("action {}", self.actions))
            .bind(QUEUE)
            .bind(serde_json::to_string(steps).expect("the steps encode"))
            .execute(&self.pool)
            .await
            .expect("a stored action");
        for (position, kind_id) in (0_i64..).zip(triggers) {
            let trigger_id = format!("{id}-{position}");
            sqlx::query(
                "INSERT INTO trigger_instances (id, kind_id, name, overrides, user_defined) VALUES (?, ?, 'cmd', ?, 1)",
            )
                .bind(&trigger_id)
                .bind(kind_id)
                .bind(&self.overrides)
                .execute(&self.pool)
                .await
                .expect("a stored trigger");
            sqlx::query(
                "INSERT INTO action_trigger_instances (action_id, trigger_instance_id, position)
                 VALUES (?, ?, ?)",
            )
            .bind(id)
            .bind(&trigger_id)
            .bind(position)
            .execute(&self.pool)
            .await
            .expect("a stored binding");
        }
    }

    async fn migrated(&self) {
        apply_migrations(&self.pool)
            .await
            .expect("the migrations apply");
    }

    async fn steps(&self, id: &str) -> Vec<SubActionStep> {
        let stored: String = sqlx::query_scalar("SELECT sub_actions FROM actions WHERE id = ?")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .expect("the action reads");
        serde_json::from_str(&stored).expect("the migrated steps still decode")
    }

    async fn stored_value(&self, id: &str, position: usize, key: &str) -> Variant {
        self.steps(id).await[position].config[key].clone()
    }

    async fn stored_text(&self, id: &str) -> Variant {
        self.stored_value(id, 0, MESSAGE).await
    }
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

async fn after_migration(kind_id: &str, steps: &[SubActionStep]) -> Seeded {
    let mut seeded = Seeded::empty().await;
    seeded.action(FIRST, &[kind_id], steps).await;
    seeded.migrated().await;
    seeded
}

#[tokio::test]
async fn drops_temporary_tables() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let url = format!(
        "sqlite://{}?mode=rwc",
        dir.path().join("forge.db").display()
    );
    let one_connection = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .expect("a database on one connection");
    let mut seeded = Seeded::prepared(one_connection, dir).await;
    seeded.action(FIRST, &[KICK], &[logging("%args%")]).await;

    seeded.migrated().await;

    let left: Vec<String> = sqlx::query_scalar("SELECT name FROM sqlite_temp_master WHERE tbl_name IN ('command_argument_readers', 'command_argument_writers', 'variable_output_fields', 'kick_command_words', 'command_name_edits')")
        .fetch_all(&seeded.pool)
        .await
        .expect("the temporary schema reads");
    assert_eq!(left, Vec::<String>::new());
}

#[tokio::test]
async fn skips_malformed_row() {
    let mut seeded = Seeded::empty().await;
    seeded.action(FIRST, &[KICK], &[logging("%args%")]).await;
    sqlx::query("UPDATE actions SET sub_actions = 'not json' WHERE id = ?")
        .bind(FIRST)
        .execute(&seeded.pool)
        .await
        .expect("a malformed row");
    seeded.action(SECOND, &[KICK], &[logging("%args%")]).await;

    seeded.migrated().await;

    assert_eq!(seeded.stored_text(SECOND).await, text("%command.tail%"));
}

mod args {
    use super::*;

    #[rstest]
    #[case::kick_bare(KICK, "got %args%!", "got %command.tail%!")]
    #[case::kick_indexed(
        KICK,
        "%args.0% and %args.12%",
        "%command.args.0% and %command.args.12%"
    )]
    #[case::youtube_bare(YOUTUBE, "got %args%!", "got %command.args%!")]
    #[case::youtube_indexed(YOUTUBE, "%args.0%", "%command.args.0%")]
    #[tokio::test]
    async fn rewrites_reference_to_variable_of_same_shape(
        #[case] kind_id: &str,
        #[case] old: &str,
        #[case] new: &str,
    ) {
        let seeded = after_migration(kind_id, &[logging(old)]).await;

        assert_eq!(seeded.stored_text(FIRST).await, text(new));
    }

    #[rstest]
    #[case::count_suffix("%args_count%")]
    #[case::dotted_prefix("%my.args%")]
    #[case::no_percent("args")]
    #[case::text_before_percent("100%args")]
    #[tokio::test]
    async fn keeps_lookalike_name(#[case] name: &str) {
        let seeded = after_migration(KICK, &[logging(name)]).await;

        assert_eq!(seeded.stored_text(FIRST).await, text(name));
    }

    #[rstest]
    #[case::bare("args", "command.args")]
    #[case::percent("%args%", "%command.args%")]
    #[tokio::test]
    async fn rewrites_array_source_to_argument_array(
        #[values(KICK, YOUTUBE)] kind_id: &str,
        #[case] old: &str,
        #[case] new: &str,
    ) {
        let looping = step("core.flow.foreach", ARRAY_SOURCE, old);

        let seeded = after_migration(kind_id, &[looping]).await;

        assert_eq!(seeded.stored_value(FIRST, 0, ARRAY_SOURCE).await, text(new));
    }

    #[rstest]
    #[tokio::test]
    async fn keeps_references_when_action_writes_args(#[values("args", "%args%")] spelling: &str) {
        let writers = [
            ("core.args.set", "name"),
            ("core.math.evaluate", "into_var"),
            ("core.globals.get", "into_arg"),
            ("core.random.int", "target_var"),
            ("core.string.regex_match", "captures_into_var"),
            ("core.action.schedule", "due_at_into_var"),
            ("core.action.schedule", "id_into_var"),
        ];

        let mut stored = Vec::new();
        for (kind_id, field) in writers {
            let seeded =
                after_migration(KICK, &[logging("%args%"), step(kind_id, field, spelling)]).await;
            stored.push((kind_id, field, seeded.stored_text(FIRST).await));
        }

        assert_eq!(
            stored,
            writers.map(|(kind_id, field)| (kind_id, field, text("%args%")))
        );
    }

    #[tokio::test]
    async fn keeps_references_when_nested_step_writes_args() {
        let writer = step("core.args.set", "name", "args");

        let seeded = after_migration(KICK, &[logging("%args%"), nested_in_a_branch(&writer)]).await;

        assert_eq!(seeded.stored_text(FIRST).await, text("%args%"));
    }

    #[rstest]
    #[case::twitch_command(&[TWITCH], "%args%")]
    #[case::no_trigger(&[], "%args.0%")]
    #[case::kick_message(&["kick.chat.message"], "%args%")]
    #[tokio::test]
    async fn keeps_references_without_command_trigger(
        #[case] triggers: &[&str],
        #[case] reference: &str,
    ) {
        let mut seeded = Seeded::empty().await;
        seeded.action(FIRST, triggers, &[logging(reference)]).await;

        seeded.migrated().await;

        assert_eq!(seeded.stored_text(FIRST).await, text(reference));
    }

    #[tokio::test]
    async fn prefers_kick_tail_when_bound_to_both_commands() {
        let mut seeded = Seeded::empty().await;
        seeded
            .action(FIRST, &[KICK, YOUTUBE], &[logging("%args% %args.0%")])
            .await;

        seeded.migrated().await;

        assert_eq!(
            seeded.stored_text(FIRST).await,
            text("%command.tail% %command.args.0%")
        );
    }

    #[tokio::test]
    async fn rewrites_actions_reached_through_call_chain() {
        let mut seeded = Seeded::empty().await;
        seeded
            .action(FIRST, &[YOUTUBE], &[logging("%args%"), calling(SECOND)])
            .await;
        seeded
            .action(SECOND, &[], &[logging("%args%"), calling(THIRD)])
            .await;
        seeded.action(THIRD, &[], &[logging("%args.1%")]).await;

        seeded.migrated().await;

        assert_eq!(
            (
                seeded.stored_text(FIRST).await,
                seeded.stored_text(SECOND).await,
                seeded.stored_text(THIRD).await,
            ),
            (
                text("%command.args%"),
                text("%command.args%"),
                text("%command.args.1%"),
            )
        );
    }

    #[tokio::test]
    async fn rewrites_both_actions_of_call_cycle() {
        let mut seeded = Seeded::empty().await;
        seeded
            .action(FIRST, &[KICK], &[logging("%args%"), calling(SECOND)])
            .await;
        seeded
            .action(SECOND, &[], &[logging("%args%"), calling(FIRST)])
            .await;

        seeded.migrated().await;

        assert_eq!(
            (
                seeded.stored_text(FIRST).await,
                seeded.stored_text(SECOND).await,
            ),
            (text("%command.tail%"), text("%command.tail%"))
        );
    }

    mod rewrites_reference_in {
        use super::*;

        async fn migrated_steps() -> Vec<SubActionStep> {
            let nested = nested_in_a_branch(&logging("%args.0%"));
            let guarded = SubActionStep {
                condition: Some(r#"%args% == "go""#.to_owned()),
                label: Some("said %args%".to_owned()),
                ..logging("plain")
            };
            after_migration(KICK, &[nested, guarded])
                .await
                .steps(FIRST)
                .await
        }

        #[tokio::test]
        async fn nested_step() {
            let steps = migrated_steps().await;

            assert_eq!(
                steps[0].config["then_chain"],
                nested_in_a_branch(&logging("%command.args.0%")).config["then_chain"]
            );
        }

        #[tokio::test]
        async fn condition() {
            let steps = migrated_steps().await;

            assert_eq!(
                steps[1].condition.as_deref(),
                Some(r#"%command.tail% == "go""#)
            );
        }

        #[tokio::test]
        async fn label() {
            let steps = migrated_steps().await;

            assert_eq!(steps[1].label.as_deref(), Some("said %command.tail%"));
        }
    }

    #[tokio::test]
    async fn keeps_callee_reference_when_caller_writes_args() {
        let mut seeded = Seeded::empty().await;
        seeded
            .action(
                FIRST,
                &[KICK],
                &[step("core.args.set", "name", "args"), calling(SECOND)],
            )
            .await;
        seeded.action(SECOND, &[], &[logging("%args%")]).await;

        seeded.migrated().await;

        assert_eq!(seeded.stored_text(SECOND).await, text("%args%"));
    }

    #[tokio::test]
    async fn rewrites_callee_reached_by_plain_chain() {
        let mut seeded = Seeded::empty().await;
        seeded
            .action(
                FIRST,
                &[KICK],
                &[step("core.args.set", "name", "args"), calling(THIRD)],
            )
            .await;
        seeded
            .action(SECOND, &[KICK], &[logging("hi"), calling(THIRD)])
            .await;
        seeded.action(THIRD, &[], &[logging("%args%")]).await;

        seeded.migrated().await;

        assert_eq!(seeded.stored_text(THIRD).await, text("%command.tail%"));
    }

    #[rstest]
    #[case::globals_set("core.globals.set")]
    #[case::globals_increment("core.globals.increment")]
    #[tokio::test]
    async fn rewrites_despite_global_named_args(#[case] kind_id: &str) {
        let seeded =
            after_migration(KICK, &[logging("%args%"), step(kind_id, "name", "args")]).await;

        assert_eq!(seeded.stored_text(FIRST).await, text("%command.tail%"));
    }

    #[tokio::test]
    async fn rewrites_despite_non_writer_field_named_args() {
        let seeded = after_migration(
            KICK,
            &[
                logging("%args%"),
                step("core.log.write", "into_var", "args"),
            ],
        )
        .await;

        assert_eq!(seeded.stored_text(FIRST).await, text("%command.tail%"));
    }
}

mod command_name {
    use super::*;

    fn phrase_overrides(phrase: &str) -> String {
        serde_json::to_string(&BTreeMap::from([(
            "phrase".to_owned(),
            Variant::String(phrase.to_owned()),
        )]))
        .expect("the overrides encode")
    }

    fn guarded(condition: &str) -> SubActionStep {
        SubActionStep {
            condition: Some(condition.to_owned()),
            ..logging("plain")
        }
    }

    async fn after_migration_on_phrase(phrase: &str, steps: &[SubActionStep]) -> Seeded {
        let mut seeded = Seeded::empty().await;
        seeded.overrides = phrase_overrides(phrase);
        seeded.action(FIRST, &[KICK], steps).await;
        seeded.migrated().await;
        seeded
    }

    fn switch_on(value: &str, cases: &[&str]) -> SubActionStep {
        let cases = cases
            .iter()
            .map(|matched| {
                Variant::Object(BTreeMap::from([
                    ("match".to_owned(), text(matched)),
                    ("chain".to_owned(), Variant::Array(Vec::new())),
                ]))
            })
            .collect();
        let mut switch = step("core.logic.switch_case", "expression", value);
        switch
            .config
            .insert("cases".to_owned(), Variant::Array(cases));
        switch
    }

    async fn first_condition(seeded: &Seeded) -> Option<String> {
        seeded.steps(FIRST).await[0].condition.clone()
    }

    #[rstest]
    #[case::bang("!so", r#"%command_name% == "!so""#, r#"%command_name% == "so""#)]
    #[case::tilde("~so", r#""~so" != %command_name%"#, r#""so" != %command_name%"#)]
    #[case::double_bang("!!so", "%command_name% == `!!so`", "%command_name% == `so`")]
    #[case::multi_word(
        "!shout out",
        r#"%command_name% == "!shout""#,
        r#"%command_name% == "shout""#
    )]
    #[tokio::test]
    async fn strips_phrase_marker_from_kick_condition(
        #[case] phrase: &str,
        #[case] old: &str,
        #[case] new: &str,
    ) {
        let seeded = after_migration_on_phrase(phrase, &[guarded(old)]).await;

        assert_eq!(first_condition(&seeded).await.as_deref(), Some(new));
    }

    #[tokio::test]
    async fn uses_default_phrase_without_override() {
        let seeded = after_migration(KICK, &[guarded(r#"%command_name% == "!command""#)]).await;

        assert_eq!(
            first_condition(&seeded).await.as_deref(),
            Some(r#"%command_name% == "command""#)
        );
    }

    #[rstest]
    #[case::other_variable("!so", r#"%message% == "!so""#)]
    #[case::other_command("!so", r#"%command_name% == "!other""#)]
    #[case::longer_text("!so", r#"%command_name% == "!so now""#)]
    #[case::unmarked_phrase("so", r#"%command_name% == "so""#)]
    #[case::marker_only_phrase("!!!", r#"%command_name% == "!!!""#)]
    #[tokio::test]
    async fn keeps_unrelated_condition(#[case] phrase: &str, #[case] condition: &str) {
        let seeded = after_migration_on_phrase(phrase, &[guarded(condition)]).await;

        assert_eq!(first_condition(&seeded).await.as_deref(), Some(condition));
    }

    #[tokio::test]
    async fn rewrites_every_phrase_down_call_chain() {
        let mut seeded = Seeded::empty().await;
        seeded.overrides = phrase_overrides("!one");
        seeded.action(FIRST, &[KICK], &[calling(SECOND)]).await;
        seeded.overrides = phrase_overrides("!two");
        seeded.action(THIRD, &[KICK], &[calling(SECOND)]).await;
        seeded
            .action(
                SECOND,
                &[],
                &[
                    guarded(r#"%command_name% == "!one""#),
                    guarded(r#"%command_name% == "!two""#),
                ],
            )
            .await;

        seeded.migrated().await;

        let conditions: Vec<Option<String>> = seeded
            .steps(SECOND)
            .await
            .into_iter()
            .map(|step| step.condition)
            .collect();
        assert_eq!(
            conditions,
            [
                Some(r#"%command_name% == "one""#.to_owned()),
                Some(r#"%command_name% == "two""#.to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn rewrites_condition_when_caller_writes_args() {
        let seeded = after_migration_on_phrase(
            "!so",
            &[
                guarded(r#"%command_name% == "!so""#),
                step("core.args.set", "name", "args"),
            ],
        )
        .await;

        assert_eq!(
            first_condition(&seeded).await.as_deref(),
            Some(r#"%command_name% == "so""#)
        );
    }

    const MARKED: &str = r#"%command_name% == "!so""#;
    const UNMARKED: &str = r#"%command_name% == "so""#;

    #[rstest]
    #[tokio::test]
    async fn rewrites_flow_condition(#[values("condition", "while_condition")] key: &str) {
        let flow = step("core.logic.if_then_else", key, MARKED);

        let seeded = after_migration_on_phrase("!so", &[flow]).await;

        assert_eq!(seeded.stored_value(FIRST, 0, key).await, text(UNMARKED));
    }

    #[rstest]
    #[tokio::test]
    async fn rewrites_nested_flow_condition(#[values("condition", "while_condition")] key: &str) {
        let flow = step("core.logic.if_then_else", key, MARKED);
        let rewritten = step("core.logic.if_then_else", key, UNMARKED);

        let seeded = after_migration_on_phrase("!so", &[nested_in_a_branch(&flow)]).await;

        assert_eq!(
            seeded.stored_value(FIRST, 0, "then_chain").await,
            nested_in_a_branch(&rewritten).config["then_chain"]
        );
    }

    #[tokio::test]
    async fn renames_matching_switch_cases_only() {
        let seeded = after_migration_on_phrase(
            "!so",
            &[
                switch_on("%command_name%", &["!so", "!other"]),
                switch_on("%message%", &["!so"]),
            ],
        )
        .await;

        assert_eq!(
            seeded.steps(FIRST).await,
            vec![
                switch_on("%command_name%", &["so", "!other"]),
                switch_on("%message%", &["!so"]),
            ]
        );
    }

    #[tokio::test]
    async fn keeps_youtube_condition() {
        let condition = r#"%command_name% == "!so""#;

        let seeded = after_migration(YOUTUBE, &[guarded(condition)]).await;

        assert_eq!(first_condition(&seeded).await.as_deref(), Some(condition));
    }
}
